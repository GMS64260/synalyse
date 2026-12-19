//! Contexte d'une requête HTTP : identifiant (`x-request-id`), méthode et route.
//!
//! L'identifiant est repris de l'en-tête `x-request-id` quand un mandataire de confiance est
//! déclaré (`SYNALYSE_TRUSTED_PROXIES` > 0) et que la valeur est sage ; sinon Synalyse en tire un.
//! Il est renvoyé dans la réponse, porté par chaque ligne de journal émise pendant la requête
//! (span `requete`) et écrit dans le journal d'audit.
//!
//! Le journal des requêtes ne garde que la méthode, la route (son modèle, comme
//! `/api/v1/projects/{project_id}/visitors/{visitor_id}`, jamais l'adresse réelle ni ses paramètres),
//! l'état et la durée : ni adresse IP, ni identifiant de visiteur, ni donnée personnelle.

use std::sync::Arc;
use std::time::Instant;

use axum::extract::{MatchedPath, Request, State};
use axum::http::{HeaderValue, Method};
use axum::middleware::Next;
use axum::response::Response;
use tracing::Instrument;

use crate::{AppState, ids, metrics};

pub const HEADER: &str = "x-request-id";

/// Ce que le reste du code peut savoir de la requête en cours.
#[derive(Debug, Clone)]
pub struct Info {
    pub id: String,
    pub method: Method,
    /// Modèle de la route, s'il y en a une (pas pour une adresse inconnue).
    pub route: Option<String>,
}

tokio::task_local! {
    static CURRENT: Arc<Info>;
}

/// Requête en cours, si l'appel a lieu pendant une requête HTTP.
pub fn current() -> Option<Arc<Info>> {
    CURRENT.try_with(Arc::clone).ok()
}

/// Identifiant de la requête en cours.
pub fn current_id() -> Option<String> {
    CURRENT.try_with(|info| info.id.clone()).ok()
}

/// Valeur reçue acceptée telle quelle : courte, sans espace ni caractère de contrôle.
fn acceptable(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/' | b'+' | b'='))
}

/// Identifiant de la requête : celui du mandataire de confiance, ou un nouveau.
pub fn choose(incoming: Option<&HeaderValue>, trusted_proxies: usize) -> String {
    incoming
        .filter(|_| trusted_proxies > 0)
        .and_then(|v| v.to_str().ok())
        .filter(|v| acceptable(v))
        .map(str::to_string)
        .unwrap_or_else(|| ids::hex(&ids::random_bytes::<12>()))
}

/// Couche commune à toutes les routes : identifiant, span de journal, en-tête de réponse.
pub async fn layer(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let id = choose(request.headers().get(HEADER), state.config.trusted_proxies);
    let route = request.extensions().get::<MatchedPath>().map(|p| p.as_str().to_string());
    let method = request.method().clone();
    let info = Arc::new(Info { id: id.clone(), method: method.clone(), route: route.clone() });
    let span = tracing::info_span!("requete", id = %id);
    let started = Instant::now();
    let mut response = CURRENT.scope(info, next.run(request).instrument(span.clone())).await;
    let status = response.status();
    metrics::http_response(status.as_u16());
    span.in_scope(|| {
        let route = route.as_deref().unwrap_or("(inconnue)");
        let ms = started.elapsed().as_millis() as u64;
        // Un 503 de saturation peut se compter par milliers à la seconde : une ligne par minute,
        // qui dit combien elle en résume ; les autres erreurs serveur sont toutes écrites.
        if status == axum::http::StatusCode::SERVICE_UNAVAILABLE {
            static UNAVAILABLE: metrics::Throttle = metrics::Throttle::new();
            if let Some(skipped) = UNAVAILABLE.allow() {
                tracing::warn!(%method, route, status = 503, ms, autres = skipped, "requête en erreur");
            }
        } else if status.is_server_error() {
            tracing::warn!(%method, route, status = status.as_u16(), ms, "requête en erreur");
        } else {
            tracing::debug!(%method, route, status = status.as_u16(), ms, "requête");
        }
    });
    if let Ok(value) = HeaderValue::from_str(&id) {
        response.headers_mut().insert(HEADER, value);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_ids_come_from_a_trusted_proxy_or_are_drawn() {
        let proxy = HeaderValue::from_static("req-1234.abcd");
        assert_eq!(choose(Some(&proxy), 1), "req-1234.abcd", "repris derrière un mandataire de confiance");
        let drawn = choose(Some(&proxy), 0);
        assert_ne!(drawn, "req-1234.abcd", "sans mandataire déclaré, la valeur du client est ignorée");
        assert_eq!(drawn.len(), 24);
        assert_ne!(choose(None, 0), choose(None, 0));
        for bad in ["a b", "", "x\u{7f}", &"x".repeat(129), "<script>", "a\"b"] {
            let value = HeaderValue::from_bytes(bad.as_bytes()).unwrap_or(HeaderValue::from_static("?"));
            assert_ne!(choose(Some(&value), 1), bad, "{bad:?}");
        }
    }

    #[tokio::test]
    async fn the_current_request_is_visible_inside_its_scope_only() {
        assert!(current_id().is_none());
        let info = Arc::new(Info { id: "abc".into(), method: Method::GET, route: Some("/api/v1/me".into()) });
        let seen = CURRENT.scope(info, async { (current_id(), current().and_then(|i| i.route.clone())) }).await;
        assert_eq!(seen, (Some("abc".to_string()), Some("/api/v1/me".to_string())));
        assert!(current_id().is_none());
    }
}
