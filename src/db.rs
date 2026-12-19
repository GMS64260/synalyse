//! Connexion PostgreSQL et calendrier des partitions mensuelles.
//! Les migrations et les partitions passent par la connexion propriétaire (`crate::maint`).
//!
//! TLS : rustls avec le fournisseur `ring` (architecture § 8.6). Le mode se lit dans l'adresse,
//! comme pour libpq (`sslmode`) :
//! - `disable` : jamais de TLS ;
//! - `prefer` (défaut, comme libpq) : TLS si le serveur le propose, sans vérifier le certificat ;
//! - `require` : TLS obligatoire, sans vérifier le certificat (chiffrement seul) ;
//! - `verify-full` : TLS obligatoire, certificat vérifié contre une autorité donnée en fichier
//!   (`sslrootcert=` dans l'adresse, ou `SYNALYSE_DATABASE_CA_FILE`) et nom d'hôte vérifié.
//!
//! `verify-ca` n'est pas pris en charge : il vérifie la chaîne sans le nom, ce que `verify-full`
//! fait mieux. La liaison de canal (`channel_binding`) n'est pas fournie.
//!
//! Socket Unix (`host=/run/postgresql`) : TLS ne s'y applique pas, la connexion est en clair quel
//! que soit le mode, comme avec libpq (un avertissement pour `require` et `verify-full`).
//! `hostaddr` sans `host` : `prefer` passe en clair, `require` et `verify-full` sont refusés,
//! faute d'un nom à présenter au serveur.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use chrono::{Datelike, NaiveDate};
use deadpool_postgres::{Manager, ManagerConfig, Pool, RecyclingMethod};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_postgres::config::SslMode;
use tokio_postgres::tls::{ChannelBinding, MakeTlsConnect, TlsConnect, TlsStream};

/// Mode TLS d'une adresse de connexion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tls {
    Disable,
    Prefer,
    Require,
    VerifyFull,
}

impl Tls {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "disable" => Ok(Self::Disable),
            "prefer" | "allow" => Ok(Self::Prefer),
            "require" => Ok(Self::Require),
            "verify-full" => Ok(Self::VerifyFull),
            "verify-ca" => Err("sslmode=verify-ca n'est pas pris en charge : utilisez verify-full, qui vérifie aussi \
                                le nom du serveur"
                .into()),
            other => Err(format!("sslmode inconnu « {other} » (disable, prefer, require, verify-full)")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Disable => "disable",
            Self::Prefer => "prefer",
            Self::Require => "require",
            Self::VerifyFull => "verify-full",
        }
    }
}

/// Adresse de connexion débarrassée de `sslmode` et `sslrootcert`, que tokio-postgres ne connaît
/// pas tous, avec le mode TLS et le certificat d'autorité qu'elle nommait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub url: String,
    pub tls: Tls,
    pub root_cert: Option<PathBuf>,
}

/// Décode les `%xx` d'un paramètre d'adresse.
fn percent_decode(value: &str) -> String {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(high * 16 + low);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Sépare le mode TLS de l'adresse, sous forme d'URL (`postgres://…?sslmode=…`) ou de paires
/// `clé=valeur`. Sans `sslmode`, le mode est `prefer`, comme pour libpq.
pub fn split_tls(url: &str) -> Result<Target, String> {
    let mut tls = None;
    let mut root_cert = None;
    let mut take = |key: &str, value: String| -> Result<bool, String> {
        match key {
            "sslmode" => tls = Some(Tls::parse(&value)?),
            // libpq 16 lit `system` comme « les autorités du système » ; ici, ce serait un fichier.
            "sslrootcert" if value == "system" => {
                return Err("sslrootcert=system n'est pas pris en charge : nommez le fichier des autorités \
                            (par exemple /etc/ssl/certs/ca-certificates.crt)"
                    .into());
            }
            "sslrootcert" => root_cert = Some(PathBuf::from(value)),
            _ => return Ok(false),
        }
        Ok(true)
    };
    let rest = if url.starts_with("postgres://") || url.starts_with("postgresql://") {
        match url.split_once('?') {
            None => url.to_string(),
            Some((base, query)) => {
                let mut kept = Vec::new();
                for pair in query.split('&').filter(|p| !p.is_empty()) {
                    let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                    if !take(key, percent_decode(value))? {
                        kept.push(pair);
                    }
                }
                if kept.is_empty() { base.to_string() } else { format!("{base}?{}", kept.join("&")) }
            }
        }
    } else {
        // Paires « clé=valeur » séparées par des espaces ; une valeur entre apostrophes peut en contenir.
        let mut kept = Vec::new();
        let mut chars = url.char_indices().peekable();
        while let Some(&(start, c)) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
                continue;
            }
            let mut end = start;
            let mut quoted = false;
            while let Some(&(i, c)) = chars.peek() {
                if c == '\'' {
                    quoted = !quoted;
                } else if c == '\\' && quoted {
                    chars.next();
                } else if c.is_whitespace() && !quoted {
                    break;
                }
                end = i + c.len_utf8();
                chars.next();
            }
            let pair = &url[start..end];
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = value.trim_matches('\'').replace("\\'", "'");
            if !take(key.trim(), value)? {
                kept.push(pair);
            }
        }
        kept.join(" ")
    };
    Ok(Target { url: rest, tls: tls.unwrap_or(Tls::Prefer), root_cert })
}

/// Ouvre un pool. `application` nomme les connexions dans `pg_stat_activity`. `ca_file`
/// (`SYNALYSE_DATABASE_CA_FILE`) sert quand l'adresse ne nomme pas son certificat d'autorité.
pub fn connect(database_url: &str, ca_file: Option<&Path>, max_size: usize, application: &str) -> Result<Pool, String> {
    let target = split_tls(database_url)?;
    let mut config: tokio_postgres::Config =
        target.url.parse().map_err(|_| "adresse de base de données invalide".to_string())?;
    // Les « CREATE … IF NOT EXISTS » des migrations et des partitions n'ont pas à remplir le journal.
    config.options("-c client_min_messages=warning");
    config.application_name(application);
    let manager_config = ManagerConfig { recycling_method: RecyclingMethod::Fast };
    let (tls, warning) = effective_tls(target.tls, &config)?;
    if let Some(warning) = warning {
        tracing::warn!(application, sslmode = target.tls.name(), "{warning}");
    }
    tracing::debug!(application, tls = tls.name(), "pool PostgreSQL");
    let manager = match tls {
        Tls::Disable => {
            config.ssl_mode(SslMode::Disable);
            Manager::from_config(config, tokio_postgres::NoTls, manager_config)
        }
        mode => {
            config.ssl_mode(if mode == Tls::Prefer { SslMode::Prefer } else { SslMode::Require });
            let root = target.root_cert.as_deref().or(ca_file);
            Manager::from_config(config, RustlsConnect::new(mode, root)?, manager_config)
        }
    };
    // Délai d'attente d'une connexion : une base saturée donne une erreur, pas un serveur figé.
    // La connexion rendue le plus récemment sert la première : en régime calme, les autres
    // vieillissent, et le battement ferme celles qui n'ont pas servi depuis cinq minutes (en file
    // FIFO, elles serviraient toutes à tour de rôle et resteraient ouvertes).
    Pool::builder(manager)
        .max_size(max_size)
        .queue_mode(deadpool_postgres::QueueMode::Lifo)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .wait_timeout(Some(std::time::Duration::from_secs(5)))
        .build()
        .map_err(|e| e.to_string())
}

/// Mode TLS appliqué à une configuration, et l'avertissement à journaliser s'il diffère du mode
/// demandé. Hôtes tous des sockets Unix : en clair, comme libpq. `hostaddr` sans `host` : aucun
/// nom à présenter au serveur, tokio-postgres refuserait la poignée de main.
fn effective_tls(mode: Tls, config: &tokio_postgres::Config) -> Result<(Tls, Option<&'static str>), String> {
    use tokio_postgres::config::Host;
    let hosts = config.get_hosts();
    let unix_only = !hosts.is_empty() && hosts.iter().all(|h| !matches!(h, Host::Tcp(_)));
    let nameless = hosts.is_empty() && !config.get_hostaddrs().is_empty();
    match mode {
        Tls::Disable => Ok((Tls::Disable, None)),
        Tls::Prefer if unix_only || nameless => Ok((Tls::Disable, None)),
        Tls::Require | Tls::VerifyFull if unix_only => {
            Ok((Tls::Disable, Some("TLS ne s'applique pas à un socket Unix : connexion locale en clair, comme libpq")))
        }
        Tls::Require | Tls::VerifyFull if nameless => Err(format!(
            "sslmode={} demande un nom d'hôte (host=…) à présenter au serveur : hostaddr seul ne suffit pas",
            mode.name()
        )),
        mode => Ok((mode, None)),
    }
}

/// Utilisateur PostgreSQL d'une adresse de connexion.
pub fn user_of(database_url: &str) -> Option<String> {
    split_tls(database_url).ok()?.url.parse::<tokio_postgres::Config>().ok()?.get_user().map(str::to_string)
}

/// Fournisseur cryptographique ring (architecture § 8.6). rustls 0.23.48 le marque déprécié :
/// ring n'offre pas d'échange de clés post-quantique. Le choix reste celui de l'architecture
/// (licences, construction sans outil C++), à revoir avec elle ; la connexion vise PostgreSQL.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Connecteur TLS de tokio-postgres fondé sur rustls.
#[derive(Clone)]
pub struct RustlsConnect {
    config: Arc<ClientConfig>,
}

impl RustlsConnect {
    fn new(mode: Tls, root: Option<&Path>) -> Result<Self, String> {
        let provider = provider();
        let builder = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("TLS : {e}"))?;
        let config = if mode == Tls::VerifyFull {
            let Some(root) = root else {
                return Err("sslmode=verify-full demande le certificat de l'autorité du serveur : \
                            SYNALYSE_DATABASE_CA_FILE, ou sslrootcert= dans l'adresse"
                    .into());
            };
            let mut roots = RootCertStore::empty();
            let certificates = CertificateDer::pem_file_iter(root)
                .map_err(|e| format!("certificat d'autorité {} : {e}", root.display()))?;
            for certificate in certificates {
                let certificate = certificate.map_err(|e| format!("certificat d'autorité {} : {e}", root.display()))?;
                roots.add(certificate).map_err(|e| format!("certificat d'autorité {} : {e}", root.display()))?;
            }
            if roots.is_empty() {
                return Err(format!("certificat d'autorité {} : aucun certificat PEM", root.display()));
            }
            builder.with_root_certificates(roots).with_no_client_auth()
        } else {
            // prefer et require : chiffrement sans vérification du certificat, comme libpq.
            builder.dangerous().with_custom_certificate_verifier(Arc::new(EncryptOnly(provider))).with_no_client_auth()
        };
        Ok(Self { config: Arc::new(config) })
    }
}

/// Accepte tout certificat, mais vérifie les signatures de la poignée de main : `require` chiffre
/// sans authentifier le serveur (sémantique de libpq).
#[derive(Debug)]
struct EncryptOnly(Arc<CryptoProvider>);

impl ServerCertVerifier for EncryptOnly {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

impl<S> MakeTlsConnect<S> for RustlsConnect
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    type Stream = RustlsStream<S>;
    type TlsConnect = RustlsConnector;
    type Error = rustls::pki_types::InvalidDnsNameError;

    /// tokio-postgres l'appelle pour chaque hôte avant toute négociation, avec un nom vide pour
    /// un socket Unix ou un `hostaddr` seul : ce n'est pas une erreur ici. Sans nom, il n'ira pas
    /// jusqu'à la poignée de main (le serveur répond « N » sur un socket, ou tokio-postgres refuse).
    fn make_tls_connect(&mut self, domain: &str) -> Result<RustlsConnector, Self::Error> {
        let name = if domain.is_empty() { None } else { Some(ServerName::try_from(domain.to_string())?) };
        Ok(RustlsConnector { config: self.config.clone(), name })
    }
}

pub struct RustlsConnector {
    config: Arc<ClientConfig>,
    name: Option<ServerName<'static>>,
}

impl<S> TlsConnect<S> for RustlsConnector
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    type Stream = RustlsStream<S>;
    type Error = std::io::Error;
    type Future = Pin<Box<dyn Future<Output = Result<RustlsStream<S>, std::io::Error>> + Send>>;

    fn connect(self, stream: S) -> Self::Future {
        Box::pin(async move {
            let name = self.name.ok_or_else(|| std::io::Error::other("TLS sans nom d'hôte"))?;
            let stream = tokio_rustls::TlsConnector::from(self.config).connect(name, stream).await?;
            Ok(RustlsStream(Box::new(stream)))
        })
    }
}

pub struct RustlsStream<S>(Box<tokio_rustls::client::TlsStream<S>>);

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for RustlsStream<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut *self.0).poll_read(cx, buf)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for RustlsStream<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut *self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut *self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut *self.0).poll_shutdown(cx)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> TlsStream for RustlsStream<S> {
    fn channel_binding(&self) -> ChannelBinding {
        ChannelBinding::none()
    }
}

/// Premier jour du mois d'une date.
pub fn month_of(day: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(day.year(), day.month(), 1).expect("premier du mois")
}

pub fn next_month(month: NaiveDate) -> NaiveDate {
    if month.month() == 12 {
        NaiveDate::from_ymd_opt(month.year() + 1, 1, 1).expect("janvier")
    } else {
        NaiveDate::from_ymd_opt(month.year(), month.month() + 1, 1).expect("mois suivant")
    }
}

/// Mois (premier jour, UTC) de `first` à `last` compris.
pub fn months_between(first: NaiveDate, last: NaiveDate) -> Vec<NaiveDate> {
    let mut months = Vec::new();
    let mut month = month_of(first);
    while month <= last {
        months.push(month);
        month = next_month(month);
    }
    months
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_boundaries() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        assert_eq!(month_of(d), NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        assert_eq!(next_month(month_of(d)), NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
        let f = NaiveDate::from_ymd_opt(2028, 2, 29).unwrap();
        assert_eq!(next_month(month_of(f)), NaiveDate::from_ymd_opt(2028, 3, 1).unwrap());
    }

    #[test]
    fn months_cover_the_span() {
        let d = |s: &str| s.parse::<NaiveDate>().unwrap();
        assert_eq!(
            months_between(d("2026-11-30"), d("2027-01-02")),
            [d("2026-11-01"), d("2026-12-01"), d("2027-01-01")]
        );
        assert_eq!(months_between(d("2026-11-03"), d("2026-11-04")), [d("2026-11-01")]);
        assert!(months_between(d("2026-12-01"), d("2026-11-30")).is_empty());
    }

    #[test]
    fn users_of_connection_urls() {
        assert_eq!(user_of("postgres://synalyse_app:x@db/synalyse").as_deref(), Some("synalyse_app"));
        assert_eq!(user_of("host=db user=proprietaire dbname=synalyse").as_deref(), Some("proprietaire"));
        assert_eq!(user_of("postgres://a:x@db/s?sslmode=verify-full&sslrootcert=/ca.pem").as_deref(), Some("a"));
        assert_eq!(user_of("pas une adresse"), None);
    }

    #[test]
    fn tls_modes_are_read_from_the_address() {
        let t = split_tls("postgres://a:b@db/s").unwrap();
        assert_eq!((t.url.as_str(), t.tls, t.root_cert), ("postgres://a:b@db/s", Tls::Prefer, None), "défaut de libpq");
        let t = split_tls("postgres://a:b@db/s?sslmode=disable").unwrap();
        assert_eq!((t.url.as_str(), t.tls), ("postgres://a:b@db/s", Tls::Disable));
        let t = split_tls("postgres://a:b@db/s?application_name=x&sslmode=verify-full&sslrootcert=%2Fetc%2Fca.pem")
            .unwrap();
        assert_eq!(t.url, "postgres://a:b@db/s?application_name=x");
        assert_eq!(t.tls, Tls::VerifyFull);
        assert_eq!(t.root_cert.as_deref(), Some(Path::new("/etc/ca.pem")));
        let t = split_tls("host=db user=a sslmode=require  password='mot de passe'").unwrap();
        assert_eq!((t.url.as_str(), t.tls), ("host=db user=a password='mot de passe'", Tls::Require));
        assert!(split_tls("postgres://db/s?sslmode=verify-ca").unwrap_err().contains("verify-full"));
        assert!(split_tls("postgres://db/s?sslmode=souvent").unwrap_err().contains("souvent"));
        assert!(split_tls("postgres://db/s?sslmode=verify-full&sslrootcert=system").unwrap_err().contains("system"));
    }

    #[test]
    fn verify_full_needs_an_authority() {
        let error = RustlsConnect::new(Tls::VerifyFull, None).err().unwrap();
        assert!(error.contains("SYNALYSE_DATABASE_CA_FILE"), "{error}");
        let missing = RustlsConnect::new(Tls::VerifyFull, Some(Path::new("/nulle-part/ca.pem"))).err().unwrap();
        assert!(missing.contains("/nulle-part/ca.pem"), "{missing}");
        assert!(RustlsConnect::new(Tls::Require, None).is_ok());
        // Le pool se construit sans se connecter : l'erreur de configuration vient tout de suite.
        assert!(connect("postgres://a@db/s?sslmode=verify-full", None, 1, "essai").is_err());
        assert!(connect("postgres://a@db/s?sslmode=require", None, 1, "essai").is_ok());
    }

    #[test]
    fn unix_sockets_go_without_tls() {
        let tls = |url: &str| {
            let target = split_tls(url).unwrap();
            effective_tls(target.tls, &target.url.parse().unwrap())
        };
        // Socket Unix : en clair quel que soit le mode, comme libpq.
        assert_eq!(tls("host=/run/postgresql user=a dbname=s"), Ok((Tls::Disable, None)));
        assert_eq!(tls("postgres://a@%2Frun%2Fpostgresql/s"), Ok((Tls::Disable, None)));
        let (mode, warning) = tls("host=/run/postgresql user=a dbname=s sslmode=require").unwrap();
        assert!(mode == Tls::Disable && warning.is_some_and(|w| w.contains("socket Unix")));
        // TCP : le mode demandé.
        assert_eq!(tls("host=db user=a dbname=s"), Ok((Tls::Prefer, None)));
        assert_eq!(tls("host=db,/run/postgresql user=a sslmode=require"), Ok((Tls::Require, None)));
        // hostaddr seul : aucun nom à présenter au serveur.
        assert_eq!(tls("hostaddr=192.0.2.4 user=a dbname=s"), Ok((Tls::Disable, None)));
        assert!(tls("hostaddr=192.0.2.4 user=a sslmode=require").unwrap_err().contains("host="));
        // Le connecteur accepte un nom vide : tokio-postgres le demande pour chaque hôte.
        let mut connector = RustlsConnect::new(Tls::Prefer, None).unwrap();
        let socket = MakeTlsConnect::<tokio::net::TcpStream>::make_tls_connect(&mut connector, "").unwrap();
        assert!(socket.name.is_none());
        assert!(MakeTlsConnect::<tokio::net::TcpStream>::make_tls_connect(&mut connector, "db.example").is_ok());
        assert!(connect("host=/run/postgresql user=a dbname=s sslmode=verify-full", None, 1, "essai").is_ok());
    }
}
