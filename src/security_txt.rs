//! `/.well-known/security.txt` (RFC 9116) : où signaler une vulnérabilité de cette instance.
//!
//! Servi seulement si l'exploitant donne un contact (`SYNALYSE_SECURITY_CONTACT`) : sans lui, 404.
//! Synalyse n'invente aucune adresse. La date d'expiration est calculée à chaque réponse : minuit
//! UTC du jour, plus 180 jours (la RFC la veut à moins d'un an). Le fichier dit tant que le service
//! tourne avec ce réglage que le contact vaut ; il cesse d'être servi si le réglage disparaît.
//!
//! Une vulnérabilité du logiciel lui-même se signale au projet (`SECURITY.md` du dépôt).

use axum::extract::State;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Duration, Utc};

use crate::AppState;
use crate::config::Config;
use crate::error::AppError;

/// Durée de validité annoncée, comptée depuis minuit UTC du jour.
const VALIDITY_DAYS: i64 = 180;

pub async fn serve(State(state): State<AppState>) -> Response {
    match render(&state.config, Utc::now()) {
        Some(text) => {
            let mut response = text.into_response();
            let headers = response.headers_mut();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=86400"));
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
            response
        }
        None => AppError::NotFound.into_response(),
    }
}

/// Texte du fichier, ou None sans contact.
pub fn render(config: &Config, now: DateTime<Utc>) -> Option<String> {
    if config.security_contacts.is_empty() {
        return None;
    }
    let midnight = now.date_naive().and_hms_opt(0, 0, 0).expect("minuit").and_utc();
    let expires = midnight + Duration::days(VALIDITY_DAYS);
    let mut text = String::from("# Signalement des vulnérabilités de cette instance de Synalyse.\n");
    for contact in &config.security_contacts {
        text.push_str(&format!("Contact: {contact}\n"));
    }
    text.push_str(&format!("Expires: {}\n", expires.format("%Y-%m-%dT%H:%M:%SZ")));
    text.push_str("Preferred-Languages: fr, en\n");
    // L'adresse canonique n'a de sens qu'en https, où le fichier est authentifié par le certificat.
    if config.base_url.starts_with("https://") {
        text.push_str(&format!("Canonical: {}/.well-known/security.txt\n", config.base_url));
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Roles;

    fn config(contacts: &[&str], base_url: &str) -> Config {
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            metrics_listen: None,
            database_url: String::new(),
            owner_database_url: String::new(),
            database_ca_file: None,
            base_url: base_url.into(),
            trusted_proxies: 0,
            data_dir: "./data".into(),
            roles: Roles::default(),
            security_contacts: contacts.iter().map(|c| c.to_string()).collect(),
            ingest_budget_bytes: crate::admission::DEFAULT_BUDGET,
            ingest_queue_bytes: crate::admission::DEFAULT_QUEUE,
            database_pool_size: 10,
            max_connections: 1024,
            password_checks: 2,
        }
    }

    #[test]
    fn nothing_is_served_without_a_contact() {
        assert_eq!(render(&config(&[], "https://stats.exemple.fr"), Utc::now()), None);
    }

    #[test]
    fn the_file_follows_rfc_9116() {
        let now: DateTime<Utc> = "2026-12-05T17:42:10Z".parse().unwrap();
        let text = render(
            &config(&["mailto:securite@exemple.fr", "https://exemple.fr/securite"], "https://stats.exemple.fr"),
            now,
        )
        .unwrap();
        assert_eq!(
            text,
            "# Signalement des vulnérabilités de cette instance de Synalyse.\n\
             Contact: mailto:securite@exemple.fr\n\
             Contact: https://exemple.fr/securite\n\
             Expires: 2027-06-03T00:00:00Z\n\
             Preferred-Languages: fr, en\n\
             Canonical: https://stats.exemple.fr/.well-known/security.txt\n"
        );
        // L'expiration ne bouge qu'une fois par jour, et reste à moins d'un an.
        let later = render(&config(&["mailto:a@b.fr"], "https://s.fr"), now + Duration::hours(5)).unwrap();
        assert!(later.contains("Expires: 2027-06-03T00:00:00Z"));
        // Sans https, pas d'adresse canonique.
        let plain = render(&config(&["mailto:a@b.fr"], "http://localhost:8292"), now).unwrap();
        assert!(!plain.contains("Canonical"));
    }
}
