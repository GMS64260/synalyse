//! Compteurs du processus et page `/metrics` au format texte de Prometheus, servie sur une écoute
//! interne distincte (`SYNALYSE_METRICS_LISTEN`), avec `/readyz` et `/healthz`.
//!
//! Aucune étiquette par projet, par visiteur ni par adresse : des totaux de l'instance et des
//! raisons en nombre fini. Les compteurs valent depuis le démarrage du processus (le battement
//! les ajoute aussi, par heure, à `ingest_counters`) ; l'état des tâches, des partitions, de la
//! sauvegarde et du disque est lu à chaque collecte (`status`).

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use serde_json::{Map, Value};

use crate::ingest::{CanonicalEvent, GroupTraits};
use crate::meta::groups::Group;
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
    /// Adresse exclue par un administrateur du projet (postes de l'équipe, supervision).
    Excluded,
    /// Événement d'import refusé.
    Import,
    /// Morceau d'enregistrement refusé.
    Recording,
    /// Envoi refusé faute de place : budget d'admission plein, créneau des enregistrements pris (503).
    Saturated,
    /// Propriétés d'un événement ou d'une personne abandonnées au-delà du plafond (l'événement, lui, est gardé).
    Properties,
    /// Événement d'une personne effacée, d'avant sa demande et arrivé après.
    Erased,
    /// Groupe d'un sixième type (l'événement, lui, est gardé).
    Group,
}

impl Rejection {
    const ALL: [Rejection; 12] = [
        Self::Payload,
        Self::Robot,
        Self::UnknownProject,
        Self::InvalidEvent,
        Self::DoNotTrack,
        Self::Excluded,
        Self::Import,
        Self::Recording,
        Self::Saturated,
        Self::Properties,
        Self::Erased,
        Self::Group,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Payload => "payload",
            Self::Robot => "robot",
            Self::UnknownProject => "unknown_project",
            Self::InvalidEvent => "invalid_event",
            Self::DoNotTrack => "do_not_track",
            Self::Excluded => "excluded",
            Self::Import => "import",
            Self::Recording => "recording",
            Self::Saturated => "saturated",
            Self::Properties => "properties",
            Self::Erased => "erased",
            Self::Group => "group",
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
    /// Lot non écrit, ou envoi arrivé sans sel du jour à lire (erreur de la base).
    WriteError,
    /// Événement isolé par la bissection d'un lot : la base le refuse (« lot poison »).
    DataError,
}

impl Loss {
    const ALL: [Loss; 4] = [Self::Partition, Self::QueueFull, Self::WriteError, Self::DataError];

    pub fn name(self) -> &'static str {
        match self {
            Self::Partition => "partition",
            Self::QueueFull => "queue_full",
            Self::WriteError => "write_error",
            Self::DataError => "data_error",
        }
    }
}

static REJECTED: [AtomicU64; Rejection::ALL.len()] = [const { AtomicU64::new(0) }; Rejection::ALL.len()];
/// Pertes tenues ici : file pleine, lot non écrit, événement refusé par la base (la partition
/// absente est comptée par le rédacteur).
static LOST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static WRITTEN: AtomicU64 = AtomicU64::new(0);
static IMPORTED: AtomicU64 = AtomicU64::new(0);
/// Réponses HTTP par classe : 1xx à 5xx.
static HTTP: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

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
        Loss::DataError => {
            LOST[2].fetch_add(count, Ordering::Relaxed);
        }
    }
}

pub fn lost(reason: Loss) -> u64 {
    match reason {
        Loss::Partition => crate::ingest::writer::DROPPED.load(Ordering::Relaxed),
        Loss::QueueFull => LOST[0].load(Ordering::Relaxed),
        Loss::WriteError => LOST[1].load(Ordering::Relaxed),
        Loss::DataError => LOST[2].load(Ordering::Relaxed),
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

/// Transactions du rédacteur et leur durée, par file : [direct, import]. Le débit propre au
/// rédacteur se lit en événements écrits par seconde d'écriture, quel que soit le client.
static WRITES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static WRITE_MICROS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Nouveaux essais après une erreur passagère.
static RETRIES: AtomicU64 = AtomicU64::new(0);

/// Une transaction d'écriture finie, réussie ou non.
pub fn write_time(elapsed: std::time::Duration, imported: bool) {
    let i = usize::from(imported);
    WRITES[i].fetch_add(1, Ordering::Relaxed);
    WRITE_MICROS[i].fetch_add(u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX), Ordering::Relaxed);
}

pub fn retried() {
    RETRIES.fetch_add(1, Ordering::Relaxed);
}

/// Bride d'un journal que des envois pourraient multiplier : une ligne par minute au plus. Les
/// lignes tues sont comptées et dites par la suivante.
pub struct Throttle {
    /// Minute (depuis le démarrage) de la dernière ligne écrite, plus un ; 0 : jamais.
    last: AtomicU64,
    skipped: AtomicU64,
}

impl Throttle {
    pub const fn new() -> Self {
        Self { last: AtomicU64::new(0), skipped: AtomicU64::new(0) }
    }

    /// Some(lignes tues depuis la dernière) si une ligne peut être écrite maintenant.
    pub fn allow(&self) -> Option<u64> {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        let minute = START.get_or_init(std::time::Instant::now).elapsed().as_secs() / 60 + 1;
        let last = self.last.load(Ordering::Relaxed);
        if last != minute && self.last.compare_exchange(last, minute, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            Some(self.skipped.swap(0, Ordering::Relaxed))
        } else {
            self.skipped.fetch_add(1, Ordering::Relaxed);
            None
        }
    }
}

pub fn http_response(status: u16) {
    if let Some(counter) = HTTP.get(usize::from(status / 100).wrapping_sub(1)) {
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// Octets en vol : corps admis et événements en file ou en cours d'écriture (`admission`).
pub fn bytes_in_flight() -> i64 {
    i64::try_from(crate::admission::bytes_in_flight()).unwrap_or(i64::MAX)
}

/// Octets que glibc prend pour une allocation de `size` octets : un en-tête de 8 octets, un
/// alignement de 16, 32 au moins.
const fn chunk(size: usize) -> usize {
    if size == 0 {
        return 0;
    }
    let bytes = (size + 8 + 15) & !15;
    if bytes < 32 { 32 } else { bytes }
}

/// Nœud d'un objet JSON (`BTreeMap<String, Value>`) : 11 clés, 11 valeurs, le lien au parent et,
/// pour un nœud interne, 12 liens vers ses enfants.
const MAP_NODE: usize =
    chunk(11 * (std::mem::size_of::<String>() + std::mem::size_of::<serde_json::Value>()) + 16 + 12 * 8);
/// Entrées par nœud au pire : un nœud plein se coupe en deux.
const MAP_FILL: usize = 5;

/// Mémoire tenue par une valeur JSON hors de sa place dans son parent : ses textes, ses listes
/// et les nœuds de ses objets, comptés comme l'allocateur les prend. Une entrée `"k": 1` coûte
/// environ 180 octets, pas les 30 de son texte.
fn json_bytes(value: &serde_json::Value) -> usize {
    use serde_json::Value;
    match value {
        Value::String(s) => chunk(s.capacity()),
        Value::Array(items) => {
            chunk(items.capacity() * std::mem::size_of::<Value>()) + items.iter().map(json_bytes).sum::<usize>()
        }
        Value::Object(map) => map_bytes(map),
        _ => 0,
    }
}

fn map_bytes(map: &Map<String, Value>) -> usize {
    map.len().div_ceil(MAP_FILL) * MAP_NODE
        + map.iter().map(|(k, v)| chunk(k.capacity()) + json_bytes(v)).sum::<usize>()
}

/// Mémoire d'un événement : sa structure et tout ce qu'elle possède, comptés comme l'allocateur
/// les prend (vérifié par un allocateur compteur, voir les tests). La file d'écriture et le
/// budget de l'import s'en servent : ce qu'ils bornent est la mémoire réelle.
pub fn event_bytes(event: &CanonicalEvent) -> usize {
    let text = |s: &Option<String>| s.as_ref().map_or(0, |s| chunk(s.capacity()));
    let acq = &event.acquisition;
    std::mem::size_of::<CanonicalEvent>()
        + chunk(event.name.capacity())
        + chunk(event.host.capacity())
        + chunk(event.path.capacity())
        + text(&event.distinct)
        + text(&event.lang)
        + text(&acq.referrer_host)
        + text(&acq.utm_source)
        + text(&acq.utm_medium)
        + text(&acq.utm_campaign)
        // Partagé par les événements d'un envoi, compté pour chacun.
        + event.place.as_deref().map_or(0, |place| {
            chunk(std::mem::size_of_val(place) + 2 * std::mem::size_of::<usize>())
                + chunk(place.country.capacity())
                + text(&place.region)
                + text(&place.city)
        })
        + event.props.as_ref().map_or(0, json_bytes)
        + event.before.as_ref().map_or(0, |text| chunk(text.len()))
        + groups_bytes(event)
        + event.change.as_deref().map_or(0, |change| {
            chunk(std::mem::size_of_val(change))
                + map_bytes(&change.set)
                + map_bytes(&change.once)
                // Un ensemble de noms tient moins de place qu'un objet des mêmes clés.
                + change.unset.len().div_ceil(MAP_FILL) * MAP_NODE
                + change.unset.iter().map(|name| chunk(name.capacity())).sum::<usize>()
        })
}

/// Groupes d'un événement, et les propriétés que son envoi leur pose. Les premiers sont partagés par tout l'envoi, et
/// comptés pour chacun de ses événements.
fn groups_bytes(event: &CanonicalEvent) -> usize {
    let group = |group: &Group| chunk(group.kind.capacity()) + chunk(group.key.capacity());
    let shared = match event.groups.len() {
        0 => 0,
        _ => chunk(std::mem::size_of_val(&*event.groups) + 2 * std::mem::size_of::<usize>()),
    };
    shared
        + event.groups.iter().map(group).sum::<usize>()
        + event.group_traits.as_deref().map_or(0, |list| {
            chunk(std::mem::size_of::<GroupTraits>())
                + chunk(list.capacity() * std::mem::size_of::<(Group, Map<String, Value>)>())
                + list.iter().map(|(one, traits)| group(one) + map_bytes(traits)).sum::<usize>()
        })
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
/// « État » et `synalyse status` les lisent pour chaque serveur. `queue` et `queue_capacity` :
/// octets de la file d'écriture ; `admitted` et `admission_capacity` : budget d'admission.
pub fn snapshot() -> serde_json::Value {
    let (queue, capacity) = (crate::admission::queue().used(), crate::admission::queue().capacity());
    let (admitted, admission_capacity) = crate::admission::admitted();
    let lost: serde_json::Map<String, serde_json::Value> =
        Loss::ALL.iter().map(|l| (l.name().to_string(), lost(*l).into())).collect();
    let rejected: serde_json::Map<String, serde_json::Value> =
        Rejection::ALL.iter().map(|r| (r.name().to_string(), rejected(*r).into())).collect();
    serde_json::json!({
        "queue": queue,
        "queue_capacity": capacity,
        "admitted": admitted,
        "admission_capacity": admission_capacity,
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
pub fn render(snapshot: &status::Snapshot) -> String {
    let mut out = String::with_capacity(4096);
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
    let (queue, (admitted, admission_capacity)) = (crate::admission::queue(), crate::admission::admitted());
    family(
        &mut out,
        "synalyse_ingest_queue_bytes",
        "Octets des événements en file d'écriture ou en cours d'écriture.",
        "gauge",
        &one(queue.used() as f64),
    );
    family(
        &mut out,
        "synalyse_ingest_queue_capacity_bytes",
        "Capacité de la file d'écriture, en octets.",
        "gauge",
        &one(queue.capacity() as f64),
    );
    family(
        &mut out,
        "synalyse_ingest_admitted_bytes",
        "Octets réservés dans le budget d'admission : corps reçus et texte décompressé.",
        "gauge",
        &one(admitted as f64),
    );
    family(
        &mut out,
        "synalyse_ingest_admission_capacity_bytes",
        "Budget d'admission des corps reçus, en octets.",
        "gauge",
        &one(admission_capacity as f64),
    );
    family(
        &mut out,
        "synalyse_ingest_bytes_in_flight",
        "Octets en vol : corps admis et événements en file ou en cours d'écriture.",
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
    let queues = [label("queue", "live"), label("queue", "import")];
    family(
        &mut out,
        "synalyse_ingest_writes_total",
        "Transactions d'écriture du rédacteur depuis le démarrage, par file.",
        "counter",
        &queues.iter().zip(&WRITES).map(|(l, c)| (l.clone(), c.load(Ordering::Relaxed) as f64)).collect::<Vec<_>>(),
    );
    family(
        &mut out,
        "synalyse_ingest_write_seconds_total",
        "Durée cumulée des transactions d'écriture du rédacteur, par file.",
        "counter",
        &queues
            .iter()
            .zip(&WRITE_MICROS)
            .map(|(l, c)| (l.clone(), c.load(Ordering::Relaxed) as f64 / 1e6))
            .collect::<Vec<_>>(),
    );
    family(
        &mut out,
        "synalyse_ingest_retries_total",
        "Nouveaux essais d'écriture après une erreur passagère.",
        "counter",
        &one(RETRIES.load(Ordering::Relaxed) as f64),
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
    let mut response = render(&snapshot).into_response();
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

    /// Allocateur des tests unitaires : glibc, plus le compte, par fil, des octets qu'il tient,
    /// comptés comme `chunk`. Un fil par test : les tests voisins ne s'y mêlent pas.
    struct Counting;

    std::thread_local! {
        static HELD: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    }

    fn count(delta: isize) {
        let _ = HELD.try_with(|held| held.set(held.get() + delta));
    }

    // SAFETY : tout est délégué à l'allocateur du système, sans rien changer aux blocs.
    unsafe impl std::alloc::GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
            count(chunk(layout.size()) as isize);
            unsafe { std::alloc::System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
            count(-(chunk(layout.size()) as isize));
            unsafe { std::alloc::System.dealloc(ptr, layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
            count(chunk(new_size) as isize - chunk(layout.size()) as isize);
            unsafe { std::alloc::System.realloc(ptr, layout, new_size) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    /// Octets alloués par `make` et encore tenus par ce qu'il rend.
    fn measured<T>(make: impl FnOnce() -> T) -> (T, usize) {
        let before = HELD.with(std::cell::Cell::get);
        let value = make();
        (value, (HELD.with(std::cell::Cell::get) - before).max(0) as usize)
    }

    #[test]
    fn event_sizes_cover_what_the_allocator_holds() {
        use serde_json::{Value, json};
        let many_small = Value::Object((0..200).map(|i| (format!("k{i}"), json!(i))).collect());
        let sorted_small = Value::Object((0..200).map(|i| (format!("k{i:03}"), json!(true))).collect());
        let strings = Value::Object((0..20).map(|i| (format!("champ_{i}"), json!("v".repeat(60)))).collect());
        let big = json!({ "a": "a".repeat(1000), "b": "b".repeat(900) });
        let nested = json!({ "liste": [1, "deux", { "trois": [3.0, null] }], "objet": { "x": { "y": "z" } } });
        for shape in [many_small, sorted_small, strings, big, nested] {
            let text = shape.to_string();
            let (value, held) = measured(|| serde_json::from_str::<Value>(&text).unwrap());
            let counted = json_bytes(&value);
            assert!(counted >= held, "{counted} < {held} : {text:.60}");
            assert!(counted <= held * 3 / 2 + 64, "{counted} trop loin de {held} : {text:.60}");
        }
        // Un événement entier : sa copie tient ce que tient l'original.
        let event = crate::ingest::normalize::test_event(json!({ "plan": "pro", "n": 3, "texte": "x".repeat(300) }));
        let (copy, held) = measured(|| event.clone());
        let counted = event_bytes(&copy) - std::mem::size_of::<CanonicalEvent>();
        assert!(counted >= held && counted <= held * 3 / 2 + 64, "{counted} pour {held}");
        // Avec ses groupes : partagés par l'envoi, ils se mesurent ici avec l'événement qui les porte.
        let named = |key: &str| Group { kind: "entreprise".into(), key: key.into() };
        let (full, held) = measured(|| {
            let traits = json!({ "name": "Boulangerie Durand", "offre": "pro", "postes": 12 });
            let mut full = event.clone();
            full.groups = vec![named("e-1"), named("un numéro plus long que les autres")].into();
            full.group_traits = Some(Box::new(vec![(named("e-1"), traits.as_object().cloned().unwrap())]));
            full
        });
        let counted = event_bytes(&full) - std::mem::size_of::<CanonicalEvent>();
        assert!(counted >= held && counted <= held * 3 / 2 + 64, "{counted} pour {held}");
    }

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
