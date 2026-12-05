//! Synalyse — mesure d'audience et analyse produit auto-hébergées.

mod analysis;
mod api;
mod auth;
mod config;
mod db;
mod error;
mod ids;
mod ingest;
mod jobs;
mod maint;
mod meta;
mod recording;
mod referrer;
mod store;
mod ua;
mod web;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use deadpool_postgres::Pool;
use tokio::sync::mpsc;

use crate::config::Config;
use crate::error::AppError;

#[derive(Clone)]
pub struct AppState {
    pub pool: Pool,
    pub config: Arc<Config>,
    pub writer: mpsc::Sender<ingest::writer::Msg>,
    pub imports: Arc<tokio::sync::Semaphore>,
    pub projects: Arc<ingest::ProjectCache>,
    pub salts: Arc<ingest::SaltStore>,
    pub logins: Arc<auth::LoginLimiter>,
    pub usage: Arc<recording::Usage>,
}

const USAGE: &str = "Usage :
  synalyse serve [--migrate]             démarre le serveur ; refuse si le schéma est en retard.
                                        --migrate applique d'abord les migrations légères
  synalyse migrate [--force]             applique les migrations (connexion propriétaire), crée les
                                        partitions de la fenêtre (un échec n'est qu'un avertissement),
                                        puis s'arrête ; une migration lourde refuse de commencer tant
                                        qu'une autre connexion est ouverte sur la base, sauf avec --force
  synalyse migrate verify [9] [--drop]   compare les nouvelles tables aux anciennes (*_v1) après la migration 9 ;
                                        --drop supprime ensuite les anciennes tables si rien ne diffère
  synalyse jobs run [--now [<instant>]] [--allow-future] [--project <id>] [<tâche>…]
                                        lance les tâches de fond dues (toutes, ou celles nommées :
                                        partitions, salts_purge, retention, recordings_purge) ;
                                        --now les lance même si elles ne sont pas dues, à l'heure
                                        donnée (RFC 3339) s'il y en a une. Un instant futur avance les
                                        suppressions : il demande --allow-future, ne vaut que pour
                                        partitions et retention, et --project pour retention ;
                                        partitions demande la connexion propriétaire. Les tâches
                                        voient le même SYNALYSE_DATA_DIR que les serveurs
  synalyse matomo import <projet>        importe un export Matomo NDJSON depuis l’entrée standard
  synalyse audience archive             archive les visites expirées et purge leurs détails
                                        (« jobs run --now retention »)
  synalyse admin create --email <e-mail> [--org <nom>] [--name <nom>]
                                        crée un compte propriétaire et son organisation ;
                                        le mot de passe vient de SYNALYSE_ADMIN_PASSWORD ou est généré

Configuration (variables d'environnement) :
  SYNALYSE_DATABASE_URL     postgres://utilisateur:motdepasse@hote/base   (obligatoire)
                            rôle application : lecture et écriture des données, sans DDL
  SYNALYSE_DATABASE_OWNER_URL  connexion du propriétaire du schéma (migrations, partitions) ;
                            par défaut SYNALYSE_DATABASE_URL. Seuls « migrate », « jobs run
                            partitions » et un serveur de rôle worker s'en servent. Connexion
                            directe, ou pgBouncer en mode session : la tâche « partitions » tient
                            des verrous et des réglages de session
  SYNALYSE_ROLES            rôles de « serve », séparés par des virgules : web, ingest, query
                            (routes HTTP) et worker (tâches de fond, partitions) ; tous par défaut
  SYNALYSE_LISTEN           adresse d'écoute, 127.0.0.1:8292 par défaut
  SYNALYSE_BASE_URL         adresse publique du service
  SYNALYSE_TRUSTED_PROXIES  nombre de mandataires de confiance devant le service (0 par défaut)
  SYNALYSE_DATA_DIR         dossier des enregistrements de session, ./data par défaut";

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_target(false).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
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
        ["admin", "create", rest @ ..] => admin_create(rest).await,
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

/// Pool du rôle application, après avoir vérifié que le schéma est à jour. Aucune commande
/// autre que `migrate` ne modifie le schéma.
async fn open(application: &str) -> Result<(Config, Pool), String> {
    let config = Config::from_env()?;
    let pool = db::connect(&config.database_url, 16, application)?;
    maint::check(&pool).await?;
    Ok((config, pool))
}

/// Pool de la connexion propriétaire : migrations et partitions.
fn owner_pool(config: &Config, application: &str) -> Result<Pool, String> {
    db::connect(&config.owner_database_url, 2, application)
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
    let app = current(db::connect(&config.database_url, 1, "synalyse migrate")?).await?;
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
    if let Some(task) = selected.iter().find(|t| matches!(t, jobs::Task::SaltsPurge | jobs::Task::RecordingsPurge)) {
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
    let wants_partitions = request.tasks.is_empty() || request.tasks.contains(&jobs::Task::Partitions);
    let mut problems = Vec::new();
    let owner = if wants_partitions {
        let owner = owner_pool(&config, "synalyse jobs run")?;
        match maint::check_owner(&owner).await {
            Ok(()) => Some(owner),
            Err(message) => {
                problems.push(format!("partitions : {message}"));
                None
            }
        }
    } else {
        None
    };
    let runner = jobs::Runner::new(pool, owner, config.data_dir.clone(), "synalyse jobs run");
    runner.ensure_rows().await.map_err(|e| e.to_string())?;
    let report = if problems.is_empty() {
        runner.run(&request).await
    } else {
        // Sans connexion propriétaire, les autres tâches demandées tournent quand même.
        let tasks: Vec<jobs::Task> = request.selected().into_iter().filter(|t| *t != jobs::Task::Partitions).collect();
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
    let org = option(args, "--org").unwrap_or("Mon organisation").to_string();
    let name = option(args, "--name").unwrap_or("").to_string();
    let (password, generated) = match std::env::var("SYNALYSE_ADMIN_PASSWORD") {
        Ok(p) if p.chars().count() >= 12 => (p, false),
        Ok(_) => return Err("SYNALYSE_ADMIN_PASSWORD doit compter au moins 12 caractères".into()),
        Err(_) => (ids::hex(&ids::random_bytes::<12>()), true),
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
            "INSERT INTO users (email, name, password_hash) VALUES ($1, $2, $3) RETURNING id",
            &[&email, &name, &hash],
        )
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    let org_id: i64 = tx
        .query_one("INSERT INTO organizations (name) VALUES ($1) RETURNING id", &[&org])
        .await
        .map_err(|e| e.to_string())?
        .get(0);
    tx.execute("INSERT INTO memberships (org_id, user_id, role) VALUES ($1, $2, 'owner')", &[&org_id, &user_id])
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    println!("Compte créé : {email} (organisation n° {org_id}, « {org} »)");
    if generated {
        println!("Mot de passe généré, affiché cette seule fois : {password}");
    }
    Ok(())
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

async fn tracker() -> Response {
    script(include_str!("../tracker/c.js").to_string())
}

/// Enregistreur de session : `rrweb` (MIT) suivi du code de Synalyse qui le pilote.
/// Chargé par le traceur seulement quand le projet enregistre et que le visiteur y a consenti.
async fn recorder() -> Response {
    script(format!(
        // rrweb est enfermé dans une fonction où `define`, `module` et `exports` n'existent pas : sur un
        // site qui utilise un chargeur AMD, il s'installe quand même sous `window.rrwebRecord`.
        "/*! rrweb — licence MIT, https://github.com/rrweb-io/rrweb */\n(function(){{var define,module,exports;\n{}\n}}).call(window);\n{}",
        include_str!("../vendor/rrweb/record.min.js"),
        include_str!("../tracker/r.js")
    ))
}

async fn not_found() -> Response {
    (StatusCode::NOT_FOUND, AppError::NotFound).into_response()
}

fn app(state: AppState) -> Router {
    Router::new()
        .route("/", get(web::index))
        .route("/assets/{name}", get(web::asset))
        .route("/healthz", get(health))
        .route("/c.js", get(tracker))
        .route("/i", post(ingest::collect).options(ingest::preflight))
        .route("/matomo.js", get(ingest::matomo::tracker))
        .route(
            "/matomo.php",
            get(ingest::matomo::collect).post(ingest::matomo::collect).options(ingest::matomo::preflight),
        )
        .route("/index.php", get(ingest::matomo::opt_out).post(api::matomo::report))
        .nest("/api", api::router())
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(64 * 1024))
        // Après la limite générale : ces routes gardent la leur.
        .route("/r.js", get(recorder))
        .route("/r/config", get(recording::config).options(recording::preflight))
        .route(
            "/r",
            post(recording::collect)
                .options(recording::preflight)
                .layer(DefaultBodyLimit::max(recording::MAX_WIRE_BYTES)),
        )
        .route("/player", get(web::player))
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
    let pool = db::connect(&config.database_url, 16, maint::SERVE_APPLICATION)?;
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
    let (writer, inbox) = mpsc::channel(20_000);
    let writer_task = tokio::spawn(ingest::writer::run(pool.clone(), inbox));
    let listen = config.listen;
    if let Some(runner) = runner {
        tokio::spawn(jobs::run_periodically(runner));
    }
    let state = AppState {
        pool,
        config: Arc::new(config),
        writer,
        imports: Arc::new(tokio::sync::Semaphore::new(2)),
        projects: Arc::default(),
        salts: Arc::default(),
        logins: Arc::default(),
        usage: Arc::default(),
    };
    // Un processus de rôle worker seul ne répond qu'à la sonde de santé.
    let router = if roles.http() {
        app(state)
    } else {
        Router::new().route("/healthz", get(health)).fallback(not_found).with_state(state)
    };
    let listener = tokio::net::TcpListener::bind(listen).await.map_err(|e| format!("écoute sur {listen} : {e}"))?;
    tracing::info!(%listen, ?roles, "synalyse écoute");
    axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| e.to_string())?;
    // Le routeur est détruit : le canal se ferme et le rédacteur écrit ce qui reste.
    if tokio::time::timeout(Duration::from_secs(10), writer_task).await.is_err() {
        tracing::warn!("arrêt avant la fin de l'écriture des derniers événements");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
