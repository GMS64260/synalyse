//! Synalyse — mesure d'audience et analyse produit auto-hébergées.

mod admission;
mod analysis;
mod api;
mod audit;
mod auth;
mod authz;
mod body;
mod config;
mod db;
mod error;
mod exempt;
mod geoip;
mod ids;
mod ingest;
mod insights;
mod jobs;
mod maint;
mod meta;
mod metrics;
mod recording;
mod referrer;
mod report;
mod request;
mod security_txt;
mod serve;
mod share;
mod status;
mod store;
mod ua;
mod web;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use deadpool_postgres::Pool;
use tracing_subscriber::fmt::writer::BoxMakeWriter;

use crate::config::Config;
use crate::error::AppError;

#[derive(Clone)]
pub struct AppState {
    pub pool: Pool,
    pub config: Arc<Config>,
    /// Files du rédacteur : direct, bornée en octets, et import.
    pub writer: ingest::writer::Queues,
    /// Tour des imports de l'API : un appel à la fois (palier S).
    pub imports: Arc<tokio::sync::Semaphore>,
    pub projects: Arc<ingest::ProjectCache>,
    pub salts: Arc<ingest::SaltStore>,
    pub usage: Arc<recording::Usage>,
    /// Dernier résultat de `/readyz`, calculé une fois à la fois.
    pub readiness: Arc<status::ReadyCache>,
    /// Places des analyses et réponses gardées.
    pub reports: Arc<report::Reports>,
    /// Base de localisation, s'il y en a une.
    pub geoip: Arc<geoip::Geoip>,
}

/// Connexions servies à la fois sur l'écoute interne de /metrics.
const METRICS_CONNECTIONS: usize = 16;

const USAGE: &str = "Usage :
  synalyse serve [--migrate]             démarre le serveur ; refuse si le schéma est en retard.
                                        --migrate applique d'abord les migrations légères
  synalyse migrate [--force]             applique les migrations (connexion propriétaire), crée les
                                        partitions de la fenêtre (un échec n'est qu'un avertissement),
                                        puis s'arrête ; une migration lourde refuse de commencer tant
                                        qu'une autre connexion est ouverte sur la base, sauf avec --force
  synalyse migrate verify                vérifie une base (après une restauration notamment) : schéma à
                                        jour, sel du jour en table UNLOGGED, partitions du mois et des
                                        deux suivants, fichiers des enregistrements présents dans
                                        SYNALYSE_DATA_DIR, nombre de lignes
  synalyse migrate verify 9 [--drop]     compare les nouvelles tables aux anciennes (*_v1) après la migration 9 ;
                                        --drop supprime ensuite les anciennes tables si rien ne diffère
  synalyse jobs run [--now [<instant>]] [--allow-future] [--project <id>] [<tâche>…]
                                        lance les tâches de fond dues (toutes, ou celles nommées :
                                        partitions, salts_purge, retention, recordings_purge,
                                        people_purge, projects_purge, audit_purge) ; --now les lance même si
                                        elles ne sont pas dues, à l'heure donnée (RFC 3339) s'il y en a une. Un instant
                                        futur avance les suppressions : il demande --allow-future, ne
                                        vaut que pour partitions et retention, et --project pour
                                        retention ; partitions et audit_purge demandent la connexion
                                        propriétaire. Les tâches voient le même SYNALYSE_DATA_DIR que
                                        les serveurs
  synalyse healthcheck                   sonde de santé de l'image : demande /readyz au serveur de
                                        SYNALYSE_LISTEN sur la même machine ; sort en erreur sans 200
  synalyse status [--json]               état du service : serveurs, file d'écriture, pertes, refus,
                                        tâches de fond, partitions, sauvegarde, disque et alertes ;
                                        sort en erreur s'il y a une alerte de niveau erreur
  synalyse matomo import <projet>        importe un export Matomo NDJSON depuis l’entrée standard
  synalyse audience archive             archive les visites expirées et purge leurs détails
                                        (« jobs run --now retention »)
  synalyse admin create --email <e-mail> [--org <nom>] [--name <nom>] [--support]
                                        crée un compte propriétaire et son organisation ; avec
                                        --support, un compte du support, sans organisation ni droit
                                        propre. Le mot de passe vient de SYNALYSE_ADMIN_PASSWORD (ou
                                        SYNALYSE_ADMIN_PASSWORD_FILE) ou est généré
  synalyse admin support --email <e-mail> [--off]
                                        fait d'un compte existant un compte du support, ou le lui retire
  synalyse admin token --org <numéro> --name <nom> [--scope <portée>]
                                        crée un jeton d'API qui ouvre tous les projets de
                                        l'organisation, présents et à venir ; sa valeur est la seule
                                        chose écrite sur la sortie standard. Portée read par défaut
                                        (ou read_personal, ingest, erase, admin)
  synalyse geoip install                 installe la base de localisation lue sur l'entrée standard, au format
                                        MaxMind DB (.mmdb), compressée par gzip ou non : DB-IP Lite,
                                        GeoLite2… Elle remplace la précédente dans SYNALYSE_DATA_DIR, et
                                        les serveurs l'ouvrent en quelques secondes. Rien n'est téléchargé
  synalyse geoip status                  dit quelle base est installée, et de quand elle date
  synalyse geoip lookup <adresse IP>     montre le lieu qu'elle donne à une adresse
  synalyse geoip remove                  la retire ; les lieux des visites déjà reçues restent
  synalyse openapi                      écrit la description OpenAPI de l'API (docs/openapi.json)

Configuration (variables d'environnement) :
  SYNALYSE_DATABASE_URL     postgres://utilisateur:motdepasse@hote/base   (obligatoire)
                            rôle application : lecture et écriture des données, sans DDL.
                            sslmode=disable, prefer (par défaut), require ou verify-full ;
                            sslrootcert=<fichier> ou SYNALYSE_DATABASE_CA_FILE pour verify-full
  <VARIABLE>_FILE           pour toute variable secrète (adresses de la base, mot de passe
                            d'administration) : fichier dont le contenu en tient lieu
  SYNALYSE_DATABASE_OWNER_URL  connexion du propriétaire du schéma (migrations, partitions) ;
                            par défaut SYNALYSE_DATABASE_URL. Seuls « migrate », « jobs run
                            partitions » et un serveur de rôle worker s'en servent. Connexion
                            directe, ou pgBouncer en mode session : la tâche « partitions » tient
                            des verrous et des réglages de session
  SYNALYSE_ROLES            rôles de « serve », séparés par des virgules : web, ingest, query
                            (routes HTTP) et worker (tâches de fond, partitions) ; tous par défaut
  SYNALYSE_LISTEN           adresse d'écoute, 127.0.0.1:8292 par défaut
  SYNALYSE_MAX_CONNECTIONS  connexions HTTP servies à la fois sur cette écoute, 1 024 par défaut
                            (jusqu'à 96 Kio chacune : en-têtes et corps de l'API)
  SYNALYSE_METRICS_LISTEN   écoute interne de /metrics (Prometheus), /readyz et /healthz ; aucune
                            par défaut. À ne pas exposer publiquement
  SYNALYSE_LOG_FORMAT       text (par défaut) ou json : une ligne JSON par événement de journal
  SYNALYSE_BASE_URL         adresse publique du service
  SYNALYSE_TRUSTED_PROXIES  nombre de mandataires de confiance devant le service (0 par défaut)
  SYNALYSE_DATA_DIR         dossier des enregistrements de session et de la base de localisation,
                            ./data par défaut
  SYNALYSE_WORKER_THREADS   fils de travail, un par cœur par défaut
  SYNALYSE_BLOCKING_THREADS fils des opérations bloquantes (Argon2, gzip, fichiers), 16 par défaut
  SYNALYSE_DATABASE_POOL_SIZE  connexions partagées de « serve », 10 par défaut ; le rédacteur en
                            a 2 à lui, et un serveur de rôle worker 2 de plus (propriétaire)
  SYNALYSE_PASSWORD_CHECKS  vérifications de mot de passe à la fois (19 Mio chacune), 2 par défaut
  SYNALYSE_INGEST_BUDGET_BYTES, SYNALYSE_INGEST_QUEUE_BYTES  mémoire de la collecte : corps reçus
                            (24 Mio par défaut) et file d'écriture (16 Mio)
  SYNALYSE_SECURITY_CONTACT contacts de sécurité de l'exploitant, séparés par des virgules
                            (adresse électronique, mailto:, https: ou tel:) : sert
                            /.well-known/security.txt ; sans eux, cette adresse donne 404";

/// Journal du processus : texte lisible, ou une ligne JSON par événement
/// (`SYNALYSE_LOG_FORMAT=json`), avec l'identifiant de la requête en cours. Ni adresse IP de
/// visiteur ni donnée personnelle n'y entre (voir `request`). Celui du serveur va sur la sortie
/// standard ; celui d'une commande, sur la sortie d'erreur : ce qu'elle rend (un jeton, un état en
/// JSON) s'y lit seul.
fn init_logging(server: bool) -> Result<(), String> {
    let output = if server { BoxMakeWriter::new(std::io::stdout) } else { BoxMakeWriter::new(std::io::stderr) };
    let log = tracing_subscriber::fmt().with_target(false).with_writer(output);
    let format = std::env::var("SYNALYSE_LOG_FORMAT").unwrap_or_default();
    match format.as_str() {
        "" | "text" => log.init(),
        "json" => log.json().flatten_event(true).with_current_span(true).with_span_list(false).init(),
        other => return Err(format!("SYNALYSE_LOG_FORMAT invalide : {other} (text ou json)")),
    }
    Ok(())
}

/// Seuil fixe au-delà duquel glibc rend au système chaque gros bloc libéré (128 Kio, sa valeur de
/// départ). Sans lui, glibc relève son seuil après le premier gros bloc libéré, puis garde les
/// suivants dans ses arènes, une par fil : les 19 Mio d'une vérification de mot de passe (Argon2),
/// un corps d'import ou un lot restaient pris. Mesuré sur le serveur de dev : 110 Mo de mémoire
/// anonyme retenue après 52 connexions, 9 Mo avec ce seuil. `MALLOC_MMAP_THRESHOLD_`, s'il est
/// posé, garde la main.
fn fix_mmap_threshold() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if std::env::var_os("MALLOC_MMAP_THRESHOLD_").is_none() {
        // SAFETY: mallopt ne fait que régler l'allocateur de glibc, sans pointeur.
        unsafe {
            libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        }
    }
}

/// Runtime de tokio aux fils comptés (architecture § 2.2) : `SYNALYSE_WORKER_THREADS` fils de
/// travail (un par cœur par défaut, 2 au palier S) et au plus `SYNALYSE_BLOCKING_THREADS` fils pour
/// les opérations bloquantes (Argon2, gzip, fichiers des enregistrements ; 16 par défaut, 4 au
/// palier S). Chaque fil peut tenir sa propre arène de glibc : leur nombre pèse sur la mémoire.
fn runtime() -> Result<tokio::runtime::Runtime, String> {
    // La sonde de santé, lancée toutes les dix secondes, se contente d'un fil.
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("runtime : {e}"));
    }
    let cores = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
    let workers = config::count("SYNALYSE_WORKER_THREADS", cores, 1, 256)?;
    let blocking = config::count("SYNALYSE_BLOCKING_THREADS", 16, 1, 512)?;
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .max_blocking_threads(blocking)
        .enable_all()
        .build()
        .map_err(|e| format!("runtime : {e}"))
}

fn main() {
    fix_mmap_threshold();
    match runtime() {
        Ok(runtime) => runtime.block_on(run()),
        Err(message) => {
            eprintln!("synalyse : {message}");
            std::process::exit(2);
        }
    }
}

async fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if let Err(message) = init_logging(args.first() == Some(&"serve")) {
        eprintln!("synalyse : {message}");
        std::process::exit(2);
    }
    let result = match args.as_slice() {
        ["serve"] => serve(false).await,
        ["serve", "--migrate"] => serve(true).await,
        ["migrate"] => migrate_only(false).await,
        ["migrate", "--force"] => migrate_only(true).await,
        ["migrate", "verify", rest @ ..] if rest.len() <= 2 => {
            let drop = rest.contains(&"--drop");
            let version = rest.iter().find(|a| **a != "--drop").copied();
            if rest.len() == 2 && (!drop || version.is_none()) {
                eprintln!("{USAGE}");
                std::process::exit(2);
            }
            migrate_verify(version, drop).await
        }
        ["jobs", "run", rest @ ..] => match jobs_request(rest) {
            Some((request, allow_future)) => match check_future(&request, allow_future, chrono::Utc::now()) {
                Ok(()) => jobs_run(request).await,
                Err(message) => Err(message),
            },
            None => {
                eprintln!("{USAGE}");
                std::process::exit(2);
            }
        },
        ["matomo", "import", project] => matomo_import(project).await,
        ["audience", "archive"] => archive_audience().await,
        ["healthcheck"] => healthcheck().await,
        ["status"] => show_status(false).await,
        ["status", "--json"] => show_status(true).await,
        ["admin", "create", rest @ ..] => admin_create(rest).await,
        ["admin", "support", rest @ ..] => admin_support(rest).await,
        ["admin", "token", rest @ ..] => admin_token(rest).await,
        ["geoip", "install"] => geoip_install().await,
        ["geoip", "status"] => geoip_status(),
        ["geoip", "lookup", address] => geoip_lookup(address),
        ["geoip", "remove"] => geoip_remove(),
        ["openapi"] => {
            print!("{}", api::doc::pretty());
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(message) = result {
        eprintln!("synalyse : {message}");
        std::process::exit(1);
    }
}

/// Sonde de santé de l'image (`HEALTHCHECK` de Docker, qui n'a pas curl) : `GET /readyz` sur
/// l'écoute du serveur, une adresse non précisée (`0.0.0.0`) remplacée par la boucle locale.
async fn healthcheck() -> Result<(), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listen = std::env::var("SYNALYSE_LISTEN").unwrap_or_else(|_| config::DEFAULT_LISTEN.into());
    let mut address: std::net::SocketAddr =
        listen.parse().map_err(|_| format!("SYNALYSE_LISTEN invalide : {listen}"))?;
    if address.ip().is_unspecified() {
        let local: std::net::IpAddr =
            if address.is_ipv4() { std::net::Ipv4Addr::LOCALHOST.into() } else { std::net::Ipv6Addr::LOCALHOST.into() };
        address.set_ip(local);
    }
    let probe = async {
        let mut stream = tokio::net::TcpStream::connect(address).await?;
        stream.write_all(b"GET /readyz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").await?;
        let mut head = Vec::with_capacity(64);
        let mut buffer = [0u8; 64];
        while !head.contains(&b'\n') && head.len() < 256 {
            let read = stream.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            head.extend_from_slice(&buffer[..read]);
        }
        Ok::<_, std::io::Error>(head)
    };
    let head = tokio::time::timeout(Duration::from_secs(3), probe)
        .await
        .map_err(|_| format!("{address} : pas de réponse en 3 s"))?
        .map_err(|e| format!("{address} : {e}"))?;
    let status =
        String::from_utf8_lossy(head.split(|b| *b == b'\r' || *b == b'\n').next().unwrap_or_default()).into_owned();
    if status.starts_with("HTTP/1.1 200") { Ok(()) } else { Err(format!("{address}/readyz : {status}")) }
}

/// Pool du rôle application, après avoir vérifié que le schéma est à jour. Aucune commande
/// autre que `migrate` ne modifie le schéma.
async fn open(application: &str) -> Result<(Config, Pool), String> {
    let config = Config::from_env()?;
    let pool = app_pool(&config, 16, application)?;
    maint::check(&pool).await?;
    Ok((config, pool))
}

/// Pool du rôle application, sans vérifier le schéma.
fn app_pool(config: &Config, size: usize, application: &str) -> Result<Pool, String> {
    db::connect(&config.database_url, config.database_ca_file.as_deref(), size, application)
}

/// Pool de la connexion propriétaire : migrations, partitions, purge du journal d'audit.
fn owner_pool(config: &Config, application: &str) -> Result<Pool, String> {
    db::connect(&config.owner_database_url, config.database_ca_file.as_deref(), config::OWNER_CONNECTIONS, application)
}

/// Rôle de la connexion application, s'il diffère de celui du propriétaire. Quand l'adresse ne
/// nomme pas l'utilisateur (connexion locale par socket, par exemple), on le demande au serveur.
async fn app_role(config: &Config, owner: &Pool) -> Result<Option<String>, String> {
    if config.database_url == config.owner_database_url {
        return Ok(None);
    }
    if let (Some(app), Some(owner)) = (db::user_of(&config.database_url), db::user_of(&config.owner_database_url)) {
        return Ok((app != owner).then_some(app));
    }
    let current = |pool: Pool| async move {
        let client = pool.get().await.map_err(|e| format!("connexion à la base : {e}"))?;
        let row = client.query_one("SELECT current_user::text", &[]).await.map_err(|e| e.to_string())?;
        Ok::<String, String>(row.get(0))
    };
    let app = current(app_pool(config, 1, "synalyse migrate")?).await?;
    let owner = current(owner.clone()).await?;
    Ok((app != owner).then_some(app))
}

/// Applique les migrations, puis donne ses droits au rôle application s'il est distinct.
async fn apply_migrations(config: &Config, owner: &Pool, options: maint::Options) -> Result<Vec<i32>, String> {
    let applied = maint::migrate(owner, options).await.map_err(|e| format!("migrations : {e}"))?;
    if let Some(role) = app_role(config, owner).await? {
        maint::grant(owner, &role).await.map_err(|e| format!("droits du rôle « {role} » : {e}"))?;
    }
    Ok(applied)
}

async fn migrate_only(force: bool) -> Result<(), String> {
    let config = Config::from_env()?;
    let owner = owner_pool(&config, "synalyse migrate")?;
    let started = std::time::Instant::now();
    let applied = apply_migrations(&config, &owner, maint::Options { allow_heavy: true, force }).await?;
    if applied.is_empty() {
        println!("Schéma à jour.");
    } else {
        let list = applied.iter().map(i32::to_string).collect::<Vec<_>>().join(", ");
        println!("Migrations appliquées : {list} ({:.1} s)", started.elapsed().as_secs_f64());
    }
    // Partitions de la fenêtre dès la migration : le serveur qui démarre ensuite écrit sans attendre
    // le premier passage d'un serveur de rôle worker. Rien n'est retiré ici, et un verrou non
    // obtenu n'arrête pas un déploiement dont le schéma est à jour : le worker reprendra.
    let runner = jobs::Runner::new(owner.clone(), Some(owner), config.data_dir.clone(), "synalyse migrate");
    runner.ensure_rows().await.map_err(|e| format!("tâches de fond : {e}"))?;
    let request = jobs::Request { create_only: true, ..jobs::Request::forced(&[jobs::Task::Partitions]) };
    let report = runner.run(&request).await;
    for line in &report.lines {
        println!("{line}");
    }
    for error in &report.errors {
        eprintln!("avertissement — {error} (le serveur de rôle worker reprendra)");
    }
    Ok(())
}

async fn migrate_verify(version: Option<&str>, drop: bool) -> Result<(), String> {
    if let Some(version) = version.filter(|v| *v != "9") {
        return Err(format!("aucune vérification pour la migration {version} : seule la 9 en a une"));
    }
    let config = Config::from_env()?;
    let owner = owner_pool(&config, "synalyse migrate verify")?;
    let client = owner.get().await.map_err(|e| format!("connexion à la base : {e}"))?;
    // Sans version : la vérification générale (après une restauration notamment) ; la comparaison
    // de la migration 9 se demande à part (« verify 9 »).
    if version.is_none() {
        if drop {
            return Err(
                "--drop ne vaut qu'avec la comparaison de la migration 9 : « synalyse migrate verify 9 --drop »".into(),
            );
        }
        let report =
            maint::restore::check(&client, &config.data_dir, chrono::Utc::now()).await.map_err(|e| e.to_string())?;
        for line in &report.lines {
            println!("{line}");
        }
        for warning in &report.warnings {
            eprintln!("avertissement — {warning}");
        }
        if !report.errors.is_empty() {
            return Err(format!("vérification de la base : {}", report.errors.join(" ; ")));
        }
        if store::pg::verify::has_v1(&**client).await.map_err(|e| e.to_string())? {
            println!(
                "information — les anciennes tables de la migration 9 (*_v1) existent encore : « synalyse migrate \
                 verify 9 » les compare aux nouvelles, « --drop » les retire ensuite"
            );
        }
        println!("Base vérifiée.");
        return Ok(());
    }
    let applied = maint::applied(&**client).await.map_err(|e| e.to_string())?.unwrap_or_default();
    if !applied.contains(&(9, true)) {
        return Err("la migration 9 n'est pas terminée : lancez d'abord « synalyse migrate »".into());
    }
    if !store::pg::verify::has_v1(&**client).await.map_err(|e| e.to_string())? {
        return Err("les tables *_v1 n'existent plus : rien à comparer".into());
    }
    let report = store::pg::verify::report(&**client, 9).await.map_err(|e| e.to_string())?;
    for line in store::pg::verify::summarize(&report) {
        println!("{line}");
    }
    for (project, sessions) in store::pg::verify::shifted_days(&**client).await.map_err(|e| e.to_string())? {
        println!(
            "information — projet {project} : {sessions} visite(s) changent de jour local, le fuseau du projet \
             ayant changé depuis leur collecte (le jour se calcule désormais avec le fuseau courant)"
        );
    }
    let started = std::time::Instant::now();
    let differences = store::pg::verify::run(&**client).await.map_err(|e| e.to_string())?;
    for d in differences.iter().take(100) {
        let day = d.day.map(|day| format!(" — {day}")).unwrap_or_default();
        println!("écart [{}] projet {}{day} — {} : {} → {}", d.check, d.project_id, d.item, d.before, d.after);
    }
    if !differences.is_empty() {
        let refused = if drop { " ; les anciennes tables sont gardées" } else { "" };
        return Err(format!("vérification de la migration 9 : {} écart(s){refused}", differences.len()));
    }
    println!("Vérification de la migration 9 : aucun écart ({:.1} s).", started.elapsed().as_secs_f64());
    if drop {
        store::pg::verify::drop_v1(&**client).await.map_err(|e| format!("suppression des anciennes tables : {e}"))?;
        println!("Anciennes tables supprimées (events_v1, sessions_v1, visitors_v1, audience_archive_breakdowns_v1).");
    }
    Ok(())
}

async fn matomo_import(project: &str) -> Result<(), String> {
    let project = project.parse::<i64>().ok().filter(|id| *id > 0).ok_or("identifiant de projet invalide")?;
    let (_, pool) = open("synalyse matomo import").await?;
    ingest::matomo_import::run(&pool, project).await
}

async fn archive_audience() -> Result<(), String> {
    let (config, pool) = open("synalyse audience archive").await?;
    let runner = jobs::Runner::new(pool.clone(), None, config.data_dir.clone(), "synalyse audience archive");
    runner.ensure_rows().await.map_err(|e| e.to_string())?;
    let report = runner.run(&jobs::Request::forced(&[jobs::Task::Retention])).await;
    if !report.errors.is_empty() {
        return Err(report.errors.join(" ; "));
    }
    println!("Journées archivées : {}", report.archived_days);
    Ok(())
}

/// Arguments de `synalyse jobs run` : la demande et `--allow-future`, ou None s'ils sont invalides.
fn jobs_request(args: &[&str]) -> Option<(jobs::Request, bool)> {
    let mut request = jobs::Request::default();
    let mut allow_future = false;
    let mut rest = args.iter().peekable();
    while let Some(arg) = rest.next() {
        match *arg {
            "--now" => {
                request.force = true;
                if let Some(instant) = rest.peek().and_then(|a| chrono::DateTime::parse_from_rfc3339(a).ok()) {
                    request.now = Some(instant.with_timezone(&chrono::Utc));
                    rest.next();
                }
            }
            "--allow-future" => allow_future = true,
            "--project" => request.project = Some(rest.next()?.parse().ok().filter(|id: &i64| *id > 0)?),
            name => request.tasks.push(jobs::Task::parse(name)?),
        }
    }
    Some((request, allow_future))
}

/// Marge sur l'horloge : un instant injecté au-delà de `real` plus cette marge est futur.
const FUTURE_MARGIN_MINUTES: i64 = 5;

/// Un instant futur avance l'échéance des suppressions : sans garde, une faute de frappe sur
/// l'année archiverait et purgerait le détail de toute l'instance. Il faut `--allow-future`, et
/// seules `partitions` (qui ne retire jamais un mois que l'heure réelle garde) et `retention`
/// d'un seul projet l'acceptent.
fn check_future(
    request: &jobs::Request,
    allow_future: bool,
    real: chrono::DateTime<chrono::Utc>,
) -> Result<(), String> {
    let Some(now) = request.now.filter(|now| *now > real + chrono::Duration::minutes(FUTURE_MARGIN_MINUTES)) else {
        return Ok(());
    };
    let instant = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    if !allow_future {
        return Err(format!(
            "--now {instant} est dans le futur : les tâches archiveraient et supprimeraient pour de bon des \
             données encore conservées. Pour un essai, ajoutez --allow-future"
        ));
    }
    let selected = request.selected();
    if let Some(task) = selected.iter().find(|t| !matches!(t, jobs::Task::Partitions | jobs::Task::Retention)) {
        return Err(format!(
            "--now {instant} est dans le futur : refusé pour {}, qui effacerait des données encore conservées ; \
             nommez les tâches voulues (partitions, retention)",
            task.name()
        ));
    }
    if selected.contains(&jobs::Task::Retention) && request.project.is_none() {
        return Err(format!("--now {instant} est dans le futur : retention demande alors --project <id>"));
    }
    Ok(())
}

async fn jobs_run(request: jobs::Request) -> Result<(), String> {
    let (config, pool) = open("synalyse jobs run").await?;
    let mut problems = Vec::new();
    // Connexion propriétaire pour les tâches qui en ont besoin : partitions (droits du
    // propriétaire des tables, dont celui d'en créer) et audit_purge (le rôle application ne peut
    // rien effacer du journal ; la purge n'a besoin que des droits du propriétaire sur audit_log).
    let owned: Vec<jobs::Task> = request.selected().into_iter().filter(|t| t.needs_owner()).collect();
    let mut skipped: Vec<jobs::Task> = Vec::new();
    let owner = if owned.is_empty() {
        None
    } else {
        let owner = owner_pool(&config, "synalyse jobs run")?;
        if owned.contains(&jobs::Task::Partitions)
            && let Err(message) = maint::check_owner(&owner).await
        {
            problems.push(format!("partitions écartée : {message}"));
            skipped.push(jobs::Task::Partitions);
        }
        Some(owner)
    };
    let runner = jobs::Runner::new(pool, owner, config.data_dir.clone(), "synalyse jobs run");
    runner.ensure_rows().await.map_err(|e| e.to_string())?;
    let report = if skipped.is_empty() {
        runner.run(&request).await
    } else {
        // Une tâche écartée n'empêche pas les autres, chacune nommée dans les erreurs.
        let tasks: Vec<jobs::Task> = request.selected().into_iter().filter(|t| !skipped.contains(t)).collect();
        if tasks.is_empty() { jobs::Report::default() } else { runner.run(&jobs::Request { tasks, ..request }).await }
    };
    for line in report.lines.iter().chain(&report.notes) {
        println!("{line}");
    }
    problems.extend(report.errors);
    for problem in &problems {
        eprintln!("erreur — {problem}");
    }
    if problems.is_empty() { Ok(()) } else { Err(format!("{} erreur(s)", problems.len())) }
}

fn option<'a>(args: &[&'a str], name: &str) -> Option<&'a str> {
    args.windows(2).find(|pair| pair[0] == name).map(|pair| pair[1])
}

async fn admin_create(args: &[&str]) -> Result<(), String> {
    let email = option(args, "--email").ok_or("--email est obligatoire")?.trim().to_lowercase();
    if !email.contains('@') {
        return Err("adresse e-mail invalide".into());
    }
    let support = args.contains(&"--support");
    if support && option(args, "--org").is_some() {
        return Err("un compte du support n'a pas d'organisation : --org et --support s'excluent".into());
    }
    let org = option(args, "--org").unwrap_or("Mon organisation").to_string();
    let name = option(args, "--name").unwrap_or("").to_string();
    let (password, generated) = match config::secret("SYNALYSE_ADMIN_PASSWORD")? {
        Some(p) if p.chars().count() >= 12 => (p, false),
        Some(_) => return Err("SYNALYSE_ADMIN_PASSWORD doit compter au moins 12 caractères".into()),
        None => (ids::hex(&ids::random_bytes::<12>()), true),
    };
    let (_, pool) = open("synalyse admin create").await?;
    let hash = ids::hash_password(&password);
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    let exists = tx
        .query_opt("SELECT 1 FROM users WHERE lower(email) = $1", &[&email])
        .await
        .map_err(|e| e.to_string())?
        .is_some();
    if exists {
        return Err(format!("un compte existe déjà pour {email}"));
    }
    let user_id: i64 = tx
        .query_one(
            "INSERT INTO users (email, name, password_hash, support_staff) VALUES ($1, $2, $3, $4) RETURNING id",
            &[&email, &name, &hash, &support],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    let org_id: Option<i64> = if support {
        None
    } else {
        let org_id: i64 = tx
            .query_one("INSERT INTO organizations (name) VALUES ($1) RETURNING id", &[&org])
            .await
            .map_err(|e| e.to_string())?
            .get(0);
        tx.execute("INSERT INTO memberships (org_id, user_id, role) VALUES ($1, $2, 'owner')", &[&org_id, &user_id])
            .await
            .map_err(|e| e.to_string())?;
        Some(org_id)
    };
    let entry = audit::Entry::system("commande synalyse admin create", "account.create")
        .org(org_id)
        .target("user", user_id)
        .after(serde_json::json!({ "support_staff": support, "role": if support { None } else { Some("owner") } }));
    audit::record(&*tx, entry).await.map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    match org_id {
        Some(org_id) => println!("Compte créé : {email} (organisation n° {org_id}, « {org} »)"),
        None => {
            println!("Compte du support créé : {email} (aucune organisation ; un administrateur lui ouvre l'accès)")
        }
    }
    if generated {
        println!("Mot de passe généré, affiché cette seule fois : {password}");
    }
    Ok(())
}

/// `synalyse admin support --email <e-mail> [--off]` : donne ou retire le statut de compte du support.
async fn admin_support(args: &[&str]) -> Result<(), String> {
    let email = option(args, "--email").ok_or("--email est obligatoire")?.trim().to_lowercase();
    let on = !args.contains(&"--off");
    let (_, pool) = open("synalyse admin support").await?;
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    let user: i64 = tx
        .query_opt("UPDATE users SET support_staff = $2 WHERE lower(email) = $1 RETURNING id", &[&email, &on])
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("aucun compte pour {email}"))?
        .get(0);
    let entry = audit::Entry::system("commande synalyse admin support", "account.support")
        .target("user", user)
        .after(serde_json::json!({ "support_staff": on }));
    audit::record(&*tx, entry).await.map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    if on {
        println!("{email} est un compte du support : il ne voit une organisation que si elle lui ouvre l'accès.");
    } else {
        println!("{email} n'est plus un compte du support.");
    }
    Ok(())
}

/// `synalyse admin token --org <numéro> --name <nom> [--scope <portée>]` : jeton d'organisation, pour
/// un outil installé à côté de Synalyse. Sa valeur seule va sur la sortie standard, à diriger vers le
/// fichier de secret de l'outil ; le reste va sur la sortie d'erreur.
async fn admin_token(args: &[&str]) -> Result<(), String> {
    let org: i64 = option(args, "--org")
        .ok_or("--org est obligatoire : numéro de l'organisation")?
        .parse()
        .map_err(|_| "--org attend le numéro de l'organisation")?;
    let name = option(args, "--name").ok_or("--name est obligatoire")?;
    let scope = option(args, "--scope").unwrap_or("read");
    let body = api::NewToken::new(name, scope);
    let (_, pool) = open("synalyse admin token").await?;
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    let label: String = tx
        .query_opt("SELECT name FROM organizations WHERE id = $1", &[&org])
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("aucune organisation n° {org}"))?
        .get(0);
    let entry = audit::Entry::system("commande synalyse admin token", "token.create").org(Some(org));
    let created = api::add_token(&*tx, entry, None, auth::Target::Org(org), body).await.map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    eprintln!("Jeton n° {} créé pour l'organisation n° {org}, « {label} » (portée {scope}).", created["id"]);
    println!("{}", created["token"].as_str().ok_or("jeton sans valeur")?);
    Ok(())
}

/// `synalyse geoip install` : lit la base sur l'entrée standard.
async fn geoip_install() -> Result<(), String> {
    let dir = config::data_dir();
    let source = tokio::task::spawn_blocking(move || geoip::install(&dir, std::io::stdin().lock()))
        .await
        .map_err(|e| e.to_string())??;
    println!("Base installée dans {} : {}", config::data_dir().display(), geoip::describe(&source));
    Ok(())
}

fn geoip_status() -> Result<(), String> {
    match geoip::Geoip::read(&config::data_dir())?.and_then(|geoip| geoip.source()) {
        Some(source) => println!("{}", geoip::describe(&source)),
        None => println!("Aucune base de localisation : les visites n'ont ni pays, ni région, ni ville."),
    }
    Ok(())
}

fn geoip_lookup(address: &str) -> Result<(), String> {
    let ip: std::net::IpAddr = address.parse().map_err(|_| format!("adresse IP invalide : {address}"))?;
    let geoip = geoip::Geoip::read(&config::data_dir())?
        .ok_or("aucune base de localisation : installez-en une par « synalyse geoip install »")?;
    match geoip.place(ip) {
        Some(place) => {
            let named = |label: &str, name: Option<String>| name.map(|name| format!("{label} : {name}"));
            let lines = [named("Pays", Some(place.country)), named("Région", place.region), named("Ville", place.city)];
            println!("{}", lines.into_iter().flatten().collect::<Vec<_>>().join("\n"));
        }
        None => println!("Lieu inconnu."),
    }
    Ok(())
}

fn geoip_remove() -> Result<(), String> {
    let removed = geoip::remove(&config::data_dir())?;
    println!("{}", if removed { "Base de localisation retirée." } else { "Aucune base de localisation." });
    Ok(())
}

/// `synalyse status [--json]` : lit l'état sans exiger un schéma à jour (il le signale).
async fn show_status(json: bool) -> Result<(), String> {
    let config = Config::from_env()?;
    let pool = app_pool(&config, 2, "synalyse status")?;
    let snapshot = status::collect(&pool, &config.data_dir, status::View::Instance).await;
    if json {
        println!("{}", serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?);
    } else {
        print!("{}", status::render_text(&snapshot));
    }
    let errors = snapshot.alerts.iter().filter(|a| a.level == "error").count();
    if errors > 0 { Err(format!("{errors} alerte(s) de niveau erreur")) } else { Ok(()) }
}

async fn health(State(state): State<AppState>) -> Result<&'static str, AppError> {
    state.pool.get().await?.query_one("SELECT 1", &[]).await?;
    Ok("ok")
}

fn script(body: String) -> Response {
    let mut response = body.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/javascript; charset=utf-8"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=3600"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    headers.insert("cross-origin-resource-policy", HeaderValue::from_static("cross-origin"));
    response
}

/// Un script du dépôt tel qu'il part chez les visiteurs : sans ses lignes de commentaire ni ses retraits. Les fins de
/// ligne restent, et aucun de ces scripts ne contient de texte sur plusieurs lignes : il fait la même chose.
fn light(source: &str) -> String {
    let lines: Vec<&str> =
        source.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("//")).collect();
    lines.join("\n")
}

async fn tracker() -> Response {
    script(light(include_str!("../tracker/c.js")))
}

/// Case par laquelle un visiteur refuse la mesure, à poser dans une politique de confidentialité.
async fn refusal() -> Response {
    let mut response = script(light(include_str!("../tracker/refus.js")));
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

/// Enregistreur de session : `rrweb` (MIT) suivi du code de Synalyse qui le pilote.
/// Chargé par le traceur seulement quand le projet enregistre et que le visiteur y a consenti.
async fn recorder() -> Response {
    script(format!(
        // rrweb est enfermé dans une fonction où `define`, `module` et `exports` n'existent pas : sur un
        // site qui utilise un chargeur AMD, il s'installe quand même sous `window.rrwebRecord`.
        "/*! rrweb — licence MIT, https://github.com/rrweb-io/rrweb */\n(function(){{var define,module,exports;\n{}\n}}).call(window);\n{}",
        include_str!("../vendor/rrweb/record.min.js"),
        light(include_str!("../tracker/r.js"))
    ))
}

/// Adresse inconnue : 404. Sous `/api/` sans version (l'ancien préfixe), 410 et l'adresse
/// versionnée à employer : l'API n'est servie que sous `/api/v1`.
async fn not_found(uri: Uri) -> Response {
    match legacy_api(uri.path()) {
        Some(rest) => {
            let target = format!("{}{rest}", api::doc::PREFIX);
            let message = if target.len() <= 200 {
                format!(
                    "L'API sans version n'est plus servie : employez {target} (description : /api/v1/openapi.json)."
                )
            } else {
                "L'API sans version n'est plus servie : employez le préfixe /api/v1 (description : /api/v1/openapi.json)."
                    .to_string()
            };
            AppError::Gone(message).into_response()
        }
        None => (StatusCode::NOT_FOUND, AppError::NotFound).into_response(),
    }
}

/// Reste de l'adresse après `/api` si elle est de l'ancien préfixe sans version ; None pour une
/// autre adresse, ou pour `/api/v<n>/…` (une version inconnue, ou une route inconnue de la v1).
fn legacy_api(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/api")?;
    if !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    let first = rest.trim_start_matches('/').split('/').next().unwrap_or("");
    let versioned = first.len() > 1 && first.starts_with('v') && first[1..].bytes().all(|b| b.is_ascii_digit());
    (!versioned).then_some(rest)
}

fn app(state: AppState) -> Router {
    Router::new()
        .route("/", get(web::index))
        .route("/assets/{name}", get(web::asset))
        .route("/healthz", get(health))
        .route("/readyz", get(status::readyz))
        .route("/c.js", get(tracker))
        .route("/refus.js", get(refusal))
        .route("/matomo.js", get(ingest::matomo::tracker))
        .route("/.well-known/security.txt", get(security_txt::serve))
        .route("/r.js", get(recorder))
        .route("/r/config", get(recording::config).options(recording::preflight))
        .route("/player", get(web::player))
        .route("/partage/{token}", get(web::shared))
        // Envois publics : corps lus par `body::public`, bornés, dans le budget d'admission.
        .merge(
            Router::new()
                .route("/i", post(ingest::collect).options(ingest::preflight))
                .route(
                    "/matomo.php",
                    get(ingest::matomo::collect).post(ingest::matomo::collect).options(ingest::matomo::preflight),
                )
                .route("/index.php", get(ingest::matomo::opt_out).post(api::matomo::report))
                .layer(axum::middleware::from_fn(body::public)),
        )
        // Le corps de /r est lu par `recording::collect` lui-même, dans le budget d'admission.
        .route("/r", post(recording::collect).options(recording::preflight))
        .nest(api::doc::PREFIX, api::router())
        .fallback(not_found)
        // En dernier : la couche enveloppe toutes les routes, identifiant de requête et journal.
        .layer(axum::middleware::from_fn_with_state(state.clone(), request::layer))
        .with_state(state)
}

/// Routeur d'un processus de rôle worker seul : sondes de santé et de disponibilité.
fn probes(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(health))
        .route("/readyz", get(status::readyz))
        .fallback(not_found)
        .layer(axum::middleware::from_fn_with_state(state.clone(), request::layer))
        .with_state(state)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {} }
}

async fn serve(migrate: bool) -> Result<(), String> {
    let config = Config::from_env()?;
    let roles = config.roles;
    if migrate {
        let owner = owner_pool(&config, maint::SERVE_APPLICATION)?;
        apply_migrations(&config, &owner, maint::Options { allow_heavy: false, force: false }).await?;
    }
    tracing::info!(version = env!("CARGO_PKG_VERSION"), roles = %roles.names(), "démarrage du serveur");
    let pool = app_pool(&config, config.database_pool_size, maint::SERVE_APPLICATION)?;
    maint::check(&pool).await?;
    // Seul le rôle worker tient la connexion propriétaire : les tâches de fond, dont les partitions.
    let runner = if roles.worker {
        let owner = owner_pool(&config, maint::SERVE_APPLICATION)?;
        maint::check_owner(&owner).await?;
        let runner = jobs::Runner::new(pool.clone(), Some(owner), config.data_dir.clone(), maint::SERVE_APPLICATION);
        runner.ensure_rows().await.map_err(|e| format!("tâches de fond : {e}"))?;
        let report = runner.run(&jobs::Request::forced(&[jobs::Task::Partitions])).await;
        for line in &report.lines {
            tracing::info!("{line}");
        }
        for error in &report.errors {
            tracing::warn!("{error}");
        }
        Some(runner)
    } else {
        None
    };
    {
        let client = pool.get().await.map_err(|e| format!("connexion à la base : {e}"))?;
        if status::audit_writable(&**client).await.map_err(|e| format!("droits du journal d'audit : {e}"))? {
            tracing::warn!(
                "journal d'audit modifiable par le rôle du serveur (un seul rôle de base) : il n'est en ajout seul \
                 qu'avec un rôle application distinct du propriétaire (SYNALYSE_DATABASE_OWNER_URL)"
            );
        }
        let month = db::month_of(chrono::Utc::now().date_naive());
        let missing = store::pg::partitions::missing(&**client, &[month, db::next_month(month)])
            .await
            .map_err(|e| format!("partitions : {e}"))?;
        if !missing.is_empty() {
            tracing::warn!(
                mois = ?missing,
                "partitions absentes : les événements de ces mois seront écartés tant qu'un serveur de rôle worker \
                 (ou « synalyse jobs run partitions ») ne les a pas créées"
            );
        }
    }
    admission::configure(config.ingest_budget_bytes, config.ingest_queue_bytes);
    let writer_pool = app_pool(&config, config::WRITER_CONNECTIONS, maint::SERVE_APPLICATION)?;
    let (writer, writer_task) = ingest::writer::start(writer_pool.clone());
    let listen = config.listen;
    let metrics_listen = config.metrics_listen;
    if let Some(runner) = runner {
        tokio::spawn(jobs::run_periodically(runner));
    }
    let reports = report::Reports::new(config.database_pool_size);
    let geoip = Arc::new(geoip::Geoip::open(&config.data_dir));
    let state = AppState {
        pool,
        config: Arc::new(config),
        writer,
        imports: Arc::new(tokio::sync::Semaphore::new(1)),
        projects: Arc::default(),
        salts: Arc::default(),
        usage: Arc::default(),
        readiness: Arc::default(),
        reports: Arc::new(reports),
        geoip,
    };
    // Les écoutes d'abord : un serveur qui ne peut pas écouter s'arrête sans laisser de battement.
    let listener = tokio::net::TcpListener::bind(listen).await.map_err(|e| format!("écoute sur {listen} : {e}"))?;
    let metrics_listener = match metrics_listen {
        Some(address) => {
            Some(tokio::net::TcpListener::bind(address).await.map_err(|e| format!("écoute sur {address} : {e}"))?)
        }
        None => None,
    };
    // Écoute interne de /metrics, à part de l'écoute publique. Son routeur tient l'état, donc la
    // file d'écriture : il est attendu à l'arrêt avant le rédacteur.
    let metrics_task = metrics_listener.map(|metrics_listener| {
        let router = metrics::router(state.clone());
        tracing::info!(listen = ?metrics_listen, "métriques sur /metrics");
        // Mêmes bornes que l'écoute publique (délai des en-têtes, tampon, réponses non lues),
        // avec peu de connexions : un collecteur, une sonde.
        tokio::spawn(serve::serve(metrics_listener, router, METRICS_CONNECTIONS, shutdown_signal()))
    });
    // Battement du serveur et surveillance des alertes, arrêtés par `stop`. Ni l'un ni l'autre ne
    // tient la file d'écriture : à l'arrêt, le canal se ferme avec le routeur.
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let instance = jobs::instance_name(maint::SERVE_APPLICATION);
    let beat = status::Beat {
        pool: state.pool.clone(),
        name: instance.clone(),
        prefix: jobs::instance_prefix(maint::SERVE_APPLICATION),
        roles: roles.names(),
        data_dir: state.config.data_dir.clone(),
        idle: vec![state.pool.clone(), writer_pool],
        salts: state.salts.clone(),
        geoip: state.geoip.clone(),
    };
    let heartbeat = tokio::spawn(status::heartbeat(beat, stopped.clone()));
    tokio::spawn(state.geoip.clone().watch(stopped.clone()));
    tokio::spawn(status::watch(state.pool.clone(), state.config.data_dir.clone(), stopped));
    let heartbeat_pool = state.pool.clone();
    let max_connections = state.config.max_connections;
    // Un processus de rôle worker seul ne répond qu'aux sondes.
    let router = if roles.http() { app(state) } else { probes(state) };
    tracing::info!(%listen, ?roles, "synalyse écoute");
    serve::serve(listener, router, max_connections, shutdown_signal()).await;
    // Le battement envoie ses derniers compteurs et s'arrête ; sa ligne disparaît ensuite, sans
    // qu'un battement en vol la recrée : la page « État » ne montre plus ce serveur.
    let _ = stop.send(true);
    if tokio::time::timeout(Duration::from_secs(5), heartbeat).await.is_err() {
        tracing::warn!("battement non arrêté en 5 s");
    }
    status::forget(&heartbeat_pool, &instance).await;
    if let Some(task) = metrics_task
        && tokio::time::timeout(Duration::from_secs(5), task).await.is_err()
    {
        tracing::warn!("écoute des métriques non arrêtée en 5 s");
    }
    // Les routeurs sont détruits : le canal se ferme et le rédacteur écrit ce qui reste. Base arrêtée,
    // il l'attendrait sans fin.
    if tokio::time::timeout(Duration::from_secs(10), writer_task).await.is_err() {
        tracing::error!(
            octets = admission::queue().used(),
            "arrêt avant la fin de l'écriture : les événements encore en file sont perdus"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'ancien préfixe `/api/` sans version donne 410 et l'adresse versionnée ; une version
    /// inconnue, ou une route inconnue de la v1, reste un 404.
    #[tokio::test]
    async fn the_unversioned_api_is_gone() {
        assert_eq!(legacy_api("/api/me"), Some("/me"));
        assert_eq!(legacy_api("/api"), Some(""));
        assert_eq!(legacy_api("/api/"), Some("/"));
        assert_eq!(legacy_api("/api/projects/3/stats/summary"), Some("/projects/3/stats/summary"));
        assert_eq!(legacy_api("/api/version"), Some("/version"), "« version » n'est pas une version");
        for other in ["/api/v1/inconnue", "/api/v2/me", "/apis/me", "/", "/index.php", "/api/v1"] {
            assert_eq!(legacy_api(other), None, "{other}");
        }
        let response = not_found("/api/me?x=1".parse().unwrap()).await;
        assert_eq!(response.status(), StatusCode::GONE);
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["error"]["code"], "gone");
        assert!(value["error"]["message"].as_str().unwrap().contains("/api/v1/me"), "{value}");
        let response = not_found("/api/v1/inconnue".parse().unwrap()).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn a_future_instant_needs_an_explicit_and_narrow_request() {
        let real: chrono::DateTime<chrono::Utc> = "2026-12-05T10:00:00Z".parse().unwrap();
        let parse = |args: &[&str]| jobs_request(args).expect("arguments valides");
        let check = |args: &[&str]| {
            let (request, allow) = parse(args);
            check_future(&request, allow, real)
        };
        // Heure réelle, passé, ou à peine en avance : rien à garder.
        assert!(check(&["--now"]).is_ok());
        assert!(check(&["--now", "2001-01-02T02:00:01Z", "salts_purge"]).is_ok());
        assert!(check(&["--now", "2026-12-05T10:04:00Z"]).is_ok(), "marge de l'horloge");
        // Futur : refusé sans --allow-future, même pour une seule tâche.
        let refused = check(&["--now", "2027-01-01T00:00:00Z"]).unwrap_err();
        assert!(refused.contains("--allow-future"), "{refused}");
        assert!(check(&["--now", "2027-01-01T00:00:00Z", "--project", "3", "retention"]).is_err());
        // Avec --allow-future : jamais le sel ni les enregistrements, et retention d'un seul projet.
        assert!(check(&["--now", "2027-01-01T00:00:00Z", "--allow-future"]).unwrap_err().contains("salts_purge"));
        assert!(check(&["--now", "2027-01-01T00:00:00Z", "--allow-future", "recordings_purge"]).is_err());
        assert!(
            check(&["--now", "2027-01-01T00:00:00Z", "--allow-future", "retention"]).unwrap_err().contains("--project")
        );
        assert!(check(&["--now", "2027-01-01T00:00:00Z", "--allow-future", "--project", "3", "retention"]).is_ok());
        assert!(check(&["--now", "2027-01-01T00:00:00Z", "--allow-future", "partitions"]).is_ok());
        let purge = check(&["--now", "2027-01-01T00:00:00Z", "--allow-future", "audit_purge"]).unwrap_err();
        assert!(purge.contains("audit_purge"), "le journal d'audit ne se purge jamais en avance : {purge}");
    }
}
