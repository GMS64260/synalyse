//! Authentification : session de l'interface (cookie) ou jeton d'API (en-tête Authorization).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::FromRequestParts;
use axum::http::header;
use axum::http::request::Parts;

use crate::AppState;
use crate::error::AppError;
use crate::ids;

pub const SESSION_COOKIE: &str = "synalyse_session";
pub const SESSION_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Lecture des analyses.
    Read,
    /// Lecture des analyses, des personnes et des enregistrements.
    ReadPersonal,
    Ingest,
    Admin,
}

impl Scope {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "read" => Some(Self::Read),
            "read_personal" => Some(Self::ReadPersonal),
            "ingest" => Some(Self::Ingest),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }
}

/// Qui appelle l'API. Les droits se décident dans `authz::check`.
#[derive(Debug, Clone)]
pub enum Principal {
    /// Utilisateur de l'interface ; `staff` : compte du support (`users.support_staff`).
    User { id: i64, staff: bool },
    /// Jeton d'API, limité à son projet.
    Token { id: i64, project_id: i64, scope: Scope },
}

pub fn cookie_value<'a>(headers: &'a axum::http::HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(k, v)| (k == name).then_some(v))
}

pub fn token_hash(token: &str) -> [u8; 32] {
    ids::sha256(&[token.as_bytes()])
}

/// Jeton d'API valide : le principal qu'il représente.
pub async fn authenticate_token(client: &tokio_postgres::Client, token: &str) -> Result<Principal, AppError> {
    let hash = token_hash(token);
    let row = client
        .query_opt(
            "UPDATE api_tokens SET last_used_at = now()
              WHERE token_hash = $1 AND revoked_at IS NULL
          RETURNING id, project_id, scope",
            &[&hash.as_slice()],
        )
        .await?
        .ok_or(AppError::Unauthorized)?;
    let scope: String = row.get(2);
    Ok(Principal::Token {
        id: row.get(0),
        project_id: row.get(1),
        scope: Scope::parse(&scope).ok_or(AppError::Unauthorized)?,
    })
}

impl FromRequestParts<AppState> for Principal {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let bearer = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim);
        // Ni jeton ni cookie : 401 sans prendre de connexion à la base.
        let cookie = cookie_value(&parts.headers, SESSION_COOKIE);
        if bearer.is_none() && cookie.is_none() {
            return Err(AppError::Unauthorized);
        }
        let client = state.pool.get().await?;

        if let Some(token) = bearer {
            return authenticate_token(&client, token).await;
        }

        let token = cookie.ok_or(AppError::Unauthorized)?;
        let hash = token_hash(token);
        let row = client
            .query_opt(
                "UPDATE user_sessions s SET last_seen_at = now()
                   FROM users u
                  WHERE s.token_hash = $1 AND s.expires_at > now() AND u.id = s.user_id AND u.disabled_at IS NULL
              RETURNING s.user_id, u.support_staff",
                &[&hash.as_slice()],
            )
            .await?
            .ok_or(AppError::Unauthorized)?;
        Ok(Principal::User { id: row.get(0), staff: row.get(1) })
    }
}

/// Limite les essais de connexion par adresse e-mail : huit échecs par quart d'heure.
#[derive(Default)]
pub struct LoginLimiter {
    /// Adresse → (échecs, début de la fenêtre, blocage déjà journalisé).
    failures: Mutex<HashMap<String, (u32, Instant, bool)>>,
}

const LOGIN_WINDOW: Duration = Duration::from_secs(900);
const LOGIN_MAX_FAILURES: u32 = 8;

impl LoginLimiter {
    pub fn blocked(&self, key: &str) -> bool {
        let failures = self.failures.lock().expect("verrou du limiteur");
        failures
            .get(key)
            .is_some_and(|(count, since, _)| *count >= LOGIN_MAX_FAILURES && since.elapsed() < LOGIN_WINDOW)
    }

    /// Vrai au premier essai refusé d'une fenêtre de blocage, faux ensuite : de quoi journaliser
    /// le blocage une fois.
    pub fn first_block(&self, key: &str) -> bool {
        let mut failures = self.failures.lock().expect("verrou du limiteur");
        match failures.get_mut(key) {
            Some((_, _, logged)) if !*logged => {
                *logged = true;
                true
            }
            _ => false,
        }
    }

    pub fn record_failure(&self, key: &str) {
        let mut failures = self.failures.lock().expect("verrou du limiteur");
        if failures.len() > 100_000 {
            failures.retain(|_, (_, since, _)| since.elapsed() < LOGIN_WINDOW);
        }
        let entry = failures.entry(key.to_string()).or_insert((0, Instant::now(), false));
        if entry.1.elapsed() >= LOGIN_WINDOW {
            *entry = (0, Instant::now(), false);
        }
        entry.0 += 1;
    }

    pub fn reset(&self, key: &str) {
        self.failures.lock().expect("verrou du limiteur").remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, HeaderValue};

    #[test]
    fn reads_cookies() {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("a=1; synalyse_session=abc; b=2"));
        assert_eq!(cookie_value(&h, SESSION_COOKIE), Some("abc"));
        assert_eq!(cookie_value(&h, "session"), None, "pas de correspondance sur un suffixe");
    }

    #[test]
    fn limiter_blocks_after_repeated_failures() {
        let limiter = LoginLimiter::default();
        for _ in 0..LOGIN_MAX_FAILURES - 1 {
            limiter.record_failure("a@b.c");
        }
        assert!(!limiter.blocked("a@b.c"));
        limiter.record_failure("a@b.c");
        assert!(limiter.blocked("a@b.c"));
        assert!(limiter.first_block("a@b.c"), "le premier refus est journalisé");
        assert!(!limiter.first_block("a@b.c"), "les suivants non");
        assert!(!limiter.blocked("autre@b.c"));
        limiter.reset("a@b.c");
        assert!(!limiter.blocked("a@b.c"));
    }
}
