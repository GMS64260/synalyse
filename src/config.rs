//! Configuration lue dans l'environnement.

use std::net::SocketAddr;

#[derive(Debug, Clone)]
pub struct Config {
    pub listen: SocketAddr,
    pub database_url: String,
    /// Connexion du propriétaire du schéma (migrations, partitions). Par défaut, la même.
    pub owner_database_url: String,
    /// Adresse publique du service, par exemple `https://stats.exemple.fr`.
    pub base_url: String,
    /// Nombre de mandataires de confiance devant le service. 0 : l'adresse du
    /// visiteur est celle de la connexion ; 1 : c'est la dernière de `X-Forwarded-For`.
    pub trusted_proxies: usize,
    /// Dossier des fichiers écrits par le serveur (enregistrements de session).
    pub data_dir: std::path::PathBuf,
    /// Rôles du processus `serve` (`SYNALYSE_ROLES`).
    pub roles: Roles,
}

/// Rôles d'un processus `serve` (architecture, principe P1) : `web`, `ingest` et `query`
/// répondent en HTTP ; `worker` lance les tâches de fond et tient seul la connexion propriétaire.
/// Tous par défaut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Roles {
    pub web: bool,
    pub ingest: bool,
    pub query: bool,
    pub worker: bool,
}

impl Default for Roles {
    fn default() -> Self {
        Self { web: true, ingest: true, query: true, worker: true }
    }
}

impl Roles {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut roles = Self { web: false, ingest: false, query: false, worker: false };
        for name in text.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            match name {
                "web" => roles.web = true,
                "ingest" => roles.ingest = true,
                "query" => roles.query = true,
                "worker" => roles.worker = true,
                other => {
                    return Err(format!("SYNALYSE_ROLES : rôle inconnu « {other} » (web, ingest, query, worker)"));
                }
            }
        }
        if roles == (Self { web: false, ingest: false, query: false, worker: false }) {
            return Err("SYNALYSE_ROLES ne nomme aucun rôle (web, ingest, query, worker)".into());
        }
        Ok(roles)
    }

    /// Le processus répond aux routes HTTP de l'application ; sinon, seulement à `/healthz`.
    pub fn http(&self) -> bool {
        self.web || self.ingest || self.query
    }
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let listen = env_or("SYNALYSE_LISTEN", "127.0.0.1:8292");
        let listen = listen.parse().map_err(|_| format!("SYNALYSE_LISTEN invalide : {listen}"))?;
        let database_url =
            std::env::var("SYNALYSE_DATABASE_URL").map_err(|_| "SYNALYSE_DATABASE_URL est obligatoire".to_string())?;
        let owner_database_url = std::env::var("SYNALYSE_DATABASE_OWNER_URL")
            .ok()
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| database_url.clone());
        let base_url = env_or("SYNALYSE_BASE_URL", "http://localhost:8292").trim_end_matches('/').to_string();
        let proxies = env_or("SYNALYSE_TRUSTED_PROXIES", "0");
        let trusted_proxies = proxies.parse().map_err(|_| format!("SYNALYSE_TRUSTED_PROXIES invalide : {proxies}"))?;
        let data_dir = env_or("SYNALYSE_DATA_DIR", "./data").into();
        let roles = match std::env::var("SYNALYSE_ROLES") {
            Ok(text) => Roles::parse(&text)?,
            Err(_) => Roles::default(),
        };
        Ok(Self { listen, database_url, owner_database_url, base_url, trusted_proxies, data_dir, roles })
    }

    pub fn secure_cookies(&self) -> bool {
        self.base_url.starts_with("https://")
    }
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_parse() {
        assert_eq!(Roles::default(), Roles::parse("web,ingest,query,worker").unwrap());
        let front = Roles::parse("web, ingest,query").unwrap();
        assert!(front.http() && !front.worker);
        let worker = Roles::parse("worker").unwrap();
        assert!(worker.worker && !worker.http());
        assert!(Roles::parse("web,cuisine").unwrap_err().contains("cuisine"));
        assert!(Roles::parse(" , ").is_err());
    }
}
