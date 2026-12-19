//! Serveur HTTP de l'écoute publique (architecture § 5.2, principe P5) : hyper en HTTP/1.1, avec
//! ce que `axum::serve` ne règle pas. Le budget d'admission borne les corps ; ici sont bornés ce
//! qui les précède :
//!
//! - les en-têtes d'une requête arrivent en entier en `HEADER_READ_TIMEOUT`, attente entre deux
//!   requêtes d'une même connexion comprise ; sinon la connexion est fermée ;
//! - le tampon de lecture d'une connexion ne dépasse pas `MAX_BUF` (des en-têtes plus gros
//!   reçoivent 431) ;
//! - au plus `MAX_CONNECTIONS` connexions sont servies à la fois ; les suivantes attendent dans la
//!   file d'attente du noyau.

use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use hyper::body::Incoming;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tower::ServiceExt;

/// Délai de réception des en-têtes d'une requête.
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Tampon de lecture d'une connexion, au plus.
const MAX_BUF: usize = 64 * 1024;
/// Connexions servies à la fois (palier S) : leurs tampons tiennent au plus 64 Mio.
const MAX_CONNECTIONS: usize = 1024;
/// Temps laissé aux requêtes en cours à l'arrêt.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);

/// Sert `router` sur `listener` jusqu'à `shutdown`, puis laisse finir les requêtes en cours.
/// Chaque requête porte `ConnectInfo<SocketAddr>`, comme avec `into_make_service_with_connect_info`.
pub async fn serve(listener: TcpListener, router: Router, shutdown: impl Future<Output = ()>) {
    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let graceful = GracefulShutdown::new();
    let mut builder = hyper::server::conn::http1::Builder::new();
    builder.timer(TokioTimer::new()).header_read_timeout(HEADER_READ_TIMEOUT).max_buf_size(MAX_BUF);
    tokio::pin!(shutdown);
    loop {
        let permit = tokio::select! {
            permit = connections.clone().acquire_owned() => match permit {
                Ok(permit) => permit,
                Err(_) => break,
            },
            () = &mut shutdown => break,
        };
        let (stream, peer): (_, SocketAddr) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(error) => {
                    // Descripteurs épuisés, connexion avortée avant l'acceptation : on reprend.
                    tracing::warn!(%error, "connexion non acceptée");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            },
            () = &mut shutdown => break,
        };
        let _ = stream.set_nodelay(true);
        let service = router.clone().map_request(move |mut request: axum::http::Request<Incoming>| {
            request.extensions_mut().insert(ConnectInfo(peer));
            request
        });
        let connection =
            graceful.watch(builder.serve_connection(TokioIo::new(stream), TowerToHyperService::new(service)));
        tokio::spawn(async move {
            // Client parti, en-têtes trop lents ou trop gros : rien à journaliser.
            let _ = connection.await;
            drop(permit);
        });
    }
    drop(listener);
    if tokio::time::timeout(SHUTDOWN_GRACE, graceful.shutdown()).await.is_err() {
        tracing::warn!("requêtes encore en cours à l'arrêt, abandonnées");
    }
}
