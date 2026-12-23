//! Authentification : session de l'interface (cookie) ou jeton d'API (en-tête Authorization).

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
    /// Effacer des personnes, et rien d'autre.
    Erase,
    Admin,
}

impl Scope {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "read" => Some(Self::Read),
            "read_personal" => Some(Self::ReadPersonal),
            "ingest" => Some(Self::Ingest),
            "erase" => Some(Self::Erase),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }
}

/// Ce qu'ouvre un jeton d'API : un projet, ou tous ceux d'une organisation, présents et à venir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Project(i64),
    Org(i64),
}

impl Target {
    /// Colonnes `project_id` et `org_id` de `api_tokens` : l'une des deux seulement.
    pub fn columns(self) -> (Option<i64>, Option<i64>) {
        match self {
            Self::Project(id) => (Some(id), None),
            Self::Org(id) => (None, Some(id)),
        }
    }

    fn from_columns(project: Option<i64>, org: Option<i64>) -> Option<Self> {
        project.map(Self::Project).or(org.map(Self::Org))
    }
}

/// Qui appelle l'API. Les droits se décident dans `authz::check`.
#[derive(Debug, Clone)]
pub enum Principal {
    /// Utilisateur de l'interface ; `staff` : compte du support (`users.support_staff`).
    User { id: i64, staff: bool },
    /// Jeton d'API, limité à son projet ou aux projets de son organisation.
    Token { id: i64, target: Target, scope: Scope },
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
          RETURNING id, project_id, org_id, scope",
            &[&hash.as_slice()],
        )
        .await?
        .ok_or(AppError::Unauthorized)?;
    let scope: String = row.get(3);
    Ok(Principal::Token {
        id: row.get(0),
        target: Target::from_columns(row.get(1), row.get(2)).ok_or(AppError::Unauthorized)?,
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

/// Limiteur des essais de connexion, partagé par les serveurs (table `login_attempts`,
/// migration 0013) : huit échecs par quart d'heure pour une même adresse électronique, et trente
/// refus sur des comptes inconnus pour une même adresse IP (essais d'adresses en série). La clé
/// est une empreinte salée par le sel du jour : ni l'adresse électronique ni l'adresse IP ne sont
/// stockées en clair.
pub mod limiter {
    use std::net::IpAddr;

    use tokio_postgres::GenericClient;

    use crate::error::AppError;
    use crate::ids;

    /// Durée de la fenêtre, en secondes.
    pub const WINDOW_SECONDS: i32 = 900;
    /// Échecs d'une adresse électronique au-delà desquels ses essais sont refusés.
    pub const MAX_FAILURES: i32 = 8;
    /// Échecs d'une adresse IP, comptes connus ou non, au-delà desquels ses essais sont refusés :
    /// un bourrage d'identifiants (un essai par compte) est freiné, et le seuil ne dit pas si un
    /// compte existe.
    pub const MAX_FAILURES_PER_ADDRESS: i32 = 50;

    /// Clé d'une adresse électronique.
    pub fn email_key(salt: &[u8; 32], email: &str) -> [u8; 32] {
        ids::sha256(&[b"synalyse:login:email", salt, email.as_bytes()])
    }

    /// Clé d'une adresse IP : l'adresse IPv4, ou le /64 d'une adresse IPv6 (un hôte en a
    /// d'ordinaire un entier, et en changerait à chaque essai).
    pub fn address_key(salt: &[u8; 32], ip: IpAddr) -> [u8; 32] {
        ids::sha256(&[b"synalyse:login:ip", salt, network(ip).as_bytes()])
    }

    /// La même, pour les mots de passe des liens de partage : un lecteur qui se trompe ne ferme pas la connexion
    /// des comptes à ses voisins de réseau.
    pub fn visitor_key(salt: &[u8; 32], ip: IpAddr) -> [u8; 32] {
        ids::sha256(&[b"synalyse:partage:ip", salt, network(ip).as_bytes()])
    }

    fn network(ip: IpAddr) -> String {
        match ip {
            IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
                Some(v4) => v4.to_string(),
                None => {
                    let s = v6.segments();
                    format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
                }
            },
            IpAddr::V4(v4) => v4.to_string(),
        }
    }

    /// Vrai si la clé a atteint `max` échecs dans la fenêtre en cours.
    pub async fn blocked(client: &impl GenericClient, key: &[u8; 32], max: i32) -> Result<bool, AppError> {
        let row = client
            .query_opt(
                "SELECT 1 FROM login_attempts
                  WHERE key = $1 AND failures >= $2 AND window_start > now() - make_interval(secs => $3)",
                &[&key.as_slice(), &max, &f64::from(WINDOW_SECONDS)],
            )
            .await?;
        Ok(row.is_some())
    }

    /// Vrai au premier essai refusé d'une fenêtre de blocage, faux ensuite (et d'un serveur à
    /// l'autre) : de quoi journaliser le blocage une fois.
    pub async fn first_block(client: &impl GenericClient, key: &[u8; 32]) -> Result<bool, AppError> {
        let n = client
            .execute("UPDATE login_attempts SET logged = true WHERE key = $1 AND NOT logged", &[&key.as_slice()])
            .await?;
        Ok(n > 0)
    }

    /// Compte un échec ; une fenêtre échue repart de zéro.
    pub async fn record_failure(client: &impl GenericClient, key: &[u8; 32]) -> Result<(), AppError> {
        client
            .execute(
                "INSERT INTO login_attempts AS a (key, window_start, failures) VALUES ($1, now(), 1)
                 ON CONFLICT (key) DO UPDATE SET
                     failures = CASE WHEN a.window_start > now() - make_interval(secs => $2) THEN a.failures + 1 ELSE 1 END,
                     logged = a.logged AND a.window_start > now() - make_interval(secs => $2),
                     window_start = CASE WHEN a.window_start > now() - make_interval(secs => $2)
                                         THEN a.window_start ELSE now() END",
                &[&key.as_slice(), &f64::from(WINDOW_SECONDS)],
            )
            .await?;
        Ok(())
    }

    /// Oublie les échecs d'une clé (connexion réussie).
    pub async fn reset(client: &impl GenericClient, key: &[u8; 32]) -> Result<(), AppError> {
        client.execute("DELETE FROM login_attempts WHERE key = $1", &[&key.as_slice()]).await?;
        Ok(())
    }

    /// Retire les fenêtres échues (tâche `salts_purge`).
    pub async fn purge(client: &impl GenericClient) -> Result<u64, AppError> {
        Ok(client
            .execute(
                "DELETE FROM login_attempts WHERE window_start <= now() - make_interval(secs => $1)",
                &[&f64::from(WINDOW_SECONDS)],
            )
            .await?)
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
    fn limiter_keys_never_hold_the_address() {
        let (a, b) = ([1u8; 32], [2u8; 32]);
        let ip: std::net::IpAddr = "203.0.113.7".parse().unwrap();
        assert_eq!(limiter::email_key(&a, "x@y.z"), limiter::email_key(&a, "x@y.z"));
        assert_ne!(limiter::email_key(&a, "x@y.z"), limiter::email_key(&b, "x@y.z"), "autre jour, autre clé");
        assert_ne!(limiter::address_key(&a, ip), limiter::email_key(&a, "203.0.113.7"), "deux espaces de clés");
        let v6 = |s: &str| limiter::address_key(&a, s.parse().unwrap());
        assert_eq!(v6("2001:db8:1:2::1"), v6("2001:db8:1:2:ffff::9"), "un /64, un compteur");
        assert_ne!(v6("2001:db8:1:2::1"), v6("2001:db8:1:3::1"));
        assert_eq!(v6("::ffff:203.0.113.7"), limiter::address_key(&a, ip), "IPv4 vue en IPv6");
    }
}
