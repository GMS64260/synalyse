//! Tâches de fond (architecture § 5.8). Leur état vit dans `job_state`, une ligne par tâche, et
//! par projet pour `retention` : plusieurs serveurs peuvent les lancer, aucune n'est exécutée deux
//! fois en même temps.
//!
//! - Une tâche à étapes courtes (`retention`, `salts_purge`, `recordings_purge`, `people_purge`, `cohorts`,
//!   `projects_purge`) prend sa ligne par `FOR UPDATE SKIP LOCKED` dans la transaction même de chaque étape : le
//!   travail, le prochain passage et le verrou sont validés ensemble.
//! - La tâche `partitions` ne tient pas dans une transaction (`DETACH … CONCURRENTLY`) : elle prend
//!   un bail (`holder`, `lease_until`) avec un numéro de génération, le renouvelle avant chaque
//!   opération et n'enregistre son avancement que si la génération n'a pas changé.
//!
//! Le calendrier suit l'heure de la base. L'heure de travail d'une tâche (`now`) peut être injectée
//! (`synalyse jobs run --now <instant>`) : un passage à heure injectée ne déplace pas le calendrier.
//!
//! `partitions` et `audit_purge` passent par la connexion propriétaire : la première crée des
//! tables, la seconde efface des lignes du journal d'audit, que le rôle application ne peut pas
//! toucher.
//!
//! Le serveur de rôle `worker` fait tourner chaque tâche dans sa propre boucle : un long passage de
//! `retention` ne retarde ni la purge du sel ni un mois demandé par un import.

pub mod cohorts;
pub mod partitions;
pub mod people;
pub mod projects;
pub mod retention;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use chrono::{DateTime, Utc};
use deadpool_postgres::{Client, Pool, Transaction};
use tokio_postgres::GenericClient;

use crate::audit;
use crate::auth::limiter;
use crate::error::AppError;
use crate::ingest::salts;
use crate::recording;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Task {
    /// Partitions mensuelles d'`events` et de `sessions` (§ 3.7), par la connexion propriétaire.
    Partitions,
    /// Conservation de l'audience, projet par projet : agrégation puis purge des journées
    /// expirées, puis des personnes inactives (§ 3.9).
    Retention,
    /// Sels de l'empreinte quotidienne, effacés deux heures après la fin de leur jour (§ 8.4).
    SaltsPurge,
    /// Enregistrements de session expirés et leurs fichiers.
    RecordingsPurge,
    /// Personnes effacées à la demande : leurs visites, leurs événements et leurs enregistrements, par étapes.
    PeoplePurge,
    /// Personnes de chaque cohorte, recalculées chaque heure ou à la demande.
    Cohorts,
    /// Sites supprimés : toutes leurs données, par étapes.
    ProjectsPurge,
    /// Journal d'audit : entrées et adresses IP expirées (§ 8.1), par la connexion propriétaire.
    AuditPurge,
}

impl Task {
    /// Ordre d'un passage de `synalyse jobs run` : les partitions, puis le sel (une seule
    /// requête), avant les tâches longues.
    pub const ALL: [Task; 8] = [
        Task::Partitions,
        Task::SaltsPurge,
        Task::Retention,
        Task::RecordingsPurge,
        Task::PeoplePurge,
        Task::Cohorts,
        Task::ProjectsPurge,
        Task::AuditPurge,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Partitions => "partitions",
            Self::Retention => "retention",
            Self::SaltsPurge => "salts_purge",
            Self::RecordingsPurge => "recordings_purge",
            Self::PeoplePurge => "people_purge",
            Self::Cohorts => "cohorts",
            Self::ProjectsPurge => "projects_purge",
            Self::AuditPurge => "audit_purge",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|task| task.name() == name)
    }

    /// Une ligne par projet ; les autres tâches ont une seule ligne, de projet 0.
    pub fn per_project(self) -> bool {
        matches!(self, Self::Retention)
    }

    /// Tâche qui passe par la connexion propriétaire (`SYNALYSE_DATABASE_OWNER_URL`).
    pub fn needs_owner(self) -> bool {
        matches!(self, Self::Partitions | Self::AuditPurge)
    }

    /// Délai entre deux passages réussis.
    pub fn interval(self) -> chrono::Duration {
        match self {
            // Gardes comptées en jours : quatre passages par jour suffisent.
            Self::AuditPurge => chrono::Duration::hours(6),
            _ => chrono::Duration::hours(1),
        }
    }
}

/// Avance le prochain passage d'une tâche sans l'attendre : si elle tourne, elle revoit d'elle-même ce qui l'attend avant
/// une minute ([`LOOK`]).
pub async fn wake(client: &impl GenericClient, task: Task) -> Result<(), AppError> {
    client
        .execute(
            "UPDATE job_state SET next_run = now()
              WHERE (task, project_id) IN (SELECT task, project_id FROM job_state
                                            WHERE task = $1 AND project_id = 0 FOR UPDATE SKIP LOCKED)",
            &[&task.name()],
        )
        .await?;
    Ok(())
}

/// Délai le plus long entre deux regards d'une tâche qu'une demande peut avancer pendant qu'elle finit.
pub const LOOK: chrono::Duration = chrono::Duration::minutes(1);

/// Suite d'une étape réussie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Il reste du travail : la ligne reste due.
    Continue,
    /// Prochain passage après ce délai.
    After(chrono::Duration),
    /// Prochain passage à l'intervalle de la tâche.
    Interval,
}

/// Résultat d'une étape, validé avec elle.
#[derive(Debug)]
pub struct Step {
    pub next: Next,
    /// Ce que l'étape a fait, s'il y a lieu de le dire.
    pub line: Option<String>,
    pub archived_days: usize,
    /// Lignes supprimées, pour le budget d'un passage.
    pub rows: u64,
    /// Rien n'a pu être fait (projet occupé) : le passage n'est pas compté comme réussi.
    pub busy: bool,
    /// Fichiers d'enregistrement à supprimer une fois la transaction validée.
    pub files: Vec<(i64, String)>,
}

impl Step {
    pub fn new(next: Next, line: Option<String>) -> Self {
        Self { next, line, archived_days: 0, rows: 0, busy: false, files: Vec::new() }
    }
}

/// Demande d'exécution.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// Tâches à lancer, dans l'ordre de `Task::ALL` ; vide : toutes.
    pub tasks: Vec<Task>,
    /// Projet visé, pour les tâches par projet.
    pub project: Option<i64>,
    /// Lance les tâches même si elles ne sont pas dues.
    pub force: bool,
    /// Heure de travail injectée (essais, rattrapage) ; sinon l'heure courante.
    pub now: Option<DateTime<Utc>>,
    /// Partitions : créer et rattacher seulement, sans rien retirer (`synalyse migrate`).
    pub create_only: bool,
    /// Passage régulier du serveur : rien à expliquer quand une tâche ne tourne pas.
    pub quiet: bool,
}

impl Request {
    pub fn forced(tasks: &[Task]) -> Self {
        Self { tasks: tasks.to_vec(), force: true, ..Self::default() }
    }

    /// Demande faite à la main (tâche nommée, projet visé ou passage forcé), et non passage régulier.
    fn explicit(&self) -> bool {
        !self.quiet && (self.force || self.project.is_some() || !self.tasks.is_empty())
    }

    /// Tâches lancées, dans l'ordre d'un passage.
    pub fn selected(&self) -> Vec<Task> {
        Task::ALL.into_iter().filter(|task| self.tasks.is_empty() || self.tasks.contains(task)).collect()
    }
}

/// Compte rendu d'un passage.
#[derive(Debug, Default)]
pub struct Report {
    /// Travail fait, à journaliser.
    pub lines: Vec<String>,
    /// État des tâches non lancées (pas dues, occupées), utile en ligne de commande seulement.
    pub notes: Vec<String>,
    pub errors: Vec<String>,
    pub archived_days: usize,
}

/// Étapes successives d'une même ligne dans un passage : au-delà, elle laisse la place aux
/// autres et revient une minute plus tard.
const STEPS_PER_PASS: usize = 7;
/// Une cohorte par étape, le plus souvent en un instant.
const COHORTS_PER_PASS: usize = 200;
/// Lignes supprimées par une même ligne dans un passage : au-delà, elle revient une minute plus
/// tard. Un rattrapage (conservation raccourcie, historique importé) n'écrit donc pas sans
/// répit. Une journée n'est jamais coupée : elle est agrégée et purgée dans la même transaction.
const ROWS_PER_PASS: u64 = 50_000;
/// Nouvel essai après une erreur.
const RETRY_AFTER_ERROR: chrono::Duration = chrono::Duration::minutes(1);
/// Retour d'une ligne qui a encore du travail après `STEPS_PER_PASS` étapes.
const YIELD_DELAY: chrono::Duration = chrono::Duration::minutes(1);
/// Durée d'un bail, renouvelé avant chaque opération.
const LEASE: &str = "10 minutes";
/// Essais d'intégration : pause après la prise de la ligne ou du bail, pour montrer qu'un second
/// exécuteur ne lance pas la même tâche.
const TEST_PAUSE: &str = "SYNALYSE_TEST_JOB_PAUSE_MS";

/// Ligne due la plus ancienne, prise sans attendre celles qu'un autre exécuteur tient.
const PICK: &str = "SELECT project_id FROM job_state
                     WHERE task = $1 AND ($2 OR next_run <= now())
                       AND ($3::bigint IS NULL OR project_id = $3) AND project_id <> ALL($4::bigint[])
                     ORDER BY next_run, project_id LIMIT 1
                     FOR UPDATE SKIP LOCKED";

/// Fin d'une étape ; un délai nul (heure injectée) garde le calendrier. Une étape qui n'a rien
/// pu faire (`$4` faux : projet occupé) ne touche ni `last_ok` ni `last_error`.
const FINISH: &str = "UPDATE job_state
                         SET next_run = COALESCE(now() + make_interval(secs => $3::float8), next_run),
                             last_ok = CASE WHEN $4 THEN now() ELSE last_ok END,
                             last_error = CASE WHEN $4 THEN NULL ELSE last_error END
                       WHERE task = $1 AND project_id = $2";

#[derive(Clone)]
pub struct Runner {
    pool: Pool,
    /// Connexion propriétaire, pour `partitions` et `audit_purge` (rôle `worker`).
    owner: Option<Pool>,
    data_dir: PathBuf,
    /// Nom de l'exécuteur dans `job_state.holder`.
    holder: String,
}

impl Runner {
    pub fn new(pool: Pool, owner: Option<Pool>, data_dir: PathBuf, application: &str) -> Self {
        Self { pool, owner, data_dir, holder: instance_name(application) }
    }

    /// Connexion d'une tâche : propriétaire pour celles qui en ont besoin.
    fn pool_for(&self, task: Task) -> Result<&Pool, AppError> {
        if !task.needs_owner() {
            return Ok(&self.pool);
        }
        self.owner.as_ref().ok_or_else(|| {
            AppError::Internal(format!(
                "connexion propriétaire absente : la tâche « {} » tourne sur un serveur de rôle worker \
                 ou par « synalyse jobs run {} », avec SYNALYSE_DATABASE_OWNER_URL",
                task.name(),
                task.name()
            ))
        })
    }

    /// Lignes de `job_state` : une par tâche globale, une par projet pour `retention`.
    pub async fn ensure_rows(&self) -> Result<(), AppError> {
        let client = self.pool.get().await?;
        let global: Vec<&str> = Task::ALL.iter().filter(|t| !t.per_project()).map(|t| t.name()).collect();
        client
            .execute(
                "INSERT INTO job_state (task, project_id, next_run) SELECT t, 0, now() FROM unnest($1::text[]) AS t
                 ON CONFLICT DO NOTHING",
                &[&global],
            )
            .await?;
        client
            .execute(
                "INSERT INTO job_state (task, project_id, next_run) SELECT 'retention', id, now() FROM projects
                  WHERE archived_at IS NULL
                 ON CONFLICT DO NOTHING",
                &[],
            )
            .await?;
        client
            .execute(
                "DELETE FROM job_state j WHERE j.task = 'retention'
                    AND NOT EXISTS (SELECT 1 FROM projects p WHERE p.id = j.project_id AND p.archived_at IS NULL)",
                &[],
            )
            .await?;
        Ok(())
    }

    /// Lance les tâches demandées. Une erreur d'une tâche n'empêche pas les suivantes.
    pub async fn run(&self, request: &Request) -> Report {
        let mut report = Report::default();
        for task in request.selected() {
            let result = match task {
                Task::Partitions => self.run_leased(task, request, &mut report).await,
                _ => self.run_locked(task, request, &mut report).await,
            };
            if let Err(error) = result {
                report.errors.push(format!("{} : {error}", task.name()));
            }
        }
        report
    }

    /// Tâche à étapes : chacune prend sa ligne dans sa propre transaction.
    async fn run_locked(&self, task: Task, request: &Request, report: &mut Report) -> Result<(), AppError> {
        let project = if task.per_project() { request.project } else { None };
        let injected = request.now.is_some();
        let mut client = self.pool_for(task)?.get().await?;
        let mut done: Vec<i64> = Vec::new();
        // Par ligne : étapes faites et lignes supprimées dans ce passage.
        let mut steps: HashMap<i64, (usize, u64)> = HashMap::new();
        let mut paused = false;
        let (mut rows, mut archived) = (0, 0);
        loop {
            let tx = client.transaction().await?;
            let Some(row) = tx.query_opt(PICK, &[&task.name(), &request.force, &project, &done]).await? else {
                break;
            };
            let id: i64 = row.get(0);
            if !paused {
                paused = true;
                pause(task, Some(id)).await;
            }
            let now = request.now.unwrap_or_else(Utc::now);
            match self.step(task, &tx, id, now).await {
                Ok(step) => {
                    let (count, deleted) = steps.entry(id).or_default();
                    *count += 1;
                    *deleted += step.rows;
                    let most = if task == Task::Cohorts { COHORTS_PER_PASS } else { STEPS_PER_PASS };
                    let within = *count < most && *deleted < ROWS_PER_PASS;
                    let (delay, again) = match step.next {
                        Next::Continue if within => (chrono::Duration::zero(), true),
                        Next::Continue => (YIELD_DELAY, false),
                        Next::After(delay) => (delay, false),
                        Next::Interval => (task.interval(), false),
                    };
                    let seconds = (!injected).then(|| delay.num_milliseconds() as f64 / 1000.0);
                    tx.execute(FINISH, &[&task.name(), &id, &seconds, &!step.busy]).await?;
                    if injected && task == Task::Retention && (step.rows > 0 || step.archived_days > 0) {
                        record_injected(&tx, id, now, &step).await?;
                    }
                    tx.commit().await?;
                    let missing = step
                        .files
                        .iter()
                        .filter(|(project, file)| !recording::delete_file(&self.data_dir, *project, file))
                        .count();
                    if *count == 1 {
                        rows += 1;
                    }
                    archived += step.archived_days;
                    report.lines.extend(step.line);
                    if missing > 0 {
                        // Lignes supprimées, fichiers absents : effacés à la main, ou dossier d'un autre serveur.
                        let line = format!(
                            "{} : {missing} fichier(s) d'enregistrement introuvable(s) dans {}",
                            task.name(),
                            self.data_dir.join("recordings").display()
                        );
                        tracing::warn!("{line}");
                        report.lines.push(line);
                    }
                    if !again {
                        done.push(id);
                    }
                }
                Err(error) => {
                    drop(tx);
                    // Même à heure injectée : une erreur se retente vite, sans attendre l'heure prévue.
                    let retry = Some(RETRY_AFTER_ERROR.num_seconds() as f64);
                    record_error(&client, task, id, &error, retry).await?;
                    let what = if task.per_project() { format!(" (projet {id})") } else { String::new() };
                    report.errors.push(format!("{}{what} : {error}", task.name()));
                    done.push(id);
                }
            }
        }
        report.archived_days += archived;
        let label = task.name();
        if rows > 0 && task.per_project() {
            report.notes.push(format!("{label} : {rows} projet(s) traité(s), {archived} journée(s) archivée(s)"));
        } else if rows > 0 {
            report.notes.push(format!("{label} : passage fait"));
        } else if request.explicit() {
            // Demande à la main : dire pourquoi rien n'a tourné (la boucle du serveur n'en a pas besoin).
            let id = project.unwrap_or(0);
            let state = client
                .query_opt(
                    "SELECT next_run <= now(), next_run FROM job_state WHERE task = $1 AND project_id = $2",
                    &[&label, &id],
                )
                .await?;
            report.notes.push(match (state, project) {
                (None, Some(id)) => format!("{label} : projet {id} inconnu"),
                (None, None) if task.per_project() => format!("{label} : aucun projet dû"),
                (None, None) => format!("{label} : ligne absente de job_state"),
                (Some(row), _) if request.force || row.get::<_, bool>(0) => {
                    let what = project.map(|id| format!(" (projet {id})")).unwrap_or_default();
                    format!("{label}{what} : occupée par un autre exécuteur")
                }
                (Some(_), None) if task.per_project() => format!("{label} : aucun projet dû"),
                (Some(row), _) => {
                    let next: DateTime<Utc> = row.get(1);
                    format!("{label} : pas encore due (prochain passage {})", next.format("%Y-%m-%d %H:%M:%S UTC"))
                }
            });
        }
        Ok(())
    }

    async fn step(&self, task: Task, tx: &Transaction<'_>, project: i64, now: DateTime<Utc>) -> Result<Step, AppError> {
        match task {
            Task::Retention => retention::step(tx, project, now).await,
            Task::SaltsPurge => {
                let purged = salts::purge(tx, now).await?;
                // Fenêtres échues du limiteur de connexions : le sel du jour sale aussi ses clés.
                limiter::purge(&**tx).await?;
                let line = (purged > 0).then(|| format!("salts_purge : {purged} sel(s) effacé(s)"));
                // Une seconde après l'heure : l'horloge de la base peut avancer un peu sur celle du serveur.
                Ok(Step::new(Next::After(salts::next_purge(now) - now + chrono::Duration::seconds(1)), line))
            }
            Task::RecordingsPurge => {
                // Sans le dossier des serveurs qui reçoivent les enregistrements, supprimer les
                // lignes laisserait leurs fichiers pour toujours : rien n'est supprimé.
                let dir = self.data_dir.join("recordings");
                if !dir.is_dir() && recording::any_expired(&**tx, now).await? {
                    return Err(AppError::Internal(format!(
                        "dossier des enregistrements introuvable ({}) : rien n'est supprimé ; lancez la tâche avec \
                         le SYNALYSE_DATA_DIR des serveurs qui reçoivent les enregistrements",
                        dir.display()
                    )));
                }
                let mut files = recording::expired(&**tx, now).await?;
                let mut lines = Vec::new();
                if !files.is_empty() {
                    lines.push(format!("recordings_purge : {} enregistrement(s) supprimé(s)", files.len()));
                }
                // Fichiers sans ligne : effacés eux aussi une fois la transaction validée, mais
                // seulement dans un dossier qui appartient à cette base.
                let owner = recording::data_dir_owner(&**tx, &self.data_dir).await?;
                if owner == recording::DataDir::Ours {
                    let orphans = recording::orphans(&**tx, &self.data_dir).await?;
                    if !orphans.is_empty() {
                        lines.push(format!("{} fichier(s) orphelin(s) effacé(s)", orphans.len()));
                        files.extend(orphans);
                    }
                } else if let Some(warning) = owner.warning(&self.data_dir) {
                    tracing::warn!("recordings_purge : {warning}");
                    lines.push(warning);
                }
                let line = (!lines.is_empty()).then(|| {
                    let text = lines.join(" ; ");
                    if text.starts_with("recordings_purge") { text } else { format!("recordings_purge : {text}") }
                });
                Ok(Step { files, ..Step::new(Next::Interval, line) })
            }
            Task::PeoplePurge => people::step(tx, &self.data_dir).await,
            Task::Cohorts => cohorts::step(tx, now).await,
            Task::ProjectsPurge => projects::step(tx, &self.data_dir).await,
            Task::AuditPurge => audit::purge(&**tx, now).await,
            Task::Partitions => Err(AppError::Internal("la tâche « partitions » prend un bail".into())),
        }
    }

    /// Tâche sous bail, par la connexion propriétaire.
    async fn run_leased(&self, task: Task, request: &Request, report: &mut Report) -> Result<(), AppError> {
        let owner = self.pool_for(task)?;
        let label = task.name();
        let injected = request.now.is_some();
        let now = request.now.unwrap_or_else(Utc::now);
        let mut client = owner.get().await?;
        let pending = partitions::pending(&client, now).await?;
        let lease = match Lease::take(&mut client, task, &self.holder, request.force, pending).await? {
            Taken::Lease(lease) => lease,
            Taken::Held(holder) => {
                report.notes.push(format!("{label} : bail tenu par « {holder} »"));
                return Ok(());
            }
            Taken::NotDue(next) => {
                report.notes.push(format!(
                    "{label} : pas encore due (prochain passage {})",
                    next.format("%Y-%m-%d %H:%M:%S UTC")
                ));
                return Ok(());
            }
        };
        pause(task, None).await;
        let result = partitions::run(&mut client, &lease, now, request.create_only).await;
        // Le passage rend toujours ses verrous consultatifs et son délai de verrou.
        let reset = client.batch_execute("RESET lock_timeout; SELECT pg_advisory_unlock_all()").await;
        match result {
            Ok(passage) => {
                report.lines.extend(passage.lines);
                // Une création manquée retient les demandes jusqu'au prochain essai ; une suppression
                // manquée est retentée une minute plus tard, sans retenir les demandes.
                let error = if !passage.missed.is_empty() {
                    Some(format!("{}{}", partitions::INCOMPLETE, passage.missed.join(" ; ")))
                } else if !passage.unremoved.is_empty() {
                    Some(passage.unremoved.join(" ; "))
                } else {
                    None
                };
                let delay = match &error {
                    Some(_) => Some(RETRY_AFTER_ERROR.num_seconds() as f64),
                    None => (!injected).then(|| task.interval().num_seconds() as f64),
                };
                if !lease.finish(&client, delay, error.as_deref()).await? {
                    report.errors.push(format!("{label} : bail perdu, avancement non enregistré"));
                } else if error.is_none() {
                    report.notes.push(format!("{label} : passage fait"));
                }
                for problem in passage.missed.iter().chain(&passage.unremoved) {
                    report.errors.push(format!("{label} : {problem}"));
                }
            }
            Err(error) => {
                // Même à heure injectée : une erreur se retente vite, sans attendre l'heure prévue.
                let retry = Some(RETRY_AFTER_ERROR.num_seconds() as f64);
                lease.finish(&client, retry, Some(&error.to_string())).await?;
                report.errors.push(format!("{label} : {error}"));
            }
        }
        reset?;
        Ok(())
    }
}

/// Nom d'un processus dans `job_state.holder` et `server_heartbeats` : application, pid,
/// machine, puis quatre octets tirés une fois par processus. En conteneur, le pid vaut souvent 1,
/// et deux conteneurs en réseau hôte partagent le nom de la machine : le suffixe les distingue,
/// comme deux incarnations successives d'un conteneur redémarré.
pub fn instance_name(application: &str) -> String {
    static SUFFIX: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let suffix = SUFFIX.get_or_init(|| crate::ids::hex(&crate::ids::random_bytes::<4>()));
    format!("{} {suffix}", instance_prefix(application))
}

/// Début du nom d'un processus, commun à ses incarnations successives : application, pid, machine.
pub fn instance_prefix(application: &str) -> String {
    let host = std::env::var("HOSTNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty());
    let pid = std::process::id();
    match host {
        Some(host) => format!("{application} {pid}@{host}"),
        None => format!("{application} {pid}"),
    }
}

/// Suppression faite à un instant injecté (`synalyse jobs run --now <instant>`) : une décision de
/// l'exploitant, écrite au journal de l'organisation du projet dans la transaction de l'étape.
async fn record_injected(tx: &Transaction<'_>, project: i64, now: DateTime<Utc>, step: &Step) -> Result<(), AppError> {
    let org: Option<i64> =
        tx.query_opt("SELECT org_id FROM projects WHERE id = $1", &[&project]).await?.map(|r| r.get(0));
    let entry = audit::Entry::system("commande synalyse jobs run", "jobs.retention")
        .org(org)
        .project(Some(project))
        .target("project", project)
        .after(serde_json::json!({ "instant": now, "archived_days": step.archived_days, "rows": step.rows }));
    audit::record(&**tx, entry).await
}

/// Erreur d'une étape : enregistrée sur sa ligne, si personne d'autre ne la tient.
async fn record_error(
    client: &Client,
    task: Task,
    project: i64,
    error: &AppError,
    retry_seconds: Option<f64>,
) -> Result<(), AppError> {
    client
        .execute(
            "UPDATE job_state SET last_error = $3, last_error_at = now(),
                    next_run = COALESCE(now() + make_interval(secs => $4::float8), next_run)
              WHERE (task, project_id) IN (SELECT task, project_id FROM job_state
                                            WHERE task = $1 AND project_id = $2 FOR UPDATE SKIP LOCKED)",
            &[&task.name(), &project, &error.to_string(), &retry_seconds],
        )
        .await?;
    Ok(())
}

async fn pause(task: Task, project: Option<i64>) {
    let Some(ms) = std::env::var(TEST_PAUSE).ok().and_then(|v| v.parse::<u64>().ok()) else {
        return;
    };
    let what = project.filter(|id| *id != 0).map(|id| format!(" (projet {id})")).unwrap_or_default();
    eprintln!("pause d'essai : {}{what}, {ms} ms", task.name());
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

/// Bail d'une tâche : valable tant que sa génération est celle de la ligne.
pub struct Lease {
    task: Task,
    generation: i64,
}

enum Taken {
    Lease(Lease),
    Held(String),
    NotDue(DateTime<Utc>),
}

impl Lease {
    /// Prend le bail si la tâche est due (ou forcée, ou si `pending`) et que personne ne le tient.
    async fn take(
        client: &mut Client,
        task: Task,
        holder: &str,
        force: bool,
        pending: bool,
    ) -> Result<Taken, AppError> {
        client
            .execute(
                "INSERT INTO job_state (task, project_id, next_run) VALUES ($1, 0, now()) ON CONFLICT DO NOTHING",
                &[&task.name()],
            )
            .await?;
        let tx = client.transaction().await?;
        // « En bon état » : aucune erreur, ou seulement des suppressions manquées.
        let row = tx
            .query_opt(
                "SELECT next_run <= now(), next_run, holder, lease_until > clock_timestamp(),
                        last_error IS NULL OR NOT starts_with(last_error, $2)
                   FROM job_state WHERE task = $1 AND project_id = 0 FOR UPDATE SKIP LOCKED",
                &[&task.name(), &partitions::INCOMPLETE],
            )
            .await?;
        let Some(row) = row else {
            return Ok(Taken::Held("un exécuteur qui prend le bail".into()));
        };
        let (due, next, current, held, healthy): (bool, DateTime<Utc>, Option<String>, Option<bool>, bool) =
            (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4));
        if held == Some(true) {
            return Ok(Taken::Held(current.unwrap_or_default()));
        }
        // Un mois demandé n'attend pas l'heure, sauf après une création manquée : nouvel essai à `next_run`.
        if !(force || due || (pending && healthy)) {
            return Ok(Taken::NotDue(next));
        }
        let generation: i64 = tx
            .query_one(
                &format!(
                    "UPDATE job_state SET holder = $2, lease_until = clock_timestamp() + interval '{LEASE}',
                            generation = generation + 1
                      WHERE task = $1 AND project_id = 0 RETURNING generation"
                ),
                &[&task.name(), &holder],
            )
            .await?
            .get(0);
        tx.commit().await?;
        Ok(Taken::Lease(Lease { task, generation }))
    }

    /// Prolonge le bail avant une opération ; erreur si un autre exécuteur l'a repris.
    pub async fn renew(&self, client: &Client) -> Result<(), AppError> {
        let renewed = client
            .execute(
                &format!(
                    "UPDATE job_state SET lease_until = clock_timestamp() + interval '{LEASE}'
                      WHERE task = $1 AND project_id = 0 AND generation = $2 AND lease_until > clock_timestamp()"
                ),
                &[&self.task.name(), &self.generation],
            )
            .await?;
        if renewed == 0 {
            return Err(AppError::Internal(format!(
                "bail perdu (génération {}) : un autre exécuteur a repris la tâche, arrêt",
                self.generation
            )));
        }
        Ok(())
    }

    /// Rend le bail et enregistre le passage, seulement si la génération est toujours la sienne.
    async fn finish(&self, client: &Client, delay_seconds: Option<f64>, error: Option<&str>) -> Result<bool, AppError> {
        let recorded = client
            .execute(
                "UPDATE job_state
                    SET holder = NULL, lease_until = NULL,
                        next_run = COALESCE(now() + make_interval(secs => $3::float8), next_run),
                        last_ok = CASE WHEN $4::text IS NULL THEN now() ELSE last_ok END,
                        last_error = $4,
                        last_error_at = CASE WHEN $4::text IS NULL THEN last_error_at ELSE now() END
                  WHERE task = $1 AND project_id = 0 AND generation = $2",
                &[&self.task.name(), &self.generation, &delay_seconds, &error],
            )
            .await?;
        Ok(recorded == 1)
    }
}

/// Boucles du rôle `worker` : une par tâche, qui regarde toutes les dix secondes au plus si elle est
/// due. L'exclusivité ne dépend pas des boucles : elle est tenue par `job_state`.
pub async fn run_periodically(runner: Runner) {
    const ROWS: Duration = Duration::from_secs(300);
    // Laisser démarrer l'ingestion avant de prendre des verrous de maintenance.
    tokio::time::sleep(Duration::from_secs(15)).await;
    for task in Task::ALL {
        tokio::spawn(run_task_periodically(runner.clone(), task));
    }
    // Lignes des projets créés depuis le démarrage (et des tâches, si on les a effacées).
    let mut tick = tokio::time::interval(ROWS);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        if let Err(error) = runner.ensure_rows().await {
            tracing::warn!(%error, "lignes des tâches de fond");
        }
    }
}

async fn run_task_periodically(runner: Runner, task: Task) {
    let request = Request { tasks: vec![task], quiet: true, ..Request::default() };
    // Quelqu'un attend devant l'écran que sa cohorte se calcule.
    let every = if task == Task::Cohorts { 2 } else { 10 };
    let mut tick = tokio::time::interval(Duration::from_secs(every));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let report = runner.run(&request).await;
        for line in &report.lines {
            tracing::info!("{line}");
        }
        for error in &report.errors {
            tracing::warn!("{error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_names_round_trip() {
        for task in Task::ALL {
            assert_eq!(Task::parse(task.name()), Some(task));
        }
        assert_eq!(Task::parse("archive"), None);
        assert_eq!(Task::ALL[0], Task::Partitions, "les partitions passent avant le reste");
        assert_eq!(Task::ALL[1], Task::SaltsPurge, "le sel avant les tâches longues");
        assert!(Task::Retention.per_project() && !Task::Partitions.per_project());
        assert_eq!(Task::parse("audit_purge"), Some(Task::AuditPurge));
        let owners: Vec<Task> = Task::ALL.into_iter().filter(|t| t.needs_owner()).collect();
        assert_eq!(
            owners,
            [Task::Partitions, Task::AuditPurge],
            "seules ces tâches touchent ce que l'application ne peut pas"
        );
    }

    #[test]
    fn requests_select_tasks_in_order() {
        assert_eq!(Request::default().selected(), Task::ALL.to_vec());
        let some = Request { tasks: vec![Task::RecordingsPurge, Task::Partitions], ..Request::default() };
        assert_eq!(some.selected(), [Task::Partitions, Task::RecordingsPurge]);
        assert!(Request::forced(&[Task::Retention]).force);
        assert!(!Request::default().explicit(), "passage régulier du serveur");
        assert!(Request { project: Some(3), ..Request::default() }.explicit());
        assert!(!Request { tasks: vec![Task::Retention], quiet: true, ..Request::default() }.explicit());
    }

    #[test]
    fn instance_names_are_unique_per_process() {
        let name = instance_name("synalyse serve");
        assert_eq!(name, instance_name("synalyse serve"), "le même pour tout le processus");
        let prefix = instance_prefix("synalyse serve");
        let suffix = name.strip_prefix(&format!("{prefix} ")).expect("le nom commence par le préfixe");
        assert!(suffix.len() == 8 && suffix.bytes().all(|b| b.is_ascii_hexdigit()), "{name}");
    }

    #[test]
    fn job_sql_stays_out_of_events() {
        // Le calendrier ne lit ni n'écrit les tables de données.
        for sql in [PICK, FINISH] {
            assert!(sql.contains("job_state") && !sql.contains("events") && !sql.contains("sessions"));
        }
        assert!(PICK.contains("FOR UPDATE SKIP LOCKED"));
    }
}
