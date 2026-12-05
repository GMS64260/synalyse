//! Synalyse — mesure d'audience et analyse produit auto-hébergées.

mod analysis;
mod api;
mod archive;
mod auth;
mod config;
mod db;
mod error;
mod ids;
mod ingest;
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
  synalyse migrate [--force]             applique les migrations (connexion propriétaire) puis s'arrête ;
                                        une migration lourde refuse de commencer tant qu'une autre
                                        connexion est ouverte sur la base, sauf avec --force
  synalyse migrate verify [9] [--drop]   compare les nouvelles tables aux anciennes (*_v1) après la migration 9 ;
                                        --drop supprime ensuite les anciennes tables si rien ne diffère
  synalyse matomo import <projet>        importe un export Matomo NDJSON depuis l’entrée standard
  synalyse audience archive             archive les visites expirées et purge leurs détails
  synalyse admin create --email <e-mail> [--org <nom>] [--name <nom>]
                                        crée un compte propriétaire et son organisation ;
                                        le mot de passe vient de SYNALYSE_ADMIN_PASSWORD ou est généré

Configuration (variables d'environnement) :
  SYNALYSE_DATABASE_URL     postgres://utilisateur:motdepasse@hote/base   (obligatoire)
                            rôle application : lecture et écriture des données, sans DDL
  SYNALYSE_DATABASE_OWNER_URL  connexion du propriétaire du schéma (migrations, partitions) ;
                            par défaut SYNALYSE_DATABASE_URL. Le serveur en a besoin aussi :
                            il crée les partitions mensuelles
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
    let (config, pool) = open("synalyse matomo import").await?;
    let owner = owner_pool(&config, "synalyse matomo import")?;
    maint::check_owner(&owner).await?;
    ingest::matomo_import::run(&pool, &owner, project).await
}

async fn archive_audience() -> Result<(), String> {
    let (_, pool) = open("synalyse audience archive").await?;
    let total = archive::run(&pool, chrono::Utc::now()).await.map_err(|error| error.to_string())?;
    println!("Journées archivées : {total}");
    Ok(())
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
    let owner = owner_pool(&config, maint::SERVE_APPLICATION)?;
    if migrate {
        apply_migrations(&config, &owner, maint::Options { allow_heavy: false, force: false }).await?;
    }
    let pool = db::connect(&config.database_url, 16, maint::SERVE_APPLICATION)?;
    maint::check(&pool).await?;
    // Le rédacteur crée les partitions du mois suivant (en attendant la tâche « partitions ») :
    // une connexion propriétaire absente ou sans droits se voit au démarrage, pas le 1er du mois.
    maint::check_owner(&owner).await?;
    {
        let mut client = owner.get().await.map_err(|e| format!("connexion propriétaire : {e}"))?;
        let month = db::month_of(chrono::Utc::now().date_naive());
        for month in [month, db::next_month(month)] {
            maint::ensure_partitions(&mut client, month).await.map_err(|e| format!("partitions : {e}"))?;
        }
    }
    let (writer, inbox) = mpsc::channel(20_000);
    let writer_task = tokio::spawn(ingest::writer::run(pool.clone(), owner, inbox));
    let listen = config.listen;
    tokio::spawn(recording::purge_loop(pool.clone(), config.data_dir.clone()));
    tokio::spawn(archive::run_periodically(pool.clone()));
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
    let listener = tokio::net::TcpListener::bind(listen).await.map_err(|e| format!("écoute sur {listen} : {e}"))?;
    tracing::info!(%listen, "synalyse écoute");
    axum::serve(listener, app(state).into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|e| e.to_string())?;
    // Le routeur est détruit : le canal se ferme et le rédacteur écrit ce qui reste.
    if tokio::time::timeout(Duration::from_secs(10), writer_task).await.is_err() {
        tracing::warn!("arrêt avant la fin de l'écriture des derniers événements");
    }
    Ok(())
}
