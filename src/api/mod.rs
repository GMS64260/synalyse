//! API JSON de l'interface et des intégrations, servie sous `/api/v1` (`doc::PREFIX`).
//!
//! Toute réponse d'erreur a la forme `{"error": {"code", "message"}}` (`crate::error`) : celles
//! des gestionnaires par `AppError`, celles d'axum (corps illisible, type de contenu, méthode non
//! permise, corps trop gros) par `normalize_errors`.

mod account;
mod admin;
mod annotations;
mod cohorts;
mod cursor;
mod dashboards;
pub mod doc;
mod goals;
mod groups;
mod insights;
pub mod matomo;
mod people;
mod person;
mod product;
mod projects;
mod recordings;
mod shared;
mod shares;
mod stats;

use axum::Router;
use axum::extract::Request;
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;
use axum::routing::{delete, get, patch, post, put};

pub use projects::{NewToken, add_token};

use crate::error::{AppError, ErrorCode, error_response};
use crate::{AppState, authz};

/// Corps JSON d'une requête de l'API : comme `axum::Json`, mais un refus de forme (422) ou de
/// syntaxe (400) est une erreur documentée (`invalid_body`, `bad_request`) au message borné. Le
/// message de serde peut citer la valeur fautive en entier : recopié, il ferait d'un corps de
/// 64 Kio une réponse plusieurs fois plus grosse.
pub struct JsonBody<T>(pub T);

/// Longueur au plus du détail d'un refus.
const REFUSAL_DETAIL_CHARS: usize = 200;

impl<S: Send + Sync, T: serde::de::DeserializeOwned> axum::extract::FromRequest<S> for JsonBody<T> {
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Self, Response> {
        use axum::extract::rejection::JsonRejection;
        use axum::response::IntoResponse;
        match axum::Json::<T>::from_request(request, state).await {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(rejection) => {
                let text = rejection.body_text();
                let mut detail: String = text.chars().take(REFUSAL_DETAIL_CHARS).collect();
                if detail.len() < text.len() {
                    detail.push('…');
                }
                Err(match rejection {
                    JsonRejection::JsonDataError(_) => AppError::InvalidBody(detail).into_response(),
                    JsonRejection::JsonSyntaxError(_) => AppError::bad(detail).into_response(),
                    other => other.into_response(),
                })
            }
        }
    }
}

/// Routes de l'API. Chacune passe par `authz::check` (ou `authz::public` pour la connexion et la
/// déconnexion) : le garde posé en dernier refuse une réponse réussie qui ne l'aurait pas fait.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auth/login", post(account::login))
        .route("/auth/logout", post(account::logout))
        .route("/me", get(account::me))
        .route("/orgs/{org_id}", get(admin::get_org).patch(admin::update_org))
        .route("/orgs/{org_id}/audit", get(admin::audit_log))
        .route("/orgs/{org_id}/tokens", get(admin::list_org_tokens).post(admin::create_org_token))
        .route("/orgs/{org_id}/tokens/{token_id}", delete(admin::revoke_org_token))
        .route("/orgs/{org_id}/support", get(admin::list_support).post(admin::open_support))
        .route("/orgs/{org_id}/support/{grant_id}", delete(admin::close_support))
        .route("/orgs/{org_id}/status", get(admin::status))
        .route("/orgs/{org_id}/overview", get(stats::overview))
        .route("/orgs/{org_id}/projects", get(projects::list).post(projects::create))
        .route("/projects/{project_id}", get(projects::get).patch(projects::update).delete(projects::delete))
        .route("/projects/{project_id}/tokens", get(projects::list_tokens).post(projects::create_token))
        .route("/projects/{project_id}/tokens/{token_id}", delete(projects::revoke_token))
        .route("/projects/{project_id}/members", get(admin::list_members))
        .route("/projects/{project_id}/members/{user_id}", put(admin::set_member))
        .route("/projects/{project_id}/stats/summary", get(stats::summary))
        .route("/projects/{project_id}/stats/breakdown", get(stats::breakdown))
        .route("/projects/{project_id}/stats/realtime", get(stats::realtime))
        .route("/projects/{project_id}/goals", get(goals::list).post(goals::create))
        .route("/projects/{project_id}/goals/report", get(goals::report))
        .route("/projects/{project_id}/goals/{goal_id}", put(goals::update).delete(goals::delete))
        .route("/projects/{project_id}/cohorts", get(cohorts::list).post(cohorts::create))
        .route("/projects/{project_id}/cohorts/preview", post(cohorts::preview))
        .route(
            "/projects/{project_id}/cohorts/{cohort_id}",
            get(cohorts::get).patch(cohorts::update).delete(cohorts::delete),
        )
        .route("/projects/{project_id}/cohorts/{cohort_id}/refresh", post(cohorts::refresh))
        .route("/projects/{project_id}/insights", get(insights::list).post(insights::create))
        .route("/projects/{project_id}/insights/preview", post(insights::preview))
        .route("/projects/{project_id}/insights/next", post(insights::next))
        .route("/projects/{project_id}/insights/people", post(insights::behind))
        .route("/projects/{project_id}/insights/contrast", post(insights::contrast))
        .route("/projects/{project_id}/insights/catalog/events", get(insights::events))
        .route("/projects/{project_id}/insights/catalog/properties", get(insights::properties))
        .route("/projects/{project_id}/insights/catalog/values", get(insights::values))
        .route(
            "/projects/{project_id}/insights/{insight_id}",
            get(insights::get).patch(insights::update).delete(insights::delete),
        )
        .route("/projects/{project_id}/insights/{insight_id}/report", get(insights::report))
        .route("/projects/{project_id}/annotations", get(annotations::list).post(annotations::create))
        .route(
            "/projects/{project_id}/annotations/{annotation_id}",
            put(annotations::update).delete(annotations::delete),
        )
        .route("/projects/{project_id}/dashboards", get(dashboards::list).post(dashboards::create))
        .route(
            "/projects/{project_id}/dashboards/{dashboard_id}",
            get(dashboards::get).patch(dashboards::update).delete(dashboards::delete),
        )
        .route("/projects/{project_id}/dashboards/{dashboard_id}/tiles/{tile_id}/report", post(dashboards::report))
        .route("/projects/{project_id}/shares", get(shares::list).post(shares::create))
        .route("/projects/{project_id}/shares/{share_id}", patch(shares::update).delete(shares::delete))
        .route("/projects/{project_id}/shares/{share_id}/passwords", post(shares::create_password))
        .route("/projects/{project_id}/shares/{share_id}/passwords/{password_id}", delete(shares::delete_password))
        .route(
            "/projects/{project_id}/shares/{share_id}/approvals/{seal}",
            put(shares::approve).delete(shares::disapprove),
        )
        .route("/shared/{token}", get(shared::get))
        .route("/shared/{token}/unlock", post(shared::unlock))
        .route("/shared/{token}/tiles/{tile_id}/report", get(shared::report))
        .route("/projects/{project_id}/funnels", get(product::list_funnels).post(product::create_funnel))
        .route("/projects/{project_id}/funnels/preview", post(product::preview_funnel))
        .route("/projects/{project_id}/funnels/{funnel_id}", put(product::update_funnel).delete(product::delete_funnel))
        .route("/projects/{project_id}/funnels/{funnel_id}/report", get(product::funnel_report))
        .route("/projects/{project_id}/paths", get(product::paths))
        .route("/projects/{project_id}/retention", get(people::retention))
        .route("/projects/{project_id}/groups", get(groups::list))
        .route("/projects/{project_id}/groups/types", get(groups::types))
        .route("/projects/{project_id}/groups/types/{type_key}", patch(groups::rename).delete(groups::retire))
        .route(
            "/projects/{project_id}/groups/{group_id}",
            get(groups::get).patch(groups::update).delete(groups::delete),
        )
        .route("/projects/{project_id}/groups/{group_id}/events", get(groups::events))
        .route("/projects/{project_id}/visitors", get(people::list))
        .route("/projects/{project_id}/visitors/{visitor_id}", get(people::get).patch(person::update))
        .route("/projects/{project_id}/visitors/{visitor_id}/merge", post(person::merge))
        .route("/projects/{project_id}/visitors/{visitor_id}/export", get(person::export))
        .route("/projects/{project_id}/erasures", get(person::erasures).post(person::erase))
        .route("/projects/{project_id}/visitors/{visitor_id}/events", get(people::events))
        .route("/projects/{project_id}/recordings", get(recordings::list))
        .route("/projects/{project_id}/recordings/{recording_id}", get(recordings::get).delete(recordings::delete))
        .route("/projects/{project_id}/recordings/{recording_id}/events", get(recordings::events))
        .route("/openapi.json", get(doc::openapi))
        // Corps de 64 Kio au plus, lus avant le gestionnaire : un 413 arrive au client.
        .layer(axum::middleware::from_fn(crate::body::api))
        // Dix mille personnes se rangent en une demande : un Mio.
        .route(
            "/projects/{project_id}/cohorts/{cohort_id}/people",
            post(cohorts::arrange).layer(axum::middleware::from_fn(crate::body::people)),
        )
        // L'import lit son corps lui-même (8 Mio), après la vérification de la permission.
        .route("/projects/{project_id}/import", post(projects::import))
        .layer(axum::middleware::from_fn(normalize_errors))
        .layer(axum::middleware::from_fn(authz::guard))
}

/// Longueur gardée du détail d'un refus d'axum.
const DETAIL_MAX: usize = 300;

/// Donne la forme normalisée à une réponse d'erreur qui ne l'a pas : refus d'un extracteur d'axum
/// (JSON illisible : 400 ; de forme inattendue : 422 ; type de contenu : 415 ; corps trop gros :
/// 413), méthode non permise (405). Le statut et les en-têtes `Allow` et `Retry-After` sont
/// gardés ; le détail d'axum, en anglais, suit le message.
async fn normalize_errors(request: Request, next: Next) -> Response {
    let response = next.run(request).await;
    let status = response.status();
    if !(status.is_client_error() || status.is_server_error()) {
        return response;
    }
    let json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    if json {
        return response;
    }
    let (parts, body) = response.into_parts();
    let detail: String = axum::body::to_bytes(body, 4096)
        .await
        .map(|bytes| {
            String::from_utf8_lossy(&bytes).trim().chars().filter(|c| !c.is_control()).take(DETAIL_MAX).collect()
        })
        .unwrap_or_default();
    let code = ErrorCode::from_status(status);
    let message = if detail.is_empty() { code.message().to_string() } else { format!("{} ({detail})", code.message()) };
    let mut normalized = error_response(code, message);
    *normalized.status_mut() = status;
    for name in [header::ALLOW, header::RETRY_AFTER] {
        if let Some(value) = parts.headers.get(&name) {
            normalized.headers_mut().insert(name, value.clone());
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::extract::DefaultBodyLimit;
    use axum::http::{Method, StatusCode};
    use axum::routing::post;
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;

    #[derive(serde::Deserialize)]
    struct Body1 {
        #[allow(dead_code)]
        name: String,
    }

    async fn accept(axum::Json(_): axum::Json<Body1>) -> &'static str {
        "ok"
    }

    async fn call(
        method: Method,
        content_type: Option<&str>,
        body: &'static str,
    ) -> (StatusCode, Option<String>, Value) {
        let app: Router = Router::new()
            .route("/x", post(accept))
            .layer(DefaultBodyLimit::max(64))
            .layer(axum::middleware::from_fn(normalize_errors));
        let mut request = axum::http::Request::builder().method(method).uri("/x");
        if let Some(content_type) = content_type {
            request = request.header(header::CONTENT_TYPE, content_type);
        }
        let response = app.oneshot(request.body(Body::from(body)).unwrap()).await.unwrap();
        let status = response.status();
        let allow = response.headers().get(header::ALLOW).map(|v| v.to_str().unwrap().to_string());
        let bytes = axum::body::to_bytes(response.into_body(), 65536).await.unwrap();
        (status, allow, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// Les refus d'axum prennent la forme normalisée, avec leur statut et leur code.
    #[tokio::test]
    async fn framework_errors_have_the_normalized_shape() {
        let json = Some("application/json");
        let cases = [
            (Method::POST, json, "{", StatusCode::BAD_REQUEST, "bad_request"),
            (Method::POST, json, "{\"nom\":1}", StatusCode::UNPROCESSABLE_ENTITY, "invalid_body"),
            (Method::POST, Some("text/plain"), "{}", StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_media_type"),
            (
                Method::POST,
                json,
                "{\"name\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"}",
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
            ),
            (Method::GET, None, "", StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed"),
        ];
        for (method, content_type, body, status, code) in cases {
            let (got, allow, value) = call(method.clone(), content_type, body).await;
            assert_eq!((got, value["error"]["code"].as_str()), (status, Some(code)), "{method} {body}");
            assert!(value["error"]["message"].as_str().is_some_and(|m| !m.is_empty()));
            if status == StatusCode::METHOD_NOT_ALLOWED {
                assert_eq!(allow.as_deref(), Some("POST"), "l'en-tête Allow reste");
            }
        }
        let (status, _, value) = call(Method::POST, json, "{\"name\":\"a\"}").await;
        assert_eq!((status, value), (StatusCode::OK, Value::Null), "une réponse réussie passe telle quelle");
    }
}
