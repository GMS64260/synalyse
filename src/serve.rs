//! Serveur HTTP de l'écoute publique (architecture § 5.2, principe P5) : hyper en HTTP/1.1, avec
//! ce que `axum::serve` ne règle pas. Le budget d'admission borne les corps ; ici sont bornés ce
//! qui les précède :
//!
//! - les en-têtes d'une requête arrivent en entier en `HEADER_READ_TIMEOUT`, attente entre deux
//!   requêtes d'une même connexion comprise ; sinon la connexion est fermée ;
//! - le tampon de lecture d'une connexion ne dépasse pas `MAX_BUF` (des en-têtes plus gros
//!   reçoivent 431) ;
//! - au plus `max_connections` connexions sont servies à la fois (`SYNALYSE_MAX_CONNECTIONS`) ;
//!   les suivantes attendent dans la file d'attente du noyau ;
//! - une réponse que le client ne lit plus ferme sa connexion après `WRITE_STALL` sans progrès :
//!   elle ne reste pas en mémoire au gré du client.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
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
/// Tampon de lecture d'une connexion, au plus : des en-têtes plus gros reçoivent 431. nginx n'en
/// transmet pas plus par défaut (`large_client_header_buffers 4 8k`).
const MAX_BUF: usize = 32 * 1024;
/// Délai sans progrès de l'écriture d'une réponse : au-delà, la connexion est fermée.
const WRITE_STALL: Duration = Duration::from_secs(30);
/// Temps laissé aux requêtes en cours à l'arrêt.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);

/// Sert `router` sur `listener` jusqu'à `shutdown`, puis laisse finir les requêtes en cours.
/// Chaque requête porte `ConnectInfo<SocketAddr>`, comme avec `into_make_service_with_connect_info`.
/// Au plus `max_connections` à la fois : avec les corps de l'API, lus avant l'authentification,
/// chacune tient jusqu'à 96 Kio (en-têtes et corps).
pub async fn serve(listener: TcpListener, router: Router, max_connections: usize, shutdown: impl Future<Output = ()>) {
    let connections = Arc::new(Semaphore::new(max_connections));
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
        let connection = graceful.watch(builder.serve_connection(
            TokioIo::new(WriteDeadline::new(stream, WRITE_STALL)),
            TowerToHyperService::new(service),
        ));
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

/// Flux dont l'écriture échoue (`TimedOut`) quand elle n'avance plus pendant `stall` : un client
/// qui ne lit pas sa réponse ne la fait pas garder en mémoire indéfiniment. Chaque écriture qui
/// avance relance le délai ; la lecture n'est pas touchée (en-têtes et corps ont leurs délais).
struct WriteDeadline<T> {
    inner: T,
    stall: Duration,
    timer: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl<T> WriteDeadline<T> {
    fn new(inner: T, stall: Duration) -> Self {
        Self { inner, stall, timer: None }
    }

    fn watch<R>(&mut self, cx: &mut Context<'_>, poll: Poll<io::Result<R>>) -> Poll<io::Result<R>> {
        if poll.is_ready() {
            self.timer = None;
            return poll;
        }
        let stall = self.stall;
        let timer = self.timer.get_or_insert_with(|| Box::pin(tokio::time::sleep(stall)));
        match timer.as_mut().poll(cx) {
            Poll::Ready(()) => Poll::Ready(Err(io::Error::new(io::ErrorKind::TimedOut, "réponse non lue"))),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<T: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for WriteDeadline<T> {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_read(cx, buf)
    }
}

impl<T: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for WriteDeadline<T> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let poll = Pin::new(&mut this.inner).poll_write(cx, buf);
        this.watch(cx, poll)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let poll = Pin::new(&mut this.inner).poll_write_vectored(cx, bufs);
        this.watch(cx, poll)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let poll = Pin::new(&mut this.inner).poll_flush(cx);
        this.watch(cx, poll)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let poll = Pin::new(&mut this.inner).poll_shutdown(cx);
        this.watch(cx, poll)
    }
}

#[cfg(test)]
mod deadline_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Un pair qui ne lit pas : l'écriture échoue après le délai, au lieu d'attendre toujours. Un
    /// pair qui lit : elle aboutit, même au-delà du délai en tout.
    #[tokio::test]
    async fn unread_responses_time_out() {
        let (ours, _theirs) = tokio::io::duplex(64);
        let mut stream = WriteDeadline::new(ours, Duration::from_millis(100));
        let error = stream.write_all(&[0; 4096]).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);

        let (ours, mut theirs) = tokio::io::duplex(64);
        let mut stream = WriteDeadline::new(ours, Duration::from_millis(100));
        let reader = tokio::spawn(async move {
            let mut got = Vec::new();
            let mut chunk = [0; 64];
            while got.len() < 4096 {
                tokio::time::sleep(Duration::from_millis(5)).await;
                let n = theirs.read(&mut chunk).await.unwrap();
                got.extend_from_slice(&chunk[..n]);
            }
            got.len()
        });
        stream.write_all(&[1; 4096]).await.unwrap();
        assert_eq!(reader.await.unwrap(), 4096);
    }
}
