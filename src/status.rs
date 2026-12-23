//! État du service (architecture § 8.1) : ce que montrent la page « État » de l'interface,
//! `synalyse status` et `/metrics`, lu au même endroit.
//!
//! - Serveurs : chaque processus `serve` écrit son battement toutes les 15 secondes dans
//!   `server_heartbeats` (rôles, version, file d'écriture, octets en vol, compteurs depuis son
//!   démarrage, place du disque de son dossier de données) et retire sa ligne à l'arrêt.
//! - Pertes et refus de l'ingestion : chaque battement ajoute ceux des 15 dernières secondes à
//!   `ingest_counters`, par heure ; ils survivent à l'arrêt d'un serveur. L'état montre ceux des
//!   sept derniers jours, et l'alerte tient tant qu'il y en a eu dans les 24 dernières heures.
//! - Tâches de fond : âge du dernier succès et de la dernière erreur de chacune ; pour
//!   `retention`, un résumé compté en base (projets, en retard, en erreur) et les seuls projets en
//!   retard ou en erreur, plafonnés.
//! - Partitions du mois courant et du suivant, dernière sauvegarde connue, place libre du dossier
//!   de données, taille de la base.
//! - Alertes : ce qui demande l'exploitant, avec un niveau (`error`, `warning`, `info`). Un
//!   serveur journalise chaque alerte qui apparaît ou disparaît.
//!
//! Vue d'une organisation (page « État ») : sur une instance qui porte d'autres organisations,
//! l'état est réduit à ce qui la concerne. Les serveurs sont numérotés, sans nom de machine ni
//! volume écrit ; les erreurs des autres tâches perdent leur texte ; la conservation ne compte
//! que ses projets ; ni chemin, ni taille de la base, ni refus. Une organisation seule sur son
//! instance la voit en entier. L'état complet reste à `synalyse status` et `/metrics`.
//!
//! La dernière sauvegarde est celle qu'écrit le script de sauvegarde dans
//! `$SYNALYSE_DATA_DIR/last-backup` : un instant RFC 3339 sur la première ligne, ou à défaut la
//! date de modification du fichier. Chaque serveur la lit dans son dossier et la donne dans son
//! battement ; l'état retient la plus récente.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDate, Utc};
use deadpool_postgres::Pool;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio_postgres::GenericClient;

use crate::error::AppError;
use crate::geoip::Geoip;
use crate::ingest::SaltStore;
use crate::{AppState, db, jobs, maint, metrics, store};

/// Intervalle des battements.
pub const HEARTBEAT: Duration = Duration::from_secs(15);
/// Un serveur sans battement depuis ce délai est tenu pour arrêté.
const STALE_SECONDS: i64 = 60;
/// Une ligne de tâche est en retard quand son passage attend depuis ce délai.
const OVERDUE_MINUTES: i64 = 15;
/// Conservation d'un projet sans succès depuis ce délai (ou, s'il n'en a jamais eu, créé depuis
/// ce délai) : en retard.
const RETENTION_LATE_HOURS: i32 = 48;
/// Sauvegarde plus ancienne : alerte.
const BACKUP_OLD_HOURS: i64 = 48;
/// Base de localisation plus ancienne : alerte. Les éditeurs en publient une chaque mois.
const GEOIP_OLD_DAYS: i64 = 120;
/// Projets en retard nommés par `synalyse status` ; les autres sont comptés.
const RETENTION_LISTED: usize = 20;
/// Projets en retard ou en erreur rendus par l'état (API, `--json`) ; les autres sont comptés.
const RETENTION_FLAGGED_MAX: i64 = 100;
/// Projets rendus quand la liste complète d'une organisation est demandée.
const RETENTION_ALL_MAX: i64 = 2000;
/// Garde des compteurs de l'ingestion.
const COUNTERS_KEEP_DAYS: i32 = 30;
/// Durée de vie du résultat de `/readyz`, et délai de son calcul.
const READY_CACHE: Duration = Duration::from_secs(2);
const READY_TIMEOUT: Duration = Duration::from_secs(5);
/// Fichier de la dernière sauvegarde, dans le dossier de données.
pub const BACKUP_STAMP: &str = "last-backup";

/// Qui regarde l'état.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// L'exploitant : `synalyse status`, `/metrics`, la surveillance des alertes.
    Instance,
    /// Une organisation, par l'API ; `all_projects` : la conservation de tous ses projets, pas
    /// seulement de ceux en retard ou en erreur.
    Organization { id: i64, all_projects: bool },
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Snapshot {
    pub at: DateTime<Utc>,
    pub version: &'static str,
    /// « instance » : l'état entier ; « organization » : la vue réduite d'une organisation sur
    /// une instance qui en porte d'autres.
    pub scope: &'static str,
    /// Base joignable.
    pub database: bool,
    /// Schéma en retard : le message de `maint::check`.
    pub schema: Option<String>,
    /// Le rôle des serveurs peut modifier ou effacer le journal d'audit (un seul rôle de base).
    pub audit_writable: bool,
    /// Taille de la base (vue de l'instance seulement).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database_size_bytes: Option<i64>,
    pub servers: Vec<Server>,
    pub ingest: IngestCounts,
    pub tasks: Vec<TaskState>,
    pub retention: Retention,
    pub partitions: Vec<Partition>,
    pub backup: Option<Backup>,
    /// Dossier de données du processus qui répond (vue de l'instance seulement) ; celui de
    /// chaque serveur est dans son battement.
    pub disk: Option<Disk>,
    pub alerts: Vec<Alert>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Server {
    pub name: String,
    pub roles: String,
    pub version: String,
    pub started_at: DateTime<Utc>,
    pub seen_at: DateTime<Utc>,
    pub age_seconds: i64,
    pub stale: bool,
    /// Compteurs du processus (`metrics::snapshot`), disque et sauvegarde de son dossier.
    pub stats: Value,
}

/// Pertes et refus de l'ingestion, gardés en base : tous les serveurs, arrêtés compris.
#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct IngestCounts {
    pub lost_24h: BTreeMap<String, i64>,
    pub lost_7d: BTreeMap<String, i64>,
    /// Refus (vue de l'instance seulement) : ils concernent surtout les sites des autres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rejected_7d: Option<BTreeMap<String, i64>>,
    /// Envois refusés faute de place dans les 24 dernières heures (vue de l'instance) : c.js et
    /// `/matomo.php` ne rejouent pas, leurs événements sont perdus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saturated_24h: Option<i64>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TaskState {
    pub task: String,
    /// Lignes de la tâche : une, ou une par projet pour `retention`.
    pub rows: i64,
    /// Dernier succès ; pour `retention`, le plus ancien des projets.
    pub last_ok: Option<DateTime<Utc>>,
    pub last_ok_age_seconds: Option<i64>,
    /// Dernière erreur en cours (la plus récente des lignes en erreur).
    pub last_error: Option<String>,
    /// Dernière erreur, en cours ou résolue depuis.
    pub last_error_at: Option<DateTime<Utc>>,
    pub last_error_age_seconds: Option<i64>,
    pub next_run: Option<DateTime<Utc>>,
    pub failing: i64,
    pub overdue: i64,
    /// Exécuteur qui tient le bail (`partitions`).
    pub holder: Option<String>,
}

/// Conservation par projet : comptée en base, les seuls projets à regarder rendus.
#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct Retention {
    pub projects: i64,
    /// Sans passage réussi depuis 48 heures (ou jamais, pour un projet créé depuis plus longtemps).
    pub late: i64,
    pub failing: i64,
    /// Sans ligne de tâche : le worker ne l'a pas encore créée (au plus cinq minutes).
    pub waiting: i64,
    /// En retard ou en erreur.
    pub flagged: i64,
    /// Projets en retard ou en erreur d'abord, plafonnés ; tous ceux de l'organisation sur demande.
    pub listed: Vec<ProjectRetention>,
    /// `listed` contient tous les projets.
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ProjectRetention {
    pub project_id: i64,
    pub name: String,
    pub last_ok: Option<DateTime<Utc>>,
    pub last_ok_age_seconds: Option<i64>,
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTime<Utc>>,
    pub last_error_age_seconds: Option<i64>,
    /// Absent tant que le worker n'a pas créé la ligne du projet.
    pub next_run: Option<DateTime<Utc>>,
    pub late: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Partition {
    pub month: NaiveDate,
    pub current: bool,
    pub present: bool,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Backup {
    pub at: DateTime<Utc>,
    pub age_seconds: i64,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Disk {
    pub path: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct Alert {
    pub level: &'static str,
    pub code: &'static str,
    pub message: String,
    /// Ce que vise l'alerte (serveur, tâche), stable d'une minute à l'autre : la surveillance ne
    /// la journalise pas de nouveau quand seul son message bouge (durée, compte).
    #[serde(skip)]
    pub subject: String,
}

fn alert(level: &'static str, code: &'static str, message: impl Into<String>) -> Alert {
    Alert { level, code, message: message.into(), subject: String::new() }
}

impl Alert {
    fn about(mut self, subject: &str) -> Self {
        self.subject = subject.to_string();
        self
    }

    fn same(&self, other: &Alert) -> bool {
        self.code == other.code && self.subject == other.subject
    }
}

fn age(now: DateTime<Utc>, at: Option<DateTime<Utc>>) -> Option<i64> {
    at.map(|at| (now - at).num_seconds().max(0))
}

/// État du service, vu par `view`. Une seule connexion, rendue à la fin.
pub async fn collect(pool: &Pool, data_dir: &Path, view: View) -> Snapshot {
    let now = Utc::now();
    let mut snapshot = Snapshot {
        at: now,
        version: env!("CARGO_PKG_VERSION"),
        scope: if view == View::Instance { "instance" } else { "organization" },
        database: false,
        schema: None,
        audit_writable: false,
        database_size_bytes: None,
        servers: Vec::new(),
        ingest: IngestCounts::default(),
        tasks: Vec::new(),
        retention: Retention::default(),
        partitions: Vec::new(),
        backup: backup(data_dir, now),
        disk: disk(data_dir),
        alerts: Vec::new(),
    };
    let mut problems = Vec::new();
    match pool.get().await {
        Err(error) => problems.push(alert("error", "database", format!("base injoignable : {error}"))),
        Ok(client) => match client.query_one("SELECT now()", &[]).await {
            Err(error) => problems.push(alert("error", "database", format!("base injoignable : {error}"))),
            Ok(row) => {
                snapshot.database = true;
                snapshot.at = row.get(0);
                // Une erreur de la base n'est pas un schéma en retard : elle va à l'alerte « database ».
                match maint::schema_problem(&**client).await {
                    Err(error) => problems.push(alert("error", "database", format!("lecture du schéma : {error}"))),
                    Ok(Some(message)) => snapshot.schema = Some(message),
                    Ok(None) => {
                        if let Err(error) = read(&**client, &mut snapshot, view).await {
                            problems.push(alert("error", "status", format!("lecture de l'état : {error}")));
                        }
                    }
                }
            }
        },
    }
    // La sauvegarde la plus récente que connaît un serveur vivant, ou ce processus.
    let reported = snapshot
        .servers
        .iter()
        .filter(|srv| !srv.stale)
        .filter_map(|srv| srv.stats.get("backup_at").and_then(Value::as_str))
        .filter_map(|at| at.parse::<DateTime<Utc>>().ok())
        .max();
    if let Some(at) = reported.filter(|at| snapshot.backup.as_ref().is_none_or(|b| b.at < *at)) {
        snapshot.backup = Some(Backup { at, age_seconds: (snapshot.at - at).num_seconds().max(0) });
    }
    if snapshot.scope == "organization" {
        reduce(&mut snapshot);
    }
    snapshot.alerts = alerts(&snapshot);
    snapshot.alerts.extend(problems);
    snapshot.alerts.sort_by_key(|a| match a.level {
        "error" => 0,
        "warning" => 1,
        _ => 2,
    });
    snapshot
}

/// Partie commune des lectures de la conservation : une ligne par projet, son retard calculé
/// en base. `$1` : l'organisation (ou toutes), `$2` : le délai en heures.
const RETENTION_ROWS: &str = "WITH r AS (
    SELECT p.id, p.name, j.last_ok, j.last_error, j.last_error_at, j.next_run, j.project_id IS NULL AS waiting,
           CASE WHEN j.last_ok IS NOT NULL THEN j.last_ok < now() - make_interval(hours => $2)
                ELSE COALESCE(j.created_at, p.created_at) < now() - make_interval(hours => $2) END AS late
      FROM projects p LEFT JOIN job_state j ON j.task = 'retention' AND j.project_id = p.id
     WHERE p.archived_at IS NULL AND ($1::bigint IS NULL OR p.org_id = $1))";

async fn read(client: &impl GenericClient, snapshot: &mut Snapshot, view: View) -> Result<(), AppError> {
    let now = snapshot.at;
    let (org, all_projects) = match view {
        View::Instance => (None, false),
        View::Organization { id, all_projects } => (Some(id), all_projects),
    };
    // Une organisation seule sur son instance en voit l'état entier.
    if let Some(org) = org {
        let others: bool =
            client.query_one("SELECT EXISTS (SELECT 1 FROM organizations WHERE id <> $1)", &[&org]).await?.get(0);
        snapshot.scope = if others { "organization" } else { "instance" };
    }
    let restricted = org.filter(|_| snapshot.scope == "organization");
    snapshot.audit_writable = audit_writable(client).await?;
    if snapshot.scope == "instance" {
        snapshot.database_size_bytes =
            Some(client.query_one("SELECT pg_database_size(current_database())", &[]).await?.get(0));
    }
    snapshot.servers = client
        .query("SELECT name, roles, version, started_at, seen_at, stats FROM server_heartbeats ORDER BY name", &[])
        .await?
        .iter()
        .map(|r| {
            let seen_at: DateTime<Utc> = r.get(4);
            let age_seconds = (now - seen_at).num_seconds().max(0);
            Server {
                name: r.get(0),
                roles: r.get(1),
                version: r.get(2),
                started_at: r.get(3),
                seen_at,
                age_seconds,
                stale: age_seconds > STALE_SECONDS,
                stats: r.get(5),
            }
        })
        .collect();
    let mut rejected = BTreeMap::new();
    for r in client
        .query(
            "SELECT kind, reason, COALESCE(sum(n) FILTER (WHERE hour >= now() - interval '24 hours'), 0)::bigint,
                    sum(n)::bigint
               FROM ingest_counters WHERE hour >= now() - interval '7 days' GROUP BY kind, reason",
            &[],
        )
        .await?
    {
        let (kind, reason): (&str, String) = (r.get(0), r.get(1));
        if kind == "lost" {
            snapshot.ingest.lost_24h.insert(reason.clone(), r.get(2));
            snapshot.ingest.lost_7d.insert(reason, r.get(3));
        } else {
            if reason == metrics::Rejection::Saturated.name() {
                snapshot.ingest.saturated_24h = Some(r.get(2));
            }
            rejected.insert(reason, r.get(3));
        }
    }
    snapshot.ingest.saturated_24h.get_or_insert(0);
    snapshot.ingest.rejected_7d = Some(rejected);
    // Vue réduite : la ligne de `retention` ne compte que les projets de l'organisation.
    let rows = client
        .query(
            &format!(
                "SELECT task, count(*), min(last_ok), max(last_error_at),
                        (array_agg(last_error ORDER BY last_error_at DESC NULLS LAST)
                           FILTER (WHERE last_error IS NOT NULL))[1],
                        count(*) FILTER (WHERE last_error IS NOT NULL),
                        count(*) FILTER (WHERE next_run < now() - interval '{OVERDUE_MINUTES} minutes'),
                        min(next_run), max(holder) FILTER (WHERE lease_until > now())
                   FROM job_state
                  WHERE $1::bigint IS NULL OR task <> 'retention'
                     OR project_id IN (SELECT id FROM projects WHERE org_id = $1)
                  GROUP BY task"
            ),
            &[&restricted],
        )
        .await?;
    snapshot.tasks = jobs::Task::ALL
        .iter()
        .map(|task| {
            let row = rows.iter().find(|r| r.get::<_, &str>(0) == task.name());
            let last_ok = row.and_then(|r| r.get(2));
            let last_error_at = row.and_then(|r| r.get(3));
            TaskState {
                task: task.name().to_string(),
                rows: row.map_or(0, |r| r.get(1)),
                last_ok,
                last_ok_age_seconds: age(now, last_ok),
                last_error: row.and_then(|r| r.get(4)),
                last_error_at,
                last_error_age_seconds: age(now, last_error_at),
                failing: row.map_or(0, |r| r.get(5)),
                overdue: row.map_or(0, |r| r.get(6)),
                next_run: row.and_then(|r| r.get(7)),
                holder: row.and_then(|r| r.get(8)),
            }
        })
        .collect();
    let counts = client
        .query_one(
            &format!(
                "{RETENTION_ROWS}
                 SELECT count(*), count(*) FILTER (WHERE late), count(*) FILTER (WHERE last_error IS NOT NULL),
                        count(*) FILTER (WHERE waiting), count(*) FILTER (WHERE late OR last_error IS NOT NULL)
                   FROM r"
            ),
            &[&org, &RETENTION_LATE_HOURS],
        )
        .await?;
    let limit = if all_projects { RETENTION_ALL_MAX } else { RETENTION_FLAGGED_MAX };
    let listed: Vec<ProjectRetention> = client
        .query(
            &format!(
                "{RETENTION_ROWS}
                 SELECT id, name, last_ok, last_error, last_error_at, next_run, late FROM r
                  WHERE $3 OR late OR last_error IS NOT NULL
                  ORDER BY (late OR last_error IS NOT NULL) DESC, name, id LIMIT $4"
            ),
            &[&org, &RETENTION_LATE_HOURS, &all_projects, &limit],
        )
        .await?
        .iter()
        .map(|r| {
            let (last_ok, last_error_at) = (r.get(2), r.get(4));
            ProjectRetention {
                project_id: r.get(0),
                name: r.get(1),
                last_ok,
                last_ok_age_seconds: age(now, last_ok),
                last_error: r.get(3),
                last_error_at,
                last_error_age_seconds: age(now, last_error_at),
                next_run: r.get(5),
                late: r.get(6),
            }
        })
        .collect();
    let projects: i64 = counts.get(0);
    snapshot.retention = Retention {
        projects,
        late: counts.get(1),
        failing: counts.get(2),
        waiting: counts.get(3),
        flagged: counts.get(4),
        complete: listed.len() as i64 == projects,
        listed,
    };
    let month = db::month_of(now.date_naive());
    let months = [month, db::next_month(month)];
    let missing = store::pg::partitions::missing(client, &months).await?;
    snapshot.partitions =
        months.iter().map(|m| Partition { month: *m, current: *m == month, present: !missing.contains(m) }).collect();
    Ok(())
}

/// Le rôle de la connexion peut modifier, effacer ou vider le journal d'audit : il en est le
/// propriétaire (un seul rôle de base), ou `synalyse migrate` ne lui a pas retiré ces droits.
pub async fn audit_writable(client: &impl GenericClient) -> Result<bool, AppError> {
    Ok(client
        .query_one(
            "SELECT has_table_privilege('audit_log', 'UPDATE') OR has_table_privilege('audit_log', 'DELETE')
                    OR has_table_privilege('audit_log', 'TRUNCATE')",
            &[],
        )
        .await?
        .get(0))
}

/// Compteurs d'un serveur montrés à une organisation : la file, le budget d'admission, les octets
/// en vol, les pertes, le disque, la sauvegarde et la base de localisation ; ni volume écrit ou importé, ni refus.
const SHARED_STATS: [&str; 9] = [
    "queue",
    "queue_capacity",
    "admitted",
    "admission_capacity",
    "bytes_in_flight",
    "lost",
    "disk",
    "backup_at",
    "geoip",
];

/// Vue d'une organisation sur une instance qui en porte d'autres : ce qui appartient aux autres
/// ou à l'exploitant est retiré.
fn reduce(s: &mut Snapshot) {
    for (index, srv) in s.servers.iter_mut().enumerate() {
        srv.name = format!("serveur {}", index + 1);
        if let Value::Object(stats) = &mut srv.stats {
            stats.retain(|key, _| SHARED_STATS.contains(&key.as_str()));
        }
    }
    for task in s.tasks.iter_mut() {
        if task.task != jobs::Task::Retention.name() && task.last_error.is_some() {
            task.last_error = Some("erreur de l'instance (détail : synalyse status, chez l'exploitant)".into());
        }
        task.holder = None;
    }
    s.ingest.rejected_7d = None;
    s.ingest.saturated_24h = None;
    s.database_size_bytes = None;
    s.disk = None;
}

/// Place libre d'un disque, en pour cent, si elle est sous le seuil d'alerte (10 %).
fn low_disk(total: u64, free: u64) -> Option<(&'static str, u64)> {
    let percent = free.saturating_mul(100) / total.max(1);
    (total > 0 && percent < 10).then_some((if percent < 5 { "error" } else { "warning" }, percent))
}

/// Alertes tirées d'un état : fonction pure, essayée seule.
pub fn alerts(s: &Snapshot) -> Vec<Alert> {
    let mut out = Vec::new();
    if !s.database {
        return out;
    }
    if let Some(message) = &s.schema {
        out.push(alert("error", "schema", message.clone()));
        return out;
    }
    let live: Vec<&Server> = s.servers.iter().filter(|srv| !srv.stale).collect();
    if live.is_empty() {
        out.push(alert("warning", "no_server", "aucun serveur Synalyse n'a donné signe de vie depuis une minute"));
    } else if !live.iter().any(|srv| srv.roles.split(',').any(|r| r == "worker")) {
        out.push(alert(
            "warning",
            "no_worker",
            "aucun serveur de rôle worker actif : partitions, conservation et purges ne tournent pas",
        ));
    }
    for srv in s.servers.iter().filter(|srv| srv.stale) {
        out.push(
            alert(
                "warning",
                "server_stale",
                format!(
                    "« {} » ne donne plus signe de vie depuis {} (arrêt brutal ?)",
                    srv.name,
                    duration(srv.age_seconds)
                ),
            )
            .about(&srv.name),
        );
    }
    for srv in &live {
        let number = |key: &str| srv.stats.get(key).and_then(Value::as_u64).unwrap_or(0);
        let (queue, capacity) = (number("queue"), number("queue_capacity"));
        if capacity > 0 && queue * 10 >= capacity * 8 {
            out.push(
                alert(
                    "warning",
                    "queue",
                    format!(
                        "file d'écriture de « {} » pleine à {} % ({} sur {})",
                        srv.name,
                        queue * 100 / capacity,
                        megabytes(queue),
                        megabytes(capacity)
                    ),
                )
                .about(&srv.name),
            );
        }
    }
    let lost: Vec<String> =
        s.ingest.lost_24h.iter().filter(|(_, n)| **n > 0).map(|(reason, n)| format!("{n} ({reason})")).collect();
    if !lost.is_empty() {
        out.push(alert(
            "warning",
            "losses",
            format!("événements perdus dans les dernières 24 heures : {}", lost.join(", ")),
        ));
    }
    if let Some(n) = s.ingest.saturated_24h.filter(|n| *n > 0) {
        out.push(alert(
            "warning",
            "saturated",
            format!(
                "{n} envoi(s) refusé(s) faute de place dans les dernières 24 heures (budget d'admission ou \
                 file pleins) : les traceurs ne rejouent pas, leurs événements sont perdus"
            ),
        ));
    }
    for task in &s.tasks {
        if task.failing > 0 {
            let what = if task.rows > 1 { format!(" ({} ligne(s))", task.failing) } else { String::new() };
            out.push(
                alert(
                    "error",
                    "task_failing",
                    format!("{}{what} en erreur : {}", task.task, task.last_error.as_deref().unwrap_or("?")),
                )
                // Une autre erreur de la même tâche se journalise de nouveau.
                .about(&format!("{}: {}", task.task, task.last_error.as_deref().unwrap_or(""))),
            );
        }
        if task.overdue > 0 {
            out.push(
                alert(
                    "warning",
                    "task_overdue",
                    format!("{} : {} ligne(s) en retard de plus de {OVERDUE_MINUTES} minutes", task.task, task.overdue),
                )
                .about(&task.task),
            );
        }
    }
    if s.retention.late > 0 {
        out.push(alert(
            "warning",
            "retention_late",
            format!(
                "conservation : {} projet(s) sans passage réussi depuis {RETENTION_LATE_HOURS} heures",
                s.retention.late
            ),
        ));
    }
    for p in s.partitions.iter().filter(|p| !p.present) {
        let month = p.month.format("%Y-%m");
        if p.current {
            out.push(alert(
                "error",
                "partition_current",
                format!("partition du mois courant ({month}) absente : les événements du mois sont perdus"),
            ));
        } else {
            out.push(alert("warning", "partition_next", format!("partition du mois suivant ({month}) absente")));
        }
    }
    if s.audit_writable {
        out.push(alert(
            "warning",
            "audit_writable",
            "journal d'audit modifiable par le rôle des serveurs (un seul rôle de base) : donnez-leur un rôle \
             application distinct du propriétaire (SYNALYSE_DATABASE_OWNER_URL) pour qu'il soit en ajout seul",
        ));
    }
    match &s.backup {
        None => out.push(alert(
            "info",
            "backup_unknown",
            format!("dernière sauvegarde inconnue ({BACKUP_STAMP} absent du dossier de données)"),
        )),
        Some(b) if b.age_seconds > BACKUP_OLD_HOURS * 3600 => {
            out.push(alert("warning", "backup_old", format!("dernière sauvegarde il y a {}", duration(b.age_seconds))))
        }
        Some(_) => {}
    }
    // Le disque de chaque serveur, d'après son battement ; à défaut, celui de ce processus.
    let mut reported = false;
    for srv in &live {
        let Some(d) = srv.stats.get("disk").filter(|d| !d.is_null()) else { continue };
        reported = true;
        let number = |key: &str| d.get(key).and_then(Value::as_u64).unwrap_or(0);
        if let Some((level, percent)) = low_disk(number("total_bytes"), number("free_bytes")) {
            out.push(
                alert(level, "disk", format!("dossier de données de « {} » : {percent} % de place libre", srv.name))
                    .about(&srv.name),
            );
        }
    }
    // Une base de localisation vieillit : les réseaux changent de main.
    for srv in &live {
        let Some((base, built)) = geoip(srv) else { continue };
        let days = (s.at - built).num_days();
        if days > GEOIP_OLD_DAYS {
            out.push(
                alert(
                    "warning",
                    "geoip_old",
                    format!("base de localisation « {base} » vieille de {days} jours : installez la suivante"),
                )
                .about(&srv.name),
            );
        }
    }
    if !reported
        && let Some(d) = &s.disk
        && let Some((level, percent)) = low_disk(d.total_bytes, d.free_bytes)
    {
        out.push(alert(level, "disk", format!("dossier de données : {percent} % de place libre ({})", d.path)));
    }
    out
}

/// Base de localisation d'un serveur, d'après son battement : son type et sa date.
fn geoip(srv: &Server) -> Option<(&str, DateTime<Utc>)> {
    let read = |key: &str| srv.stats.get("geoip")?.get(key)?.as_str();
    Some((read("base")?, read("built_at")?.parse().ok()?))
}

/// La base de localisation en une ligne ; serveur par serveur si ceux qui reçoivent des visites n'ont pas la même.
fn located(servers: &[Server]) -> String {
    let receives = |srv: &&Server| !srv.stale && srv.roles.split(',').any(|role| role.trim() == "ingest");
    let base = |srv: &Server| {
        geoip(srv).map_or("aucune base".into(), |(base, built)| format!("{base} du {}", built.format("%Y-%m-%d")))
    };
    let said: Vec<(&str, String)> = servers.iter().filter(receives).map(|srv| (srv.name.as_str(), base(srv))).collect();
    match said.split_first() {
        None => "aucun serveur ne reçoit de visites".into(),
        Some(((_, first), rest)) if rest.iter().all(|(_, one)| one == first) => first.clone(),
        Some(_) => said.iter().map(|(name, base)| format!("{name} : {base}")).collect::<Vec<_>>().join(" ; "),
    }
}

/// Durée lisible : « 42 s », « 12 min », « 3 h », « 2 j ».
pub fn duration(seconds: i64) -> String {
    match seconds {
        s if s < 120 => format!("{s} s"),
        s if s < 7200 => format!("{} min", s / 60),
        s if s < 172_800 => format!("{} h", s / 3600),
        s => format!("{} j", s / 86_400),
    }
}

/// Dernière sauvegarde connue : l'instant écrit dans `last-backup`, ou sa date de modification.
fn backup(data_dir: &Path, now: DateTime<Utc>) -> Option<Backup> {
    let path = data_dir.join(BACKUP_STAMP);
    let meta = std::fs::metadata(&path).ok()?;
    let written = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| t.lines().next().and_then(|l| DateTime::parse_from_rfc3339(l.trim()).ok()))
        .map(|d| d.with_timezone(&Utc));
    let at = written.or_else(|| meta.modified().ok().map(DateTime::<Utc>::from))?;
    Some(Backup { at, age_seconds: (now - at).num_seconds().max(0) })
}

/// Place du système de fichiers qui porte le dossier de données (ou son plus proche parent).
#[allow(clippy::unnecessary_cast, reason = "les types de statvfs varient d'une plateforme à l'autre")]
fn disk(data_dir: &Path) -> Option<Disk> {
    use std::os::unix::ffi::OsStrExt;
    let mut dir: PathBuf = data_dir.to_path_buf();
    while !dir.exists() {
        dir = match dir.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        };
    }
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY : `statvfs` lit un chemin terminé par un zéro et remplit la structure fournie ;
    // la structure est entièrement initialisée (à zéro) avant l'appel.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let block = stat.f_frsize as u64;
    Some(Disk {
        path: data_dir.display().to_string(),
        total_bytes: (stat.f_blocks as u64).saturating_mul(block),
        free_bytes: (stat.f_bavail as u64).saturating_mul(block),
    })
}

/// Disponibilité d'un serveur.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Readiness {
    /// Ce qui l'empêche de servir : base injoignable, schéma en retard, partition du mois courant
    /// absente (503).
    pub problems: Vec<String>,
    /// Ce qui demande l'exploitant sans empêcher de servir : partition du mois suivant absente.
    /// Tous les serveurs voient la même base : un 503 les retirerait tous à la fois, un mois avant
    /// la première perte.
    pub warnings: Vec<String>,
}

impl Readiness {
    fn problem(message: impl Into<String>) -> Self {
        Self { problems: vec![message.into()], warnings: Vec::new() }
    }

    pub fn ready(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Disponibilité lue en base, sur une seule connexion.
pub async fn readiness(pool: &Pool) -> Readiness {
    let client = match pool.get().await {
        Ok(client) => client,
        Err(error) => return Readiness::problem(format!("base injoignable : {error}")),
    };
    match maint::schema_problem(&**client).await {
        Err(error) => return Readiness::problem(format!("base : {error}")),
        Ok(Some(message)) => return Readiness::problem(message),
        Ok(None) => {}
    }
    let month = db::month_of(Utc::now().date_naive());
    let mut readiness = Readiness::default();
    match store::pg::partitions::missing(&**client, &[month, db::next_month(month)]).await {
        Ok(missing) => {
            for m in missing {
                let text = m.format("%Y-%m");
                if m == month {
                    readiness.problems.push(format!("partition du mois courant absente : {text}"));
                } else {
                    readiness.warnings.push(format!("partition du mois suivant absente : {text}"));
                }
            }
        }
        Err(error) => readiness.problems.push(format!("partitions : {error}")),
    }
    readiness
}

/// Dernière disponibilité calculée : une seule évaluation à la fois par processus, gardée deux
/// secondes. Sur l'écoute interne, une rafale de sondes attend le résultat en cours sans prendre
/// de connexion ; sur l'écoute publique, elle reçoit le dernier résultat sans attendre.
pub struct ReadyCache {
    /// Un seul calcul à la fois.
    computing: Mutex<()>,
    /// Dernier résultat et son instant.
    last: std::sync::Mutex<Option<(Instant, Readiness)>>,
}

impl ReadyCache {
    /// Dernier résultat ; seulement s'il a moins de `READY_CACHE` avec `fresh`.
    fn last(&self, fresh: bool) -> Option<Readiness> {
        let last = self.last.lock().expect("verrou de l'état de disponibilité");
        last.as_ref().filter(|(at, _)| !fresh || at.elapsed() < READY_CACHE).map(|(_, readiness)| readiness.clone())
    }

    async fn compute(&self, pool: &Pool) -> Readiness {
        let readiness = tokio::time::timeout(READY_TIMEOUT, readiness(pool))
            .await
            .unwrap_or_else(|_| Readiness::problem(format!("base : pas de réponse en {} s", READY_TIMEOUT.as_secs())));
        *self.last.lock().expect("verrou de l'état de disponibilité") = Some((Instant::now(), readiness.clone()));
        readiness
    }

    /// État récent, calculé au besoin ; les appels simultanés attendent le même calcul.
    pub async fn get(&self, pool: &Pool) -> Readiness {
        if let Some(readiness) = self.last(true) {
            return readiness;
        }
        let _turn = self.computing.lock().await;
        match self.last(true) {
            Some(readiness) => readiness,
            None => self.compute(pool).await,
        }
    }

    /// Pour l'écoute publique : pas d'attente derrière un calcul en cours. Pendant un calcul, le
    /// dernier résultat connu est rendu : un afflux de sondes ne fait ni file d'attente ni
    /// requêtes en base. Seules les sondes du démarrage, avant tout résultat, attendent le premier.
    pub async fn get_public(&self, pool: &Pool) -> Readiness {
        if let Some(readiness) = self.last(true) {
            return readiness;
        }
        match self.computing.try_lock() {
            Ok(_turn) => match self.last(true) {
                Some(readiness) => readiness,
                None => self.compute(pool).await,
            },
            // Rien encore de calculé (démarrage) : la sonde attend le premier résultat.
            Err(_) => match self.last(false) {
                Some(readiness) => readiness,
                None => self.get(pool).await,
            },
        }
    }
}

impl Default for ReadyCache {
    fn default() -> Self {
        Self { computing: Mutex::new(()), last: std::sync::Mutex::new(None) }
    }
}

fn ready_response(readiness: &Readiness, body: Value) -> Response {
    let status = if readiness.ready() { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE };
    (status, Json(body)).into_response()
}

/// `GET /readyz` de l'écoute publique : 200 ou 503, avec le seul `{"ready": …}`. Le détail ne
/// sort que sur l'écoute interne et dans `synalyse status`.
pub async fn readyz(State(state): State<AppState>) -> Response {
    let readiness = state.readiness.get_public(&state.pool).await;
    ready_response(&readiness, json!({ "ready": readiness.ready() }))
}

/// `GET /readyz` de l'écoute interne : avec les problèmes et les avertissements.
pub async fn readyz_detailed(State(state): State<AppState>) -> Response {
    let readiness = state.readiness.get(&state.pool).await;
    ready_response(
        &readiness,
        json!({ "ready": readiness.ready(), "problems": readiness.problems, "warnings": readiness.warnings }),
    )
}

/// Ce dont le battement d'un serveur a besoin.
pub struct Beat {
    pub pool: Pool,
    /// Nom du serveur (`jobs::instance_name`).
    pub name: String,
    /// Début du nom commun aux incarnations successives du même processus (`jobs::instance_prefix`).
    pub prefix: String,
    pub roles: String,
    pub data_dir: PathBuf,
    /// Pools dont les connexions inutilisées depuis `IDLE_CONNECTION` sont fermées.
    pub idle: Vec<Pool>,
    /// Sels des visiteurs : celui du lendemain est préparé ici, même sans visite le soir.
    pub salts: Arc<SaltStore>,
    pub geoip: Arc<Geoip>,
}

/// Une connexion inutilisée depuis ce délai est fermée : chaque processus de PostgreSQL garde
/// plusieurs Mo (caches du catalogue, mémoire des dernières requêtes) tant qu'elle reste ouverte.
const IDLE_CONNECTION: Duration = Duration::from_secs(300);

/// Pertes et refus à ajouter à `ingest_counters` : ce qui a été compté depuis le dernier envoi.
fn deltas(
    sent: &[(&'static str, &'static str, u64)],
    now: &[(&'static str, &'static str, u64)],
) -> Vec<(String, String, i64)> {
    now.iter()
        .filter_map(|(kind, reason, n)| {
            let before = sent.iter().find(|(k, r, _)| k == kind && r == reason).map_or(0, |(_, _, n)| *n);
            let delta = n.saturating_sub(before);
            (delta > 0).then(|| ((*kind).to_string(), (*reason).to_string(), i64::try_from(delta).unwrap_or(i64::MAX)))
        })
        .collect()
}

/// Battement du serveur, toutes les 15 secondes, jusqu'au signal d'arrêt ; à l'arrêt, un dernier
/// envoi des compteurs, sans battement (la ligne va être retirée). Au premier battement, les
/// lignes muettes d'une incarnation précédente du même processus (même pid, même machine :
/// conteneur redémarré) sont retirées ; une fois par heure, les lignes muettes depuis un jour et
/// les compteurs de plus de trente jours.
/// Rend au système les pages libres des tas de l'allocateur (glibc seulement).
fn release_free_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim ne prend ni ne rend aucun pointeur ; il parcourt les arènes sous leurs verrous.
    unsafe {
        libc::malloc_trim(0);
    }
}

pub async fn heartbeat(beat: Beat, mut stop: tokio::sync::watch::Receiver<bool>) {
    let started = Utc::now();
    let mut tick = tokio::time::interval(HEARTBEAT);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut beats: u64 = 0;
    // Les compteurs du processus partent de zéro : le premier envoi porte tout ce qu'il a compté.
    let mut sent = Vec::new();
    loop {
        let stopping = tokio::select! {
            _ = tick.tick() => false,
            _ = stop.changed() => true,
        };
        // Toutes les minutes, la place libre au milieu des tas de glibc retourne au système (un
        // gros import laisse sinon des dizaines de Mo de petits blocs libérés mais retenus), et
        // les connexions restées inutilisées depuis cinq minutes sont fermées.
        if beats.is_multiple_of(4) {
            release_free_memory();
            for pool in &beat.idle {
                pool.retain(|_, metrics| metrics.last_used() < IDLE_CONNECTION);
            }
        }
        let mut stats = metrics::snapshot();
        stats["disk"] =
            json!(disk(&beat.data_dir).map(|d| json!({ "total_bytes": d.total_bytes, "free_bytes": d.free_bytes })));
        stats["backup_at"] = json!(backup(&beat.data_dir, Utc::now()).map(|b| b.at));
        stats["geoip"] = json!(beat.geoip.source().map(|s| json!({ "base": s.kind, "built_at": s.built_at })));
        let totals = metrics::totals();
        let delta = deltas(&sent, &totals);
        let result = async {
            let client = beat.pool.get().await?;
            if !stopping {
                client
                    .execute(
                        "INSERT INTO server_heartbeats (name, roles, version, started_at, seen_at, stats)
                         VALUES ($1, $2, $3, $4, now(), $5)
                         ON CONFLICT (name) DO UPDATE SET roles = EXCLUDED.roles, version = EXCLUDED.version,
                                started_at = EXCLUDED.started_at, seen_at = now(), stats = EXCLUDED.stats",
                        &[&beat.name, &beat.roles, &env!("CARGO_PKG_VERSION"), &started, &stats],
                    )
                    .await?;
            }
            if !delta.is_empty() {
                let kinds: Vec<&str> = delta.iter().map(|d| d.0.as_str()).collect();
                let reasons: Vec<&str> = delta.iter().map(|d| d.1.as_str()).collect();
                let counts: Vec<i64> = delta.iter().map(|d| d.2).collect();
                client
                    .execute(
                        "INSERT INTO ingest_counters (hour, kind, reason, n)
                         SELECT date_trunc('hour', now()), k, r, n FROM unnest($1::text[], $2::text[], $3::int8[]) AS t(k, r, n)
                         ON CONFLICT (hour, kind, reason) DO UPDATE SET n = ingest_counters.n + EXCLUDED.n",
                        &[&kinds, &reasons, &counts],
                    )
                    .await?;
            }
            if beats == 0 && !stopping {
                client
                    .execute(
                        "DELETE FROM server_heartbeats WHERE starts_with(name, $1 || ' ') AND name <> $2
                            AND seen_at < now() - make_interval(secs => $3)",
                        &[&beat.prefix, &beat.name, &(2.0 * HEARTBEAT.as_secs_f64())],
                    )
                    .await?;
            }
            if beats.is_multiple_of(240) && !stopping {
                client.execute("DELETE FROM server_heartbeats WHERE seen_at < now() - interval '1 day'", &[]).await?;
                client
                    .execute(
                        "DELETE FROM ingest_counters WHERE hour < now() - make_interval(days => $1)",
                        &[&COUNTERS_KEEP_DAYS],
                    )
                    .await?;
            }
            Ok::<_, AppError>(())
        }
        .await;
        match result {
            // Envoyés : le prochain envoi part de là. Sinon, ils repartent au battement suivant.
            Ok(()) => {
                sent = totals;
                if !stopping && let Err(error) = beat.salts.prepare(&beat.pool, Utc::now()).await {
                    tracing::warn!(%error, "sel du lendemain non préparé");
                }
            }
            Err(error) => tracing::warn!(%error, "battement du serveur non écrit"),
        }
        beats += 1;
        if stopping {
            break;
        }
    }
}

/// À l'arrêt, après la fin du battement : le serveur retire sa ligne.
pub async fn forget(pool: &Pool, name: &str) {
    if let Ok(client) = pool.get().await {
        let _ = client.execute("DELETE FROM server_heartbeats WHERE name = $1", &[&name]).await;
    }
}

/// Journalise les alertes qui apparaissent ou disparaissent, toutes les minutes, jusqu'au signal
/// d'arrêt. Ne tient ni l'état du serveur ni la file d'écriture.
pub async fn watch(pool: Pool, data_dir: PathBuf, mut stop: tokio::sync::watch::Receiver<bool>) {
    let mut known: Vec<Alert> = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_secs(60));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // Laisser les serveurs écrire leur premier battement.
    tokio::select! {
        _ = tokio::time::sleep(HEARTBEAT + Duration::from_secs(5)) => {}
        _ = stop.changed() => return,
    }
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            _ = stop.changed() => return,
        }
        let snapshot = collect(&pool, &data_dir, View::Instance).await;
        for a in snapshot.alerts.iter().filter(|a| !known.iter().any(|k| k.same(a))) {
            match a.level {
                "error" => tracing::error!(code = a.code, "{}", a.message),
                "warning" => tracing::warn!(code = a.code, "{}", a.message),
                _ => tracing::info!(code = a.code, "{}", a.message),
            }
        }
        for a in known.iter().filter(|k| !snapshot.alerts.iter().any(|a| a.same(k))) {
            tracing::info!(code = a.code, "fin d'alerte : {}", a.message);
        }
        known = snapshot.alerts;
    }
}

/// Somme des valeurs d'un objet JSON de compteurs.
fn sum_of(value: Option<&Value>) -> u64 {
    value.and_then(Value::as_object).map_or(0, |m| m.values().filter_map(Value::as_u64).sum())
}

/// Taille lisible, en Mo avec une décimale.
fn megabytes(bytes: u64) -> String {
    format!("{:.1} Mo", bytes as f64 / 1_048_576.0).replace('.', ",")
}

/// Compteurs par raison, lisibles : « 3 (partition), 1 (queue_full) », ou « aucun ».
fn by_reason(counts: &BTreeMap<String, i64>) -> String {
    let parts: Vec<String> =
        counts.iter().filter(|(_, n)| **n > 0).map(|(reason, n)| format!("{n} ({reason})")).collect();
    if parts.is_empty() { "aucun".into() } else { parts.join(", ") }
}

/// Octets lisibles, en Go avec une décimale.
fn gigabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1e9).replace('.', ",")
}

/// Texte de `synalyse status`.
pub fn render_text(s: &Snapshot) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let when = |age: Option<i64>| age.map(|a| format!("il y a {}", duration(a))).unwrap_or_else(|| "jamais".into());
    let _ = writeln!(out, "Synalyse {} — état au {}", s.version, s.at.format("%Y-%m-%d %H:%M:%S UTC"));
    let base = match (s.database, &s.schema) {
        (false, _) => "injoignable".to_string(),
        (true, None) => "joignable, schéma à jour".to_string(),
        (true, Some(m)) => format!("joignable ; {m}"),
    };
    let size = s.database_size_bytes.map(|b| format!(" ({} Go)", gigabytes(b.max(0) as u64))).unwrap_or_default();
    let _ = writeln!(out, "Base : {base}{size}");
    let _ = writeln!(out, "\nServeurs :");
    if s.servers.is_empty() {
        let _ = writeln!(out, "  aucun battement");
    }
    for srv in &s.servers {
        let n = |key: &str| srv.stats.get(key).and_then(Value::as_i64).unwrap_or(0);
        let _ = writeln!(
            out,
            "  {} [{}] {} — vu il y a {}, démarré il y a {}{}",
            srv.name,
            srv.roles,
            srv.version,
            duration(srv.age_seconds),
            duration((s.at - srv.started_at).num_seconds().max(0)),
            if srv.stale { " (muet)" } else { "" }
        );
        let disk = srv
            .stats
            .get("disk")
            .filter(|d| !d.is_null())
            .map(|d| {
                let b = |key: &str| d.get(key).and_then(Value::as_u64).unwrap_or(0);
                format!(", disque {} Go libres sur {} Go", gigabytes(b("free_bytes")), gigabytes(b("total_bytes")))
            })
            .unwrap_or_default();
        let mb = |key: &str| megabytes(u64::try_from(n(key)).unwrap_or(0));
        let _ = writeln!(
            out,
            "    file {} sur {}, admission {} sur {} ; depuis son démarrage : {} écrit(s), {} importé(s), {} perdu(s), {} refus{disk}",
            mb("queue"),
            mb("queue_capacity"),
            mb("admitted"),
            mb("admission_capacity"),
            n("written"),
            n("imported"),
            sum_of(srv.stats.get("lost")),
            sum_of(srv.stats.get("rejected"))
        );
    }
    let _ = writeln!(
        out,
        "\nIngestion, tous serveurs : perdus en 24 h : {} ; en 7 jours : {}",
        by_reason(&s.ingest.lost_24h),
        by_reason(&s.ingest.lost_7d)
    );
    if let Some(rejected) = &s.ingest.rejected_7d {
        let _ = writeln!(out, "  refus en 7 jours : {}", by_reason(rejected));
    }
    let _ = writeln!(out, "\nTâches :");
    for t in &s.tasks {
        let error = match (&t.last_error, t.last_error_age_seconds) {
            (Some(message), Some(age)) => format!(" ; EN ERREUR depuis {} : {message}", duration(age)),
            (Some(message), None) => format!(" ; EN ERREUR (depuis ?) : {message}"),
            (None, Some(age)) => format!(" ; dernière erreur il y a {} (résolue)", duration(age)),
            (None, None) => String::new(),
        };
        let rows =
            if t.task == "retention" { format!(" ({} projet(s), le plus ancien)", t.rows) } else { String::new() };
        let _ = writeln!(out, "  {:<17} dernier succès {}{rows}{error}", t.task, when(t.last_ok_age_seconds));
    }
    let r = &s.retention;
    if r.projects > 0 {
        // Les projets en erreur ou en retard, nommés ; les autres comptés.
        let shown: Vec<&ProjectRetention> = r.listed.iter().filter(|p| p.late || p.last_error.is_some()).collect();
        let _ = writeln!(
            out,
            "\nConservation par projet : {} projet(s), {} en retard, {} en erreur{}",
            r.projects,
            r.late,
            r.failing,
            if r.waiting > 0 { format!(", {} sans ligne de tâche", r.waiting) } else { String::new() }
        );
        for p in shown.iter().take(RETENTION_LISTED) {
            let error = p.last_error.as_ref().map(|m| format!(" ; EN ERREUR : {m}")).unwrap_or_default();
            let _ = writeln!(
                out,
                "  n° {} {} — dernier succès {}{error}",
                p.project_id,
                p.name,
                when(p.last_ok_age_seconds)
            );
        }
        let named = RETENTION_LISTED.min(shown.len()) as i64;
        if r.flagged > named {
            let _ =
                writeln!(out, "  … et {} autre(s) (--json en rend jusqu'à {RETENTION_FLAGGED_MAX})", r.flagged - named);
        }
    }
    let parts: Vec<String> = s
        .partitions
        .iter()
        .map(|p| format!("{} {}", p.month.format("%Y-%m"), if p.present { "présente" } else { "ABSENTE" }))
        .collect();
    let _ = writeln!(out, "\nPartitions : {}", if parts.is_empty() { "?".into() } else { parts.join(", ") });
    let _ = writeln!(
        out,
        "Sauvegarde : {}",
        s.backup.as_ref().map_or("inconnue".into(), |b| format!(
            "{} (il y a {})",
            b.at.format("%Y-%m-%d %H:%M UTC"),
            duration(b.age_seconds)
        ))
    );
    let _ = writeln!(out, "Localisation : {}", located(&s.servers));
    if let Some(d) = &s.disk {
        let _ = writeln!(
            out,
            "Disque de ce processus ({}) : {} Go libres sur {} Go",
            d.path,
            gigabytes(d.free_bytes),
            gigabytes(d.total_bytes)
        );
    }
    let _ = writeln!(out, "\nAlertes :");
    if s.alerts.is_empty() {
        let _ = writeln!(out, "  aucune");
    }
    for a in &s.alerts {
        let level = match a.level {
            "error" => "erreur",
            "warning" => "attention",
            _ => "info",
        };
        let _ = writeln!(out, "  [{level}] {}", a.message);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Snapshot {
        let at: DateTime<Utc> = "2026-12-05T10:00:00Z".parse().unwrap();
        Snapshot {
            at,
            version: "0",
            scope: "instance",
            database: true,
            schema: None,
            audit_writable: false,
            database_size_bytes: Some(1_000_000),
            servers: vec![Server {
                name: "synalyse serve 1@machine 0a1b2c3d".into(),
                roles: "web,ingest,query,worker".into(),
                version: "0".into(),
                started_at: at,
                seen_at: at,
                age_seconds: 5,
                stale: false,
                stats: serde_json::json!({
                    "queue": 1, "queue_capacity": 100, "written": 500, "imported": 20,
                    "lost": {"partition": 0}, "rejected": {"robot": 3},
                    "disk": {"total_bytes": 100, "free_bytes": 50},
                }),
            }],
            ingest: IngestCounts::default(),
            tasks: vec![],
            retention: Retention::default(),
            partitions: vec![
                Partition { month: "2026-12-01".parse().unwrap(), current: true, present: true },
                Partition { month: "2027-01-01".parse().unwrap(), current: false, present: true },
            ],
            backup: Some(Backup { at, age_seconds: 60 }),
            disk: Some(Disk { path: "data".into(), total_bytes: 100, free_bytes: 50 }),
            alerts: vec![],
        }
    }

    fn task(name: &str, failing: i64, overdue: i64) -> TaskState {
        TaskState {
            task: name.into(),
            rows: 1,
            last_ok: None,
            last_ok_age_seconds: None,
            last_error: (failing > 0).then(|| "verrou".to_string()),
            last_error_at: None,
            last_error_age_seconds: None,
            next_run: None,
            failing,
            overdue,
            holder: Some("synalyse serve 1@machine".into()),
        }
    }

    fn codes(s: &Snapshot) -> Vec<&'static str> {
        alerts(s).iter().map(|a| a.code).collect()
    }

    #[test]
    fn a_healthy_instance_raises_nothing() {
        assert_eq!(codes(&snapshot()), Vec::<&str>::new());
    }

    #[test]
    fn alerts_follow_what_goes_wrong() {
        let mut s = snapshot();
        s.servers[0].roles = "web".into();
        s.servers[0].stats = serde_json::json!({
            "queue": 90, "queue_capacity": 100, "disk": {"total_bytes": 100, "free_bytes": 4},
        });
        s.ingest.lost_24h = BTreeMap::from([("partition".into(), 3), ("queue_full".into(), 0)]);
        s.ingest.saturated_24h = Some(2);
        s.partitions[0].present = false;
        s.backup = None;
        s.audit_writable = true;
        let found = alerts(&s);
        let raised: Vec<&str> = found.iter().map(|a| a.code).collect();
        assert_eq!(
            raised,
            [
                "no_worker",
                "queue",
                "losses",
                "saturated",
                "partition_current",
                "audit_writable",
                "backup_unknown",
                "disk"
            ]
        );
        let losses = found.iter().find(|a| a.code == "losses").unwrap();
        assert!(losses.message.contains("3 (partition)") && !losses.message.contains("queue_full"));
        let disk = found.iter().find(|a| a.code == "disk").unwrap();
        assert_eq!(disk.level, "error");
        assert_eq!(disk.subject, s.servers[0].name, "le disque d'un serveur, pas celui qui répond");
        s.servers[0].stale = true;
        assert!(codes(&s).starts_with(&["no_server", "server_stale"]));
    }

    #[test]
    fn without_a_reporting_server_the_local_disk_counts() {
        let mut s = snapshot();
        s.servers[0].stats = serde_json::json!({"queue": 0, "queue_capacity": 100});
        s.disk = Some(Disk { path: "data".into(), total_bytes: 100, free_bytes: 8 });
        let found = alerts(&s);
        assert_eq!(found.iter().map(|a| a.code).collect::<Vec<_>>(), ["disk"]);
        assert_eq!(found[0].level, "warning");
    }

    #[test]
    fn an_alert_stays_the_same_while_only_its_message_moves() {
        let mut s = snapshot();
        s.servers[0].stale = true;
        let before = alerts(&s).into_iter().find(|a| a.code == "server_stale").unwrap();
        s.servers[0].age_seconds = 600;
        let later = alerts(&s).into_iter().find(|a| a.code == "server_stale").unwrap();
        assert_ne!(before.message, later.message, "la durée change le message");
        assert!(before.same(&later), "la surveillance ne la rejournalise pas");
        s.servers[0].name = "b".into();
        let other = alerts(&s).into_iter().find(|a| a.code == "server_stale").unwrap();
        assert!(!before.same(&other), "un autre serveur muet est une autre alerte");
        assert!(serde_json::to_value(&before).unwrap().get("subject").is_none(), "le sujet ne sort pas en JSON");
    }

    #[test]
    fn tasks_and_retention_raise_their_own_alerts() {
        let mut s = snapshot();
        s.tasks = vec![task("partitions", 1, 0), task("audit_purge", 0, 2)];
        s.retention = Retention { projects: 3, late: 1, flagged: 1, ..Retention::default() };
        assert_eq!(codes(&s), ["task_failing", "task_overdue", "retention_late"]);
        assert!(alerts(&s)[0].message.contains("verrou"));
        let first = alerts(&s).remove(0);
        s.tasks[0].last_error = Some("délai dépassé".into());
        assert!(!first.same(&alerts(&s)[0]), "une autre erreur de la tâche se journalise de nouveau");
        s.schema = Some("schéma en retard".into());
        assert_eq!(codes(&s), ["schema"], "schéma en retard : rien d'autre n'est lisible");
    }

    #[test]
    fn an_organization_sees_neither_the_others_nor_the_operator() {
        let mut s = snapshot();
        s.scope = "organization";
        s.tasks = vec![task("partitions", 1, 0), task("retention", 1, 0)];
        s.tasks[1].last_error = Some("projet 7 : journée 2026-12-01".into());
        s.ingest.rejected_7d = Some(BTreeMap::from([("robot".into(), 4)]));
        reduce(&mut s);
        assert_eq!(s.servers[0].name, "serveur 1", "ni machine ni processus");
        let stats = s.servers[0].stats.as_object().unwrap();
        assert!(stats.contains_key("queue") && stats.contains_key("disk") && stats.contains_key("lost"));
        assert!(!stats.contains_key("written") && !stats.contains_key("imported") && !stats.contains_key("rejected"));
        assert!(!s.tasks[0].last_error.as_deref().unwrap().contains("verrou"), "le texte d'une autre tâche");
        assert!(s.tasks[0].holder.is_none());
        assert_eq!(
            s.tasks[1].last_error.as_deref(),
            Some("projet 7 : journée 2026-12-01"),
            "la conservation, comptée sur ses projets"
        );
        assert!(s.ingest.rejected_7d.is_none() && s.database_size_bytes.is_none() && s.disk.is_none());
        let text = serde_json::to_string(&s).unwrap();
        assert!(!text.contains("machine") && !text.contains("\"path\""), "{text}");
    }

    #[test]
    fn counters_are_sent_once() {
        let first = deltas(&[], &[("lost", "partition", 3), ("rejected", "robot", 0)]);
        assert_eq!(first, [("lost".to_string(), "partition".to_string(), 3)]);
        let sent = [("lost", "partition", 3), ("rejected", "robot", 0)];
        assert!(deltas(&sent, &sent).is_empty(), "rien de nouveau, rien d'envoyé");
        let later = deltas(&sent, &[("lost", "partition", 5), ("rejected", "robot", 2)]);
        assert_eq!(
            later,
            [("lost".to_string(), "partition".to_string(), 2), ("rejected".to_string(), "robot".to_string(), 2)]
        );
    }

    #[test]
    fn the_text_names_late_projects_and_counts_the_others() {
        let mut s = snapshot();
        let project = |id: i64, age: i64, late: bool| ProjectRetention {
            project_id: id,
            name: format!("p{id}"),
            last_ok: None,
            last_ok_age_seconds: Some(age),
            last_error: None,
            last_error_at: None,
            last_error_age_seconds: None,
            next_run: Some(s.at - chrono::Duration::minutes(1)),
            late,
        };
        s.retention = Retention {
            projects: 3,
            late: 1,
            flagged: 1,
            listed: vec![project(2, 5 * 86_400, true)],
            ..Retention::default()
        };
        s.ingest.lost_7d = BTreeMap::from([("write_error".into(), 2)]);
        s.tasks = vec![TaskState { last_error_at: None, ..task("partitions", 1, 0) }];
        s.alerts = alerts(&s);
        let text = render_text(&s);
        assert!(text.contains("3 projet(s), 1 en retard, 0 en erreur"), "{text}");
        assert!(text.contains("n° 2 p2 — dernier succès il y a 5 j") && !text.contains("n° 1 p1"), "{text}");
        assert!(text.contains("en 7 jours : 2 (write_error)"), "{text}");
        assert!(text.contains("EN ERREUR (depuis ?)"), "une erreur d'avant la migration 11 : {text}");
        assert!(text.contains("disque 0,0 Go libres") && text.contains("Disque de ce processus (data)"), "{text}");
        assert!(text.contains("Partitions : 2026-12 présente, 2027-01 présente"), "{text}");
    }

    #[test]
    fn durations_read_well() {
        assert_eq!(duration(42), "42 s");
        assert_eq!(duration(600), "10 min");
        assert_eq!(duration(3 * 3600), "3 h");
        assert_eq!(duration(5 * 86_400), "5 j");
    }

    #[test]
    fn the_backup_stamp_is_read_from_the_data_dir() {
        let dir = std::env::temp_dir().join(format!("synalyse-status-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let now: DateTime<Utc> = "2026-12-05T10:00:00Z".parse().unwrap();
        assert!(backup(&dir, now).is_none());
        std::fs::write(dir.join(BACKUP_STAMP), "2026-12-04T22:00:00Z\nbase.dump\n").unwrap();
        let b = backup(&dir, now).unwrap();
        assert_eq!(b.age_seconds, 12 * 3600);
        assert!(disk(&dir).is_some_and(|d| d.total_bytes > 0));
        assert!(disk(&dir.join("absent/encore")).is_some(), "le plus proche parent existant");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
