//! Compteurs du processus et page `/metrics` au format texte de Prometheus, servie sur une écoute
//! interne distincte (`SYNALYSE_METRICS_LISTEN`), avec `/readyz` et `/healthz`.
//!
//! Aucune étiquette par projet, par visiteur ni par adresse : des totaux de l'instance et des
//! raisons en nombre fini. Les compteurs valent depuis le démarrage du processus (le battement
//! les ajoute aussi, par heure, à `ingest_counters`) ; l'état des tâches, des partitions, de la
//! sauvegarde et du disque est lu à chaque collecte (`status`).

use std::fmt::Write as _;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::ingest::IngestEvent;
use crate::{AppState, status};

/// Raison d'un refus à l'entrée : la requête ou l'événement n'est pas pris, sans être une perte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    /// Corps illisible, nombre d'événements invalide.
    Payload,
    /// Robot reconnu à son agent.
    Robot,
    /// Clé ou site inconnu, projet sans domaine.
    UnknownProject,
    /// Événement invalide : adresse, hôte ou nom refusé.
    InvalidEvent,
    /// Demande de non-suivi (Matomo : `rec`, `bots`, DNT, GPC).
    DoNotTrack,
    /// Événement d'import refusé.
    Import,
    /// Morceau d'enregistrement refusé.
    Recording,
}

impl Rejection {
    const ALL: [Rejection; 7] = [
        Self::Payload,
        Self::Robot,
        Self::UnknownProject,
        Self::InvalidEvent,
        Self::DoNotTrack,
        Self::Import,
        Self::Recording,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Payload => "payload",
            Self::Robot => "robot",
            Self::UnknownProject => "unknown_project",
            Self::InvalidEvent => "invalid_event",
            Self::DoNotTrack => "do_not_track",
            Self::Import => "import",
            Self::Recording => "recording",
        }
    }
}

/// Raison d'une perte : un événement accepté qui n'a pas été écrit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loss {
    /// Partition du mois absente (`writer::DROPPED`).
    Partition,
    /// File d'écriture pleine.
    QueueFull,
    /// Lot non écrit (erreur de la base).
    WriteError,
}

impl Loss {
    const ALL: [Loss; 3] = [Self::Partition, Self::QueueFull, Self::WriteError];

    pub fn name(self) -> &'static str {
        match self {
            Self::Partition => "partition",
            Self::QueueFull => "queue_full",
            Self::WriteError => "write_error",
        }
    }
}

static REJECTED: [AtomicU64; Rejection::ALL.len()] = [const { AtomicU64::new(0) }; Rejection::ALL.len()];
/// Pertes tenues ici : file pleine, lot non écrit (la partition absente est comptée par le rédacteur).
static LOST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static WRITTEN: AtomicU64 = AtomicU64::new(0);
static IMPORTED: AtomicU64 = AtomicU64::new(0);
/// Réponses HTTP par classe : 1xx à 5xx.
static HTTP: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static IN_FLIGHT: AtomicI64 = AtomicI64::new(0);

pub fn reject(reason: Rejection, count: u64) {
    let index = Rejection::ALL.iter().position(|r| *r == reason).unwrap_or(0);
    REJECTED[index].fetch_add(count, Ordering::Relaxed);
}

pub fn lose(reason: Loss, count: u64) {
    match reason {
        // Compteur tenu par le rédacteur, qui le journalise aussi.
        Loss::Partition => {
            crate::ingest::writer::DROPPED.fetch_add(count, Ordering::Relaxed);
        }
        Loss::QueueFull => {
            LOST[0].fetch_add(count, Ordering::Relaxed);
        }
        Loss::WriteError => {
            LOST[1].fetch_add(count, Ordering::Relaxed);
        }
    }
}

pub fn lost(reason: Loss) -> u64 {
    match reason {
        Loss::Partition => crate::ingest::writer::DROPPED.load(Ordering::Relaxed),
        Loss::QueueFull => LOST[0].load(Ordering::Relaxed),
        Loss::WriteError => LOST[1].load(Ordering::Relaxed),
    }
}

pub fn rejected(reason: Rejection) -> u64 {
    REJECTED[Rejection::ALL.iter().position(|r| *r == reason).unwrap_or(0)].load(Ordering::Relaxed)
}

/// Événements écrits : en direct, ou par import.
pub fn written(count: u64, imported: bool) {
    let counter = if imported { &IMPORTED } else { &WRITTEN };
    counter.fetch_add(count, Ordering::Relaxed);
}

pub fn http_response(status: u16) {
    if let Some(counter) = HTTP.get(usize::from(status / 100).wrapping_sub(1)) {
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// Octets en vol : corps reçus en cours de traitement et événements en file d'écriture. Compté
/// tant que la garde vit.
#[derive(Debug)]
pub struct InFlight(i64);

impl InFlight {
    pub fn new(bytes: usize) -> Self {
        let bytes = i64::try_from(bytes).unwrap_or(i64::MAX);
        IN_FLIGHT.fetch_add(bytes, Ordering::Relaxed);
        Self(bytes)
    }

    /// Garde d'un événement mis en file : sa taille approchée en mémoire.
    pub fn event(event: &IngestEvent) -> Self {
        Self::new(event_bytes(event))
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(self.0, Ordering::Relaxed);
    }
}

pub fn bytes_in_flight() -> i64 {
    IN_FLIGHT.load(Ordering::Relaxed).max(0)
}

/// Taille approchée d'un événement en mémoire : la structure et ses textes.
pub fn event_bytes(event: &IngestEvent) -> usize {
    fn json(value: &serde_json::Value) -> usize {
        match value {
            serde_json::Value::String(s) => s.len() + 24,
            serde_json::Value::Array(items) => 24 + items.iter().map(json).sum::<usize>(),
            serde_json::Value::Object(map) => 48 + map.iter().map(|(k, v)| k.len() + 24 + json(v)).sum::<usize>(),
            _ => 16,
        }
    }
    std::mem::size_of::<IngestEvent>()
        + event.name.len()
        + event.host.len()
        + event.path.len()
        + event.title.as_ref().map_or(0, String::len)
        + event.distinct.as_ref().map_or(0, String::len)
        + event.props.as_ref().map_or(0, json)
        + event.traits.as_ref().map_or(0, json)
}

/// Pertes et refus de ce processus depuis son démarrage : (genre, raison, nombre).
pub fn totals() -> Vec<(&'static str, &'static str, u64)> {
    Loss::ALL
        .iter()
        .map(|l| ("lost", l.name(), lost(*l)))
        .chain(Rejection::ALL.iter().map(|r| ("rejected", r.name(), rejected(*r))))
        .collect()
}

/// Compteurs de ce processus, écrits dans son battement (`server_heartbeats.stats`) : la page
/// « État » et `synalyse status` les lisent pour chaque serveur. `queue` et `capacity` : la file
/// d'écriture.
pub fn snapshot(queue: usize, capacity: usize) -> serde_json::Value {
    let lost: serde_json::Map<String, serde_json::Value> =
        Loss::ALL.iter().map(|l| (l.name().to_string(), lost(*l).into())).collect();
    let rejected: serde_json::Map<String, serde_json::Value> =
        Rejection::ALL.iter().map(|r| (r.name().to_string(), rejected(*r).into())).collect();
    serde_json::json!({
        "queue": queue,
        "queue_capacity": capacity,
        "bytes_in_flight": bytes_in_flight(),
        "written": WRITTEN.load(Ordering::Relaxed),
        "imported": IMPORTED.load(Ordering::Relaxed),
        "lost": lost,
        "rejected": rejected,
    })
}

/// Une métrique : nom, aide, type, puis ses valeurs (étiquettes, valeur).
fn family(out: &mut String, name: &str, help: &str, kind: &str, values: &[(String, f64)]) {
    let _ = writeln!(out, "# HELP {name} {help}");
    let _ = writeln!(out, "# TYPE {name} {kind}");
    for (labels, value) in values {
        if labels.is_empty() {
            let _ = writeln!(out, "{name} {value}");
        } else {
            let _ = writeln!(out, "{name}{{{labels}}} {value}");
        }
    }
}

fn one(value: f64) -> Vec<(String, f64)> {
    vec![(String::new(), value)]
}

fn label(key: &str, value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
    format!("{key}=\"{escaped}\"")
}

/// Texte de `/metrics`.
pub fn render(state: &AppState, snapshot: &status::Snapshot) -> String {
    let mut out = String::with_capacity(4096);
    let capacity = state.writer.max_capacity();
    family(
        &mut out,
        "synalyse_build_info",
        "Version du binaire.",
        "gauge",
        &[(label("version", env!("CARGO_PKG_VERSION")), 1.0)],
    );
    family(
        &mut out,
        "synalyse_database_up",
        "Base joignable (1) ou non (0).",
        "gauge",
        &one(f64::from(u8::from(snapshot.database))),
    );
    family(
        &mut out,
        "synalyse_schema_up_to_date",
        "Schéma à jour (1) ou en retard (0).",
        "gauge",
        &one(f64::from(u8::from(snapshot.database && snapshot.schema.is_none()))),
    );
    family(
        &mut out,
        "synalyse_ingest_queue_events",
        "Événements en file d'écriture.",
        "gauge",
        &one((capacity - state.writer.capacity()) as f64),
    );
    family(
        &mut out,
        "synalyse_ingest_queue_capacity",
        "Capacité de la file d'écriture.",
        "gauge",
        &one(capacity as f64),
    );
    family(
        &mut out,
        "synalyse_ingest_bytes_in_flight",
        "Octets en vol : corps en traitement et événements en file.",
        "gauge",
        &one(bytes_in_flight() as f64),
    );
    family(
        &mut out,
        "synalyse_events_written_total",
        "Événements écrits depuis le démarrage, par origine.",
        "counter",
        &[
            (label("source", "live"), WRITTEN.load(Ordering::Relaxed) as f64),
            (label("source", "import"), IMPORTED.load(Ordering::Relaxed) as f64),
        ],
    );
    family(
        &mut out,
        "synalyse_ingest_lost_total",
        "Événements acceptés puis perdus depuis le démarrage, par raison.",
        "counter",
        &Loss::ALL.iter().map(|l| (label("reason", l.name()), lost(*l) as f64)).collect::<Vec<_>>(),
    );
    family(
        &mut out,
        "synalyse_ingest_rejected_total",
        "Requêtes ou événements refusés à l'entrée depuis le démarrage, par raison.",
        "counter",
        &Rejection::ALL.iter().map(|r| (label("reason", r.name()), rejected(*r) as f64)).collect::<Vec<_>>(),
    );
    family(
        &mut out,
        "synalyse_http_responses_total",
        "Réponses HTTP depuis le démarrage, par classe d'état.",
        "counter",
        &HTTP
            .iter()
            .enumerate()
            .map(|(i, c)| (label("class", &format!("{}xx", i + 1)), c.load(Ordering::Relaxed) as f64))
            .collect::<Vec<_>>(),
    );
    let tasks = &snapshot.tasks;
    family(
        &mut out,
        "synalyse_job_last_success_timestamp_seconds",
        "Dernier passage réussi d'une tâche (pour retention : le plus ancien des projets).",
        "gauge",
        &tasks
            .iter()
            .filter_map(|t| t.last_ok.map(|at| (label("task", &t.task), at.timestamp() as f64)))
            .collect::<Vec<_>>(),
    );
    family(
        &mut out,
        "synalyse_job_failing",
        "Lignes d'une tâche dont le dernier passage a échoué.",
        "gauge",
        &tasks.iter().map(|t| (label("task", &t.task), t.failing as f64)).collect::<Vec<_>>(),
    );
    family(
        &mut out,
        "synalyse_job_overdue",
        "Lignes d'une tâche en retard sur leur prochain passage.",
        "gauge",
        &tasks.iter().map(|t| (label("task", &t.task), t.overdue as f64)).collect::<Vec<_>>(),
    );
    family(
        &mut out,
        "synalyse_retention_late_projects",
        "Projets dont la conservation n'a pas réussi depuis 48 heures.",
        "gauge",
        &one(snapshot.retention.late as f64),
    );
    family(
        &mut out,
        "synalyse_partition_missing",
        "Partition mensuelle absente (1) : mois courant ou suivant.",
        "gauge",
        &snapshot
            .partitions
            .iter()
            .map(|p| (label("month", if p.current { "current" } else { "next" }), f64::from(u8::from(!p.present))))
            .collect::<Vec<_>>(),
    );
    if let Some(disk) = &snapshot.disk {
        family(
            &mut out,
            "synalyse_data_dir_free_bytes",
            "Place libre du dossier de données.",
            "gauge",
            &one(disk.free_bytes as f64),
        );
        family(
            &mut out,
            "synalyse_data_dir_size_bytes",
            "Taille du système de fichiers du dossier de données.",
            "gauge",
            &one(disk.total_bytes as f64),
        );
    }
    if let Some(size) = snapshot.database_size_bytes {
        family(&mut out, "synalyse_database_size_bytes", "Taille de la base.", "gauge", &one(size as f64));
    }
    if let Some(backup) = &snapshot.backup {
        family(
            &mut out,
            "synalyse_last_backup_timestamp_seconds",
            "Dernière sauvegarde connue.",
            "gauge",
            &one(backup.at.timestamp() as f64),
        );
    }
    family(
        &mut out,
        "synalyse_alerts",
        "Alertes de l'état du service, par niveau.",
        "gauge",
        &["error", "warning"]
            .iter()
            .map(|level| (label("level", level), snapshot.alerts.iter().filter(|a| a.level == *level).count() as f64))
            .collect::<Vec<_>>(),
    );
    out
}

async fn metrics(State(state): State<AppState>) -> Response {
    let snapshot = status::collect(&state.pool, &state.config.data_dir, status::View::Instance).await;
    let mut response = render(&state, &snapshot).into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"));
    response
}

async fn not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}

/// Routeur de l'écoute interne : `/metrics`, `/readyz`, `/healthz`.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/metrics", get(metrics))
        .route("/readyz", get(status::readyz_detailed))
        .route("/healthz", get(crate::health))
        .fallback(not_found)
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_add_up_by_reason() {
        let before = rejected(Rejection::Robot);
        reject(Rejection::Robot, 2);
        assert_eq!(rejected(Rejection::Robot), before + 2);
        let lost_before = lost(Loss::QueueFull);
        lose(Loss::QueueFull, 1);
        assert_eq!(lost(Loss::QueueFull), lost_before + 1);
        let names: Vec<&str> =
            Rejection::ALL.iter().map(|r| r.name()).chain(Loss::ALL.iter().map(|l| l.name())).collect();
        assert!(names.iter().all(|n| n.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')), "{names:?}");
    }

    #[test]
    fn bytes_in_flight_follow_their_guards() {
        let before = IN_FLIGHT.load(Ordering::Relaxed);
        let guard = InFlight::new(1000);
        assert_eq!(IN_FLIGHT.load(Ordering::Relaxed), before + 1000);
        drop(guard);
        assert_eq!(IN_FLIGHT.load(Ordering::Relaxed), before);
    }

    #[test]
    fn families_follow_the_text_format() {
        let mut out = String::new();
        family(&mut out, "x_total", "Aide.", "counter", &[(label("reason", "a\"b"), 3.0), (String::new(), 1.5)]);
        assert_eq!(out, "# HELP x_total Aide.\n# TYPE x_total counter\nx_total{reason=\"a\\\"b\"} 3\nx_total 1.5\n");
    }

    #[test]
    fn http_classes_ignore_nonsense() {
        let before = HTTP[4].load(Ordering::Relaxed);
        http_response(503);
        http_response(0);
        http_response(999);
        assert_eq!(HTTP[4].load(Ordering::Relaxed), before + 1);
    }
}
