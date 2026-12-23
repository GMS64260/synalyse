//! Erreur applicative unique, traduite en réponse JSON `{ "error": { "code", "message" } }`.
//!
//! Le code est stable et documenté (`docs/api.md`, schéma `ErrorBody` de la description OpenAPI) :
//! un client s'y fie, jamais au message, rédigé pour une personne et susceptible de changer.

use axum::Json;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use utoipa::ToSchema;

/// Code stable d'une erreur de l'API : un client décide d'après lui, jamais d'après le message. Un
/// statut HTTP peut en porter plusieurs ; le premier de [`ErrorCode::ALL`] est celui des refus d'axum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// 400 : requête invalide (paramètre, valeur refusée, curseur illisible).
    BadRequest,
    /// 401 : ni session ni jeton valide.
    Unauthorized,
    /// 403 : la ressource est visible, mais la permission manque (rôle, portée du jeton), ou le
    /// site est mesuré sans bandeau et ne rend pas cette lecture.
    Forbidden,
    /// 404 : ressource inconnue, ou d'une organisation à laquelle l'appelant n'a pas accès.
    NotFound,
    /// 405 : méthode non permise sur cette adresse (l'en-tête `Allow` donne les autres).
    MethodNotAllowed,
    /// 408 : corps de requête reçu trop lentement.
    RequestTimeout,
    /// 409 : conflit avec l'état courant (identifiant déjà pris).
    Conflict,
    /// 410 : adresse retirée (ancien préfixe `/api/` sans version).
    Gone,
    /// 413 : corps de requête trop gros.
    PayloadTooLarge,
    /// 415 : type de contenu non pris en charge (`Content-Type: application/json` attendu).
    UnsupportedMediaType,
    /// 422 : corps JSON lisible mais de forme inattendue (champ manquant, type faux).
    InvalidBody,
    /// 429 : trop de tentatives, réessayer plus tard.
    TooManyRequests,
    /// 500 : erreur interne, journalisée par le serveur.
    Internal,
    /// 503 : service momentanément indisponible ; `Retry-After` dit quand réessayer.
    Unavailable,
    /// 503 : calcul trop lourd pour aboutir. Le refaire tel quel échouerait encore : le message dit
    /// quoi réduire.
    TooHeavy,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 15] = [
        Self::BadRequest,
        Self::Unauthorized,
        Self::Forbidden,
        Self::NotFound,
        Self::MethodNotAllowed,
        Self::RequestTimeout,
        Self::Conflict,
        Self::Gone,
        Self::PayloadTooLarge,
        Self::UnsupportedMediaType,
        Self::InvalidBody,
        Self::TooManyRequests,
        Self::Internal,
        Self::Unavailable,
        Self::TooHeavy,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::BadRequest => "bad_request",
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::RequestTimeout => "request_timeout",
            Self::Conflict => "conflict",
            Self::Gone => "gone",
            Self::PayloadTooLarge => "payload_too_large",
            Self::UnsupportedMediaType => "unsupported_media_type",
            Self::InvalidBody => "invalid_body",
            Self::TooManyRequests => "too_many_requests",
            Self::Internal => "internal",
            Self::Unavailable => "unavailable",
            Self::TooHeavy => "too_heavy",
        }
    }

    pub fn status(self) -> StatusCode {
        match self {
            Self::BadRequest => StatusCode::BAD_REQUEST,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::RequestTimeout => StatusCode::REQUEST_TIMEOUT,
            Self::Conflict => StatusCode::CONFLICT,
            Self::Gone => StatusCode::GONE,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::InvalidBody => StatusCode::UNPROCESSABLE_ENTITY,
            Self::TooManyRequests => StatusCode::TOO_MANY_REQUESTS,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            Self::Unavailable | Self::TooHeavy => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    /// Code d'une réponse d'erreur produite hors de `AppError` (refus d'un extracteur d'axum).
    pub fn from_status(status: StatusCode) -> Self {
        Self::ALL.into_iter().find(|code| code.status() == status).unwrap_or(if status.is_server_error() {
            Self::Internal
        } else {
            Self::BadRequest
        })
    }

    /// Message par défaut, quand l'erreur n'en porte pas de plus précis.
    pub fn message(self) -> &'static str {
        match self {
            Self::BadRequest => "Requête invalide.",
            Self::Unauthorized => "Connectez-vous pour continuer.",
            Self::Forbidden => "Vous n'avez pas accès à cette ressource.",
            Self::NotFound => "Ressource introuvable.",
            Self::MethodNotAllowed => "Méthode non permise sur cette adresse.",
            Self::RequestTimeout => "Corps de requête reçu trop lentement : renvoyez-le.",
            Self::Conflict => "Conflit avec l'état actuel de la ressource.",
            Self::Gone => "Cette adresse n'est plus servie.",
            Self::PayloadTooLarge => "Corps de requête trop gros.",
            Self::UnsupportedMediaType => "Type de contenu non pris en charge : envoyez du JSON (application/json).",
            Self::InvalidBody => "Corps de requête invalide.",
            Self::TooManyRequests => "Trop de tentatives. Réessayez dans quelques minutes.",
            Self::Internal => "Erreur interne du serveur.",
            Self::Unavailable => "Service momentanément indisponible.",
            Self::TooHeavy => "Calcul trop lourd : réduisez la période.",
        }
    }
}

/// Corps de toute réponse d'erreur de l'API.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

/// Détail d'une erreur : code stable et message.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ErrorDetail {
    pub code: ErrorCode,
    /// Explication destinée à une personne, en français ; peut changer d'une version à l'autre.
    pub message: String,
}

/// Réponse d'erreur normalisée.
pub fn error_response(code: ErrorCode, message: impl Into<String>) -> Response {
    let body = ErrorBody { error: ErrorDetail { code, message: message.into() } };
    (code.status(), Json(body)).into_response()
}

#[derive(Debug)]
pub enum AppError {
    /// Requête invalide : le message est destiné à l'utilisateur.
    BadRequest(String),
    Unauthorized,
    Forbidden,
    /// Refus dont le message dit la raison : lecture que le mode sans bandeau du site ferme à tous
    /// (`crate::exempt`), écriture que retient un lien de partage (`crate::share`).
    Closed(String),
    NotFound,
    TooManyRequests,
    Conflict(String),
    /// Adresse retirée : le message dit où aller.
    Gone(String),
    /// Corps de requête au-delà de la limite de la route.
    PayloadTooLarge,
    /// Requête trop lourde pour être jamais servie : le message dit comment la couper.
    TooLarge(String),
    /// Corps de requête reçu trop lentement.
    RequestTimeout,
    /// Corps JSON lisible mais de forme inattendue : le message dit ce qui ne va pas.
    InvalidBody(String),
    /// Service momentanément indisponible (partition en cours de création…) : 503 avec
    /// `Retry-After`, le client réessaie.
    Unavailable {
        message: String,
        retry_after: u64,
    },
    /// Calcul trop long ou trop gros pour aboutir : le message dit quoi réduire.
    TooHeavy(String),
    /// Ce qui a été lu avant de prendre un verrou n'est plus vrai une fois qu'il est pris (deux personnes réunies, une
    /// visite effacée) : rien n'est écrit, tout est à relire.
    Moved,
    /// Erreur interne : journalisée, jamais renvoyée telle quelle.
    Internal(String),
    /// Erreur de la base, journalisée comme une erreur interne. Son code SQLSTATE dit au
    /// rédacteur si elle est passagère (nouvel essai) ou propre aux données (bissection du lot).
    Database {
        message: String,
        state: Option<tokio_postgres::error::SqlState>,
    },
}

impl AppError {
    pub fn bad(message: impl Into<String>) -> Self {
        Self::BadRequest(message.into())
    }

    pub fn code(&self) -> ErrorCode {
        match self {
            Self::BadRequest(_) => ErrorCode::BadRequest,
            Self::Unauthorized => ErrorCode::Unauthorized,
            Self::Forbidden | Self::Closed(_) => ErrorCode::Forbidden,
            Self::NotFound => ErrorCode::NotFound,
            Self::TooManyRequests => ErrorCode::TooManyRequests,
            Self::Conflict(_) => ErrorCode::Conflict,
            Self::Gone(_) => ErrorCode::Gone,
            Self::PayloadTooLarge | Self::TooLarge(_) => ErrorCode::PayloadTooLarge,
            Self::RequestTimeout => ErrorCode::RequestTimeout,
            Self::InvalidBody(_) => ErrorCode::InvalidBody,
            Self::Unavailable { .. } | Self::Moved => ErrorCode::Unavailable,
            Self::TooHeavy(_) => ErrorCode::TooHeavy,
            Self::Internal(_) | Self::Database { .. } => ErrorCode::Internal,
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadRequest(m)
            | Self::Closed(m)
            | Self::Conflict(m)
            | Self::Gone(m)
            | Self::Internal(m)
            | Self::InvalidBody(m)
            | Self::TooHeavy(m)
            | Self::TooLarge(m) => write!(f, "{m}"),
            Self::RequestTimeout => write!(f, "corps reçu trop lentement"),
            Self::Unavailable { message, .. } | Self::Database { message, .. } => write!(f, "{message}"),
            Self::Moved => write!(f, "une personne ou une visite a changé pendant l'écriture"),
            Self::Unauthorized => write!(f, "authentification requise"),
            Self::Forbidden => write!(f, "accès refusé"),
            Self::NotFound => write!(f, "introuvable"),
            Self::TooManyRequests => write!(f, "trop de tentatives"),
            Self::PayloadTooLarge => write!(f, "corps de requête trop gros"),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let code = self.code();
        match self {
            Self::BadRequest(m)
            | Self::Closed(m)
            | Self::Conflict(m)
            | Self::Gone(m)
            | Self::InvalidBody(m)
            | Self::TooHeavy(m)
            | Self::TooLarge(m) => error_response(code, m),
            Self::Unavailable { message, retry_after } => {
                let mut response = error_response(code, message);
                response.headers_mut().insert(header::RETRY_AFTER, retry_after.into());
                response
            }
            Self::Moved => {
                let message = "Une fiche change au même moment : réessayez.".into();
                Self::Unavailable { message, retry_after: 1 }.into_response()
            }
            Self::Internal(m) | Self::Database { message: m, .. } => {
                tracing::error!(error = %m, "erreur interne");
                error_response(code, code.message())
            }
            Self::Unauthorized
            | Self::Forbidden
            | Self::NotFound
            | Self::TooManyRequests
            | Self::PayloadTooLarge
            | Self::RequestTimeout => error_response(code, code.message()),
        }
    }
}

impl From<tokio_postgres::Error> for AppError {
    fn from(e: tokio_postgres::Error) -> Self {
        // « db error » seul ne dit rien : le message et le code de PostgreSQL sont dans la source.
        match e.as_db_error() {
            Some(db) => Self::Database {
                message: format!("postgres : {} ({})", db.message(), db.code().code()),
                state: Some(db.code().clone()),
            },
            None => Self::Database { message: format!("postgres : {e}"), state: e.code().cloned() },
        }
    }
}

impl From<deadpool_postgres::PoolError> for AppError {
    fn from(e: deadpool_postgres::PoolError) -> Self {
        // Pas de connexion à temps, ou la base refuse d'en ouvrir : comme une connexion perdue,
        // passagère pour le rédacteur (un nouvel essai).
        Self::Database { message: format!("pool postgres : {e}"), state: None }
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

    /// Un code est unique, et son nom sérialisé est celui que documente `docs/api.md`.
    #[test]
    fn error_codes_are_stable_and_unique() {
        let mut names: Vec<&str> = ErrorCode::ALL.iter().map(|c| c.as_str()).collect();
        for code in ErrorCode::ALL {
            assert_eq!(serde_json::to_value(code).unwrap(), code.as_str());
            assert_eq!(ErrorCode::from_status(code.status()).status(), code.status());
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ErrorCode::ALL.len());
        assert_eq!(ErrorCode::from_status(StatusCode::SERVICE_UNAVAILABLE), ErrorCode::Unavailable);
        assert_eq!(ErrorCode::from_status(StatusCode::IM_A_TEAPOT), ErrorCode::BadRequest);
        assert_eq!(ErrorCode::from_status(StatusCode::BAD_GATEWAY), ErrorCode::Internal);
        let documented = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/api.md")).unwrap();
        for name in names {
            assert!(documented.contains(&format!("`{name}`")), "code {name} absent de docs/api.md");
        }
    }

    #[tokio::test]
    async fn every_error_has_the_normalized_shape() {
        let response = AppError::Gone("ailleurs".into()).into_response();
        assert_eq!(response.status(), StatusCode::GONE);
        let body = axum::body::to_bytes(response.into_body(), 1024).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value, serde_json::json!({ "error": { "code": "gone", "message": "ailleurs" } }));
    }
}
