//! Configuration lue dans l'environnement.
//!
//! Un secret se donne de préférence dans un fichier : pour toute variable secrète `NOM`
//! (adresses de la base, mot de passe d'administration, et tout secret à venir), `NOM_FILE`
//! nomme un fichier dont le contenu, sans le saut de ligne final, en tient lieu. Aucune variable
//! obligatoire ne porte donc de secret (architecture § 8.1).

use std::net::SocketAddr;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub listen: SocketAddr,
    /// Écoute interne de `/metrics` (`SYNALYSE_METRICS_LISTEN`) ; aucune si absente.
    pub metrics_listen: Option<SocketAddr>,
    pub database_url: String,
    /// Connexion du propriétaire du schéma (migrations, partitions). Par défaut, la même.
    pub owner_database_url: String,
    /// Certificat de l'autorité du serveur PostgreSQL (`SYNALYSE_DATABASE_CA_FILE`), pour
    /// `sslmode=verify-full` quand l'adresse ne nomme pas le sien (`sslrootcert`).
    pub database_ca_file: Option<PathBuf>,
    /// Adresse publique du service, par exemple `https://stats.exemple.fr`.
    pub base_url: String,
    /// Nombre de mandataires de confiance devant le service. 0 : l'adresse du
    /// visiteur est celle de la connexion ; 1 : c'est la dernière de `X-Forwarded-For`.
    pub trusted_proxies: usize,
    /// Dossier des fichiers écrits par le serveur (enregistrements de session).
    pub data_dir: std::path::PathBuf,
    /// Rôles du processus `serve` (`SYNALYSE_ROLES`).
    pub roles: Roles,
    /// Contacts de sécurité de l'exploitant (`SYNALYSE_SECURITY_CONTACT`), sous forme d'URI
    /// (`mailto:`, `https:`, `tel:`) : `/.well-known/security.txt` n'est servi que s'il y en a.
    pub security_contacts: Vec<String>,
    /// Budget d'admission des corps reçus, en octets (`SYNALYSE_INGEST_BUDGET_BYTES`, 24 Mio).
    pub ingest_budget_bytes: usize,
    /// Taille de la file d'écriture, en octets (`SYNALYSE_INGEST_QUEUE_BYTES`, 16 Mio).
    pub ingest_queue_bytes: usize,
    /// Connexions du pool partagé de `serve` (`SYNALYSE_DATABASE_POOL_SIZE`, 10) : API, tâches de
    /// fond, battement. Le rédacteur a les siennes en plus (`WRITER_CONNECTIONS`).
    pub database_pool_size: usize,
    /// Connexions HTTP servies à la fois sur l'écoute publique (`SYNALYSE_MAX_CONNECTIONS`).
    pub max_connections: usize,
    /// Vérifications de mot de passe (Argon2, 19 Mio chacune) à la fois
    /// (`SYNALYSE_PASSWORD_CHECKS`).
    pub password_checks: usize,
}

/// Écoute par défaut (`SYNALYSE_LISTEN`).
pub const DEFAULT_LISTEN: &str = "127.0.0.1:8292";
/// Adresse publique par défaut (`SYNALYSE_BASE_URL`) : celle d'un essai sur sa machine.
const DEFAULT_BASE_URL: &str = "http://localhost:8292";

/// Connexions réservées au rédacteur, hors du pool partagé : une pour la file en direct, une pour
/// la file d'import. Une API chargée ne fait pas attendre l'écriture des événements.
pub const WRITER_CONNECTIONS: usize = 2;
/// Connexions de la connexion propriétaire d'un serveur de rôle worker (partitions, purge du
/// journal d'audit).
pub const OWNER_CONNECTIONS: usize = 2;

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

    /// Rôles sous la forme de `SYNALYSE_ROLES`.
    pub fn names(&self) -> String {
        [("web", self.web), ("ingest", self.ingest), ("query", self.query), ("worker", self.worker)]
            .iter()
            .filter_map(|(name, on)| on.then_some(*name))
            .collect::<Vec<_>>()
            .join(",")
    }
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let listen = env_or("SYNALYSE_LISTEN", DEFAULT_LISTEN);
        let listen = listen.parse().map_err(|_| format!("SYNALYSE_LISTEN invalide : {listen}"))?;
        let metrics_listen = match std::env::var("SYNALYSE_METRICS_LISTEN").ok().filter(|v| !v.is_empty()) {
            Some(text) => Some(text.parse().map_err(|_| format!("SYNALYSE_METRICS_LISTEN invalide : {text}"))?),
            None => None,
        };
        let database_url = secret("SYNALYSE_DATABASE_URL")?
            .filter(|url| !url.is_empty())
            .ok_or("SYNALYSE_DATABASE_URL (ou SYNALYSE_DATABASE_URL_FILE) est obligatoire")?;
        let owner_database_url = secret("SYNALYSE_DATABASE_OWNER_URL")?
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| database_url.clone());
        let database_ca_file =
            std::env::var("SYNALYSE_DATABASE_CA_FILE").ok().filter(|v| !v.is_empty()).map(PathBuf::from);
        let base_url = base_url(&std::env::var("SYNALYSE_BASE_URL").unwrap_or_default())?;
        let proxies = env_or("SYNALYSE_TRUSTED_PROXIES", "0");
        let trusted_proxies = proxies.parse().map_err(|_| format!("SYNALYSE_TRUSTED_PROXIES invalide : {proxies}"))?;
        let data_dir = data_dir();
        let roles = match std::env::var("SYNALYSE_ROLES") {
            Ok(text) => Roles::parse(&text)?,
            Err(_) => Roles::default(),
        };
        let security_contacts = security_contacts(&std::env::var("SYNALYSE_SECURITY_CONTACT").unwrap_or_default())?;
        // Le budget d'admission tient au moins la part de décompression, un import de 8 Mio et la
        // part des envois publics (`admission::MIN_BUDGET`) ; la file, au moins 1 Mio.
        let ingest_budget_bytes =
            bytes("SYNALYSE_INGEST_BUDGET_BYTES", crate::admission::DEFAULT_BUDGET, crate::admission::MIN_BUDGET)?;
        let ingest_queue_bytes = bytes("SYNALYSE_INGEST_QUEUE_BYTES", crate::admission::DEFAULT_QUEUE, 1 << 20)?;
        let database_pool_size = count("SYNALYSE_DATABASE_POOL_SIZE", 10, 2, 200)?;
        let max_connections = count("SYNALYSE_MAX_CONNECTIONS", 1024, 16, 65_536)?;
        let password_checks = count("SYNALYSE_PASSWORD_CHECKS", 2, 1, 16)?;
        Ok(Self {
            listen,
            metrics_listen,
            database_url,
            owner_database_url,
            database_ca_file,
            base_url,
            trusted_proxies,
            data_dir,
            roles,
            security_contacts,
            ingest_budget_bytes,
            ingest_queue_bytes,
            database_pool_size,
            max_connections,
            password_checks,
        })
    }

    pub fn secure_cookies(&self) -> bool {
        self.base_url.starts_with("https://")
    }

    /// Adresse du traceur à poser sur les pages mesurées ; None tant que `SYNALYSE_BASE_URL`
    /// n'est pas réglée : l'interface donne alors l'adresse où elle est consultée.
    pub fn tracker_url(&self) -> Option<String> {
        tracker_url(&self.base_url)
    }
}

/// Dossier des fichiers écrits par le serveur.
pub fn data_dir() -> PathBuf {
    env_or("SYNALYSE_DATA_DIR", "./data").into()
}

/// Adresse publique du service, sans barre finale ; celle de développement si la variable est vide.
/// Une adresse incomplète est refusée : l'extrait à coller chercherait le traceur sur le site mesuré.
fn base_url(text: &str) -> Result<String, String> {
    let text = text.trim().trim_end_matches('/');
    if text.is_empty() {
        return Ok(DEFAULT_BASE_URL.into());
    }
    let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"));
    let strange = |c: char| c.is_whitespace() || c.is_control() || "?#@\"'<>\\".contains(c);
    match rest {
        Some(rest) if !rest.is_empty() && !rest.starts_with(['/', ':']) && !rest.contains(strange) => Ok(text.into()),
        _ => Err(format!("SYNALYSE_BASE_URL invalide : {text} (attendu : https://stats.exemple.fr)")),
    }
}

fn tracker_url(base_url: &str) -> Option<String> {
    (base_url != DEFAULT_BASE_URL).then(|| format!("{base_url}/c.js"))
}

/// Nombre lu dans `name`, de `min` à `max` ; `default` si la variable est absente ou vide.
pub fn count(name: &str, default: usize, min: usize, max: usize) -> Result<usize, String> {
    parse_count(name, std::env::var(name).ok().as_deref(), default, min, max)
}

fn parse_count(name: &str, text: Option<&str>, default: usize, min: usize, max: usize) -> Result<usize, String> {
    match text.filter(|v| !v.trim().is_empty()) {
        None => Ok(default),
        Some(text) => text
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|n| (min..=max).contains(n))
            .ok_or_else(|| format!("{name} invalide : {text} (de {min} à {max})")),
    }
}

/// Taille en octets lue dans `name` : un entier, de `min` à 4 Gio.
fn bytes(name: &str, default: usize, min: usize) -> Result<usize, String> {
    match std::env::var(name).ok().filter(|v| !v.trim().is_empty()) {
        None => Ok(default),
        Some(text) => text
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|n| (min..=4 << 30).contains(n))
            .ok_or_else(|| format!("{name} invalide : {text} (octets, de {min} à 4294967296)")),
    }
}

/// Contacts de `SYNALYSE_SECURITY_CONTACT`, séparés par des virgules : une adresse électronique
/// nue devient `mailto:` ; sinon une URI `mailto:`, `https:` ou `tel:` (RFC 9116 : une adresse web
/// est en https). Une valeur vide n'en donne aucun.
pub fn security_contacts(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for raw in text.split(',').map(str::trim).filter(|c| !c.is_empty()) {
        let invalid = || {
            format!(
                "SYNALYSE_SECURITY_CONTACT : contact invalide « {raw} » (adresse électronique, mailto:, https: ou tel:)"
            )
        };
        if raw.len() > 300 || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(invalid());
        }
        let lower = raw.to_ascii_lowercase();
        let contact = if lower.starts_with("mailto:") || lower.starts_with("tel:") {
            raw.to_string()
        } else if lower.starts_with("https://") {
            if raw.len() <= "https://".len() {
                return Err(invalid());
            }
            raw.to_string()
        } else if !raw.contains(':')
            && raw.split_once('@').is_some_and(|(user, host)| !user.is_empty() && host.contains('.'))
        {
            format!("mailto:{raw}")
        } else {
            return Err(invalid());
        };
        if contact.ends_with(':') {
            return Err(invalid());
        }
        out.push(contact);
    }
    Ok(out)
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

/// Valeur d'une variable secrète : `NOM`, ou le contenu du fichier nommé par `NOM_FILE`.
/// None si aucune des deux n'est donnée (une variable vide ne compte pas) ; une erreur si les
/// deux le sont, ou si le fichier ne se lit pas. Le message nomme la variable et le fichier,
/// jamais leur contenu.
pub fn secret(name: &str) -> Result<Option<String>, String> {
    secret_from(name, |key| std::env::var(key).ok(), |path| std::fs::read_to_string(path))
}

fn secret_from(
    name: &str,
    var: impl Fn(&str) -> Option<String>,
    read: impl Fn(&str) -> std::io::Result<String>,
) -> Result<Option<String>, String> {
    let file_key = format!("{name}_FILE");
    match (var(name).filter(|value| !value.is_empty()), var(&file_key).filter(|path| !path.is_empty())) {
        (Some(_), Some(_)) => Err(format!("{name} et {file_key} sont donnés tous les deux : gardez-en un seul")),
        (Some(value), None) => Ok(Some(value)),
        (None, Some(path)) => {
            let text = read(&path).map_err(|e| format!("{file_key} : lecture de {path} impossible ({e})"))?;
            // Un fichier écrit à la main finit souvent par un saut de ligne, qui n'appartient pas au secret.
            let value = text.strip_suffix('\n').map(|t| t.strip_suffix('\r').unwrap_or(t)).unwrap_or(&text);
            if value.is_empty() {
                return Err(format!("{file_key} : le fichier {path} est vide"));
            }
            Ok(Some(value.to_string()))
        }
        (None, None) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nombre de fils ou de connexions : absent ou vide, la valeur par défaut ; hors bornes ou
    /// illisible, une erreur qui nomme la variable.
    #[test]
    fn counts_are_bounded() {
        assert_eq!(parse_count("N", None, 10, 2, 200), Ok(10));
        assert_eq!(parse_count("N", Some("  "), 10, 2, 200), Ok(10));
        assert_eq!(parse_count("N", Some(" 5 "), 10, 2, 200), Ok(5));
        assert_eq!(parse_count("N", Some("200"), 10, 2, 200), Ok(200));
        for wrong in ["1", "201", "-3", "deux", "5.0"] {
            let error = parse_count("SYNALYSE_X", Some(wrong), 10, 2, 200).unwrap_err();
            assert!(error.starts_with("SYNALYSE_X invalide"), "{wrong} : {error}");
        }
    }

    #[test]
    fn the_tracker_follows_the_public_address() {
        assert_eq!(tracker_url("https://stats.exemple.fr").as_deref(), Some("https://stats.exemple.fr/c.js"));
        assert_eq!(tracker_url("https://exemple.fr/mesure").as_deref(), Some("https://exemple.fr/mesure/c.js"));
        assert_eq!(tracker_url(DEFAULT_BASE_URL), None, "adresse publique non réglée");
    }

    #[test]
    fn the_public_address_is_complete() {
        assert_eq!(base_url(" https://stats.exemple.fr/ ").unwrap(), "https://stats.exemple.fr");
        assert_eq!(base_url("http://127.0.0.1:8291/mesure/").unwrap(), "http://127.0.0.1:8291/mesure");
        for empty in ["", "  ", "/"] {
            assert_eq!(base_url(empty).unwrap(), DEFAULT_BASE_URL);
        }
        for wrong in [
            "stats.exemple.fr",
            "//stats.exemple.fr",
            "https://",
            "https:///x",
            "ftp://exemple.fr",
            "https://a b",
            "https://a/?x=1",
        ] {
            assert!(base_url(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn security_contacts_are_uris() {
        assert_eq!(security_contacts("").unwrap(), Vec::<String>::new());
        assert_eq!(security_contacts(" , ").unwrap(), Vec::<String>::new());
        assert_eq!(
            security_contacts("securite@exemple.fr, https://exemple.fr/securite ,tel:+33-1-23-45-67-89").unwrap(),
            ["mailto:securite@exemple.fr", "https://exemple.fr/securite", "tel:+33-1-23-45-67-89"]
        );
        assert_eq!(security_contacts("mailto:a@b.fr").unwrap(), ["mailto:a@b.fr"]);
        for bad in [
            "http://exemple.fr/securite",
            "https://",
            "mailto:",
            "exemple.fr",
            "@exemple.fr",
            "a@b",
            "a b@exemple.fr",
            "securite@exemple.fr\nExpires: 2000-01-01T00:00:00Z",
            "javascript:alert(1)",
        ] {
            assert!(security_contacts(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn roles_parse() {
        assert_eq!(Roles::default(), Roles::parse("web,ingest,query,worker").unwrap());
        let front = Roles::parse("web, ingest,query").unwrap();
        assert!(front.http() && !front.worker);
        let worker = Roles::parse("worker").unwrap();
        assert!(worker.worker && !worker.http());
        assert!(Roles::parse("web,cuisine").unwrap_err().contains("cuisine"));
        assert!(Roles::parse(" , ").is_err());
        assert_eq!(front.names(), "web,ingest,query");
        assert_eq!(Roles::parse(&Roles::default().names()).unwrap(), Roles::default());
    }

    #[test]
    fn secrets_come_from_a_variable_or_a_file() {
        fn files(path: &str) -> std::io::Result<String> {
            match path {
                "/run/secrets/url" => Ok("postgres://a:secret@db/s\n".to_string()),
                "/run/secrets/crlf" => Ok("mot-de-passe\r\n".to_string()),
                "/run/secrets/vide" => Ok("\n".to_string()),
                _ => Err(std::io::Error::new(std::io::ErrorKind::NotFound, "absent")),
            }
        }
        fn read(pairs: &'static [(&'static str, &'static str)], name: &str) -> Result<Option<String>, String> {
            secret_from(name, |key| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string()), files)
        }
        assert_eq!(read(&[("X", "valeur")], "X"), Ok(Some("valeur".into())));
        assert_eq!(read(&[("X_FILE", "/run/secrets/url")], "X"), Ok(Some("postgres://a:secret@db/s".into())));
        assert_eq!(read(&[("X_FILE", "/run/secrets/crlf")], "X"), Ok(Some("mot-de-passe".into())));
        assert_eq!(read(&[], "X"), Ok(None));
        let both = read(&[("X", "a"), ("X_FILE", "/run/secrets/url")], "X").unwrap_err();
        assert!(both.contains("X_FILE") && !both.contains("secret"), "{both}");
        let missing = read(&[("X_FILE", "/nulle-part")], "X").unwrap_err();
        assert!(missing.contains("/nulle-part"), "{missing}");
        assert!(read(&[("X_FILE", "/run/secrets/vide")], "X").unwrap_err().contains("vide"));
        // Un modèle Compose écrit souvent `X: ${X:-}` à côté de X_FILE : la variable vide ne compte pas.
        assert_eq!(
            read(&[("X", ""), ("X_FILE", "/run/secrets/url")], "X"),
            Ok(Some("postgres://a:secret@db/s".into()))
        );
        assert_eq!(read(&[("X", "")], "X"), Ok(None));
    }
}
