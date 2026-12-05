//! Erreur applicative unique, traduite en réponse JSON `{ "error": { "code", "message" } }`.

use axum::Json;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;

#[derive(Debug)]
pub enum AppError {
    /// Requête invalide : le message est destiné à l'utilisateur.
    BadRequest(String),
    Unauthorized,
    Forbidden,
    NotFound,
    TooManyRequests,
    Conflict(String),
    /// Service momentanément indisponible (partition en cours de création…) : 503 avec
    /// `Retry-After`, le client réessaie.
    Unavailable {
        message: String,
        retry_after: u64,
    },
    /// Erreur interne : journalisée, jamais renvoyée telle quelle.
    Internal(String),
}

impl AppError {
    pub fn bad(message: impl Into<String>) -> Self {
        Self::BadRequest(message.into())
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadRequest(m) | Self::Conflict(m) | Self::Internal(m) => write!(f, "{m}"),
            Self::Unavailable { message, .. } => write!(f, "{message}"),
            Self::Unauthorized => write!(f, "authentification requise"),
            Self::Forbidden => write!(f, "accès refusé"),
            Self::NotFound => write!(f, "introuvable"),
            Self::TooManyRequests => write!(f, "trop de tentatives"),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code, message) = match &self {
            Self::BadRequest(m) => (StatusCode::BAD_REQUEST, "bad_request", m.clone()),
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized", "Connectez-vous pour continuer.".into()),
            Self::Forbidden => (StatusCode::FORBIDDEN, "forbidden", "Vous n'avez pas accès à cette ressource.".into()),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found", "Ressource introuvable.".into()),
            Self::TooManyRequests => (
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_requests",
                "Trop de tentatives. Réessayez dans quelques minutes.".into(),
            ),
            Self::Conflict(m) => (StatusCode::CONFLICT, "conflict", m.clone()),
            Self::Unavailable { message, retry_after } => {
                let body = Json(json!({ "error": { "code": "unavailable", "message": message } }));
                return (StatusCode::SERVICE_UNAVAILABLE, [(header::RETRY_AFTER, retry_after.to_string())], body)
                    .into_response();
            }
            Self::Internal(m) => {
                tracing::error!(error = %m, "erreur interne");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal", "Erreur interne du serveur.".into())
            }
        };
        (status, Json(json!({ "error": { "code": code, "message": message } }))).into_response()
    }
}

impl From<tokio_postgres::Error> for AppError {
    fn from(e: tokio_postgres::Error) -> Self {
        // « db error » seul ne dit rien : le message et le code de PostgreSQL sont dans la source.
        match e.as_db_error() {
            Some(db) => Self::Internal(format!("postgres : {} ({})", db.message(), db.code().code())),
            None => Self::Internal(format!("postgres : {e}")),
        }
    }
}

impl From<deadpool_postgres::PoolError> for AppError {
    fn from(e: deadpool_postgres::PoolError) -> Self {
        Self::Internal(format!("pool postgres : {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_says_when_to_retry() {
        let response = AppError::Unavailable { message: "plus tard".into(), retry_after: 15 }.into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers().get(header::RETRY_AFTER).unwrap(), "15");
    }
}
