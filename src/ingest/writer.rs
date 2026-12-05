//! Rédacteur : reçoit les événements par un canal et les écrit par lots, une transaction par
//! lot (architecture § 5.4) : identité, visites, puis `EventStore::persist`.
//!
//! Il ne crée jamais de partition (§ 3.7) : un mois absent est demandé à la tâche « partitions ».
//! En direct, les événements de ce mois sont écartés et comptés (le retard est borné : la tâche
//! tient toujours le mois courant et le suivant) ; un import reçoit 503 et réessaie.
//!
//! Le rédacteur sert aussi le direct : un import n'y attend jamais un verrou. Si un autre import
//! du même projet s'écrit, ou si la conservation archive ce projet, il reçoit 503 et réessaie.
//!
//! Un import est rejouable : ses événements portent un uuid déterministe, et ceux dont la clé
//! primaire existe déjà sont comptés comme doublons, pas réécrits. Les journées archivées restent
//! scellées.
//!
//! Une visite regroupe les événements d'un même acteur tant que deux événements consécutifs
//! ne sont pas séparés de plus de trente minutes, sur 24 heures au plus. La recherche passe
//! par la base : plusieurs serveurs peuvent écrire pour le même projet, le cache en mémoire
//! n'est qu'un accélérateur. Les visites ouvertes des acteurs absents du cache sont lues en
//! une seule requête pour tout le lot.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use deadpool_postgres::{Pool, Transaction};
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot};

use super::IngestEvent;
use crate::error::AppError;
use crate::jobs::retention::sealed_days;
use crate::meta::persons::{self, Override, Seen};
use crate::store::pg::{archive, partitions, write};
use crate::store::{EventRow, EventStore, NewSession, PreparedBatch, SessionDelta, SessionKey, with_title};
use crate::{db, ids, metrics};

pub enum Msg {
    /// Événement en direct, et sa place comptée dans les octets en vol jusqu'à la fin de
    /// l'écriture de son lot.
    Event(Box<IngestEvent>, metrics::InFlight),
    Import {
        project: i64,
        events: Vec<IngestEvent>,
        reply: oneshot::Sender<Result<Written, AppError>>,
        _slot: OwnedSemaphorePermit,
        _held: metrics::InFlight,
    },
}

/// Bilan d'un lot écrit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Written {
    pub events: usize,
    /// Événements d'import déjà présents (même uuid au même instant), non réécrits.
    pub duplicates: usize,
}

/// Délai conseillé à un import qui vise un mois absent : la tâche « partitions » regarde les
/// demandes toutes les dix secondes.
const RETRY_AFTER_SECONDS: u64 = 15;
/// Délai conseillé à un import qui trouve son projet occupé (autre import, archivage d'une journée).
const BUSY_RETRY_SECONDS: u64 = 5;

/// Événements en direct écartés faute de partition depuis le démarrage du processus.
pub static DROPPED: AtomicU64 = AtomicU64::new(0);

const BATCH_MAX: usize = 500;
const BATCH_WAIT: Duration = Duration::from_millis(150);
const SESSION_GAP_MINUTES: i64 = 30;
const SESSION_MAX_HOURS: i64 = 24;
const CACHE_MAX: usize = 50_000;

#[derive(Debug, Clone)]
struct Session {
    id: i64,
    actor_id: i64,
    anchor_at: DateTime<Utc>,
    started_at: DateTime<Utc>,
    last_at: DateTime<Utc>,
}

impl Session {
    fn accepts(&self, ts: DateTime<Utc>) -> bool {
        ts >= self.started_at
            && ts - self.last_at <= chrono::Duration::minutes(SESSION_GAP_MINUTES)
            && ts - self.started_at <= chrono::Duration::hours(SESSION_MAX_HOURS)
    }

    fn key(&self, project: i64) -> SessionKey {
        (project, self.anchor_at, self.id)
    }
}

impl From<write::OpenSession> for Session {
    fn from(s: write::OpenSession) -> Self {
        Self { id: s.id, actor_id: s.actor_id, anchor_at: s.anchor_at, started_at: s.started_at, last_at: s.last_at }
    }
}

#[derive(Default)]
struct State {
    /// (projet, acteur) → dernière visite connue.
    sessions: HashMap<(i64, i64), Session>,
    /// Mois dont les partitions existent (direct seulement : un mois ancien peut disparaître).
    months: HashSet<NaiveDate>,
}

/// Ce que le lot en cours prépare avant de l'écrire.
#[derive(Default)]
struct Pending {
    /// Visites créées par le lot, écrites d'un bloc avec leurs compteurs.
    created: HashMap<SessionKey, NewSession>,
    deltas: HashMap<SessionKey, SessionDelta>,
    seen: HashMap<(i64, i64), Seen>,
    links: Vec<(i64, String, i64)>,
    overrides: Vec<Override>,
    events: Vec<EventRow>,
}

pub async fn run(pool: Pool, mut rx: mpsc::Receiver<Msg>) {
    let mut state = State::default();
    let mut pending = None;
    loop {
        let first = match pending.take() {
            Some(msg) => Some(msg),
            None => rx.recv().await,
        };
        // Les gardes des octets en vol suivent le lot jusqu'à la fin de son écriture : un lot qui
        // attend une base lente reste compté.
        let mut held = Vec::new();
        let mut batch = match first {
            None => break,
            Some(Msg::Event(event, guard)) => {
                held.push(guard);
                vec![*event]
            }
            Some(Msg::Import { project, mut events, reply, _slot, _held }) => {
                // Une visite détaillée peut avoir été purgée depuis le dernier import.
                // On relit la base pour les imports, sans réutiliser le cache du direct.
                let result = write_batch(&pool, &mut State::default(), &mut events, Some(project)).await;
                if let Ok(written) = &result {
                    metrics::written(written.events as u64, true);
                }
                state.sessions.retain(|(id, _), _| *id != project);
                let _ = reply.send(result);
                continue;
            }
        };
        let deadline = tokio::time::sleep(BATCH_WAIT);
        tokio::pin!(deadline);
        while batch.len() < BATCH_MAX {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(Msg::Event(event, guard)) => {
                        held.push(guard);
                        batch.push(*event);
                    }
                    Some(import) => { pending = Some(import); break; },
                    None => break,
                },
                _ = &mut deadline => break,
            }
        }
        match write_batch(&pool, &mut state, &mut batch, None).await {
            Ok(written) => metrics::written(written.events as u64, false),
            Err(error) => {
                // Le cache peut contenir des visites qui n'ont pas été validées : on repart de la base.
                state.sessions.clear();
                metrics::lose(metrics::Loss::WriteError, batch.len() as u64);
                tracing::error!(%error, events = batch.len(), "lot d'événements non écrit");
            }
        }
        drop(held);
    }
}

async fn write_batch(
    pool: &Pool,
    state: &mut State,
    batch: &mut Vec<IngestEvent>,
    imported_project: Option<i64>,
) -> Result<Written, AppError> {
    if batch.is_empty() {
        return Ok(Written::default());
    }
    // Tri stable : à instant égal, l'ordre d'arrivée, que l'uuid v7 conserve.
    batch.sort_by_key(|e| e.ts);
    let mut months: Vec<NaiveDate> = batch.iter().map(|e| db::month_of(e.ts.date_naive())).collect();
    months.dedup();
    let mut client = pool.get().await?;

    if imported_project.is_none() {
        let unknown: Vec<NaiveDate> = months.iter().copied().filter(|m| !state.months.contains(m)).collect();
        if !unknown.is_empty() {
            let missing: HashSet<NaiveDate> = partitions::missing(&**client, &unknown).await?.into_iter().collect();
            state.months.extend(unknown.iter().filter(|m| !missing.contains(m)));
            if !missing.is_empty() {
                let list: Vec<NaiveDate> = missing.iter().copied().collect();
                partitions::request(&**client, &list).await?;
                let before = batch.len();
                batch.retain(|e| !missing.contains(&db::month_of(e.ts.date_naive())));
                let dropped = (before - batch.len()) as u64;
                metrics::lose(metrics::Loss::Partition, dropped);
                let total = DROPPED.load(Ordering::Relaxed);
                tracing::error!(
                    mois = ?list,
                    ecartes = dropped,
                    depuis_le_demarrage = total,
                    "partition absente : événements perdus, mois demandé à la tâche « partitions » (serveur worker lancé ?)"
                );
                if batch.is_empty() {
                    return Ok(Written::default());
                }
            }
        }
    }
    if state.sessions.len() > CACHE_MAX {
        state.sessions.clear();
    }

    // Import : journées archivées lues d'abord, sans verrou ; leurs événements ne demandent aucun
    // mois. Elles sont relues sous verrou dans la transaction.
    let import_days = match imported_project {
        Some(project) => {
            let mut days: Vec<NaiveDate> = batch.iter().map(|e| e.ts.with_timezone(&e.tz).date_naive()).collect();
            days.sort_unstable();
            days.dedup();
            let archived = archive::archived_days(&**client, project, &days).await?;
            months = batch
                .iter()
                .filter(|e| !archived.contains(&e.ts.with_timezone(&e.tz).date_naive()))
                .map(|e| db::month_of(e.ts.date_naive()))
                .collect();
            months.sort_unstable();
            months.dedup();
            days
        }
        None => Vec::new(),
    };

    let tx = client.transaction().await?;
    let mut skipped = vec![false; batch.len()];
    let mut duplicates = 0;
    let sealed = if let Some(project) = imported_project {
        let busy = |message: &str| AppError::Unavailable { message: message.into(), retry_after: BUSY_RETRY_SECONDS };
        if !write::try_lock_import(&tx, project).await? {
            return Err(busy("Un autre import de ce projet est en cours d'écriture : réessayez."));
        }
        // Verrous des mois d'abord : la tâche ne supprime pas un mois entre la vérification et l'écriture.
        let locked = partitions::try_lock_months_shared(&*tx, &months).await?;
        let missing = if locked { partitions::missing(&*tx, &months).await? } else { Vec::new() };
        if !locked || !missing.is_empty() {
            drop(tx);
            partitions::request(&**client, &missing).await?;
            let list: Vec<String> = missing.iter().map(|m| m.format("%Y-%m").to_string()).collect();
            let message = if locked {
                format!("Partitions absentes pour {} : la tâche « partitions » les crée, réessayez.", list.join(", "))
            } else {
                "Un mois visé est en cours de maintenance par la tâche « partitions » : réessayez.".to_string()
            };
            return Err(AppError::Unavailable { message, retry_after: RETRY_AFTER_SECONDS });
        }
        let Some(sealed) = sealed_days(&tx, project, &import_days, false).await? else {
            return Err(busy("La conservation archive une journée de ce projet : réessayez."));
        };
        // Doublons : déjà écrits par un import précédent, ou répétés dans ce lot.
        let keys: Vec<(DateTime<Utc>, ids::Uuid)> =
            batch.iter_mut().map(|e| (e.ts, *e.uuid.get_or_insert_with(ids::uuid_v7))).collect();
        let present = write::existing(&tx, project, &keys).await?;
        let mut seen = HashSet::new();
        for (i, key) in keys.iter().enumerate() {
            let day = batch[i].ts.with_timezone(&batch[i].tz).date_naive();
            if sealed.contains(&day) {
                continue;
            }
            if present.contains(&i) || !seen.insert(*key) {
                skipped[i] = true;
                duplicates += 1;
            }
        }
        sealed
    } else {
        HashSet::new()
    };

    // Identité : une seule lecture des correspondances pour tout le lot.
    let mut keys: Vec<(i64, String)> =
        batch.iter().filter_map(|e| e.distinct.as_ref().map(|d| (e.project_id, d.clone()))).collect();
    keys.sort();
    keys.dedup();
    let known = persons::resolve(&tx, &keys).await?;
    let actor_of = |event: &IngestEvent| match &event.distinct {
        Some(distinct) => known.get(&(event.project_id, distinct.clone())).copied(),
        None => Some(event.visitor),
    };
    let mut open = open_sessions(&tx, state, batch, |event| actor_of(event).unwrap_or(event.visitor)).await?;

    let mut lot = Pending::default();
    for (event, skipped) in batch.iter_mut().zip(skipped) {
        let day = event.ts.with_timezone(&event.tz).date_naive();
        if skipped || sealed.contains(&day) {
            continue;
        }
        let actor = match (actor_of(event), &event.distinct) {
            (Some(actor), _) => actor,
            (None, Some(distinct)) => {
                lot.links.push((event.project_id, distinct.clone(), event.visitor));
                event.visitor
            }
            (None, None) => event.visitor,
        };
        let session = resolve_session(&tx, state, &mut open, &mut lot, event, actor).await?;
        if event.distinct.is_some() {
            let entry = lot.seen.entry((event.project_id, actor)).or_insert_with(|| Seen {
                project_id: event.project_id,
                id: actor,
                identified: false,
                properties: None,
                first: event.ts,
                last: event.ts,
                first_day: day,
            });
            entry.identified |= event.user;
            entry.first = entry.first.min(event.ts);
            entry.last = entry.last.max(event.ts);
            entry.first_day = entry.first_day.min(day);
            if let Some(serde_json::Value::Object(traits)) = &event.traits {
                let mut merged = match entry.properties.take() {
                    Some(serde_json::Value::Object(map)) => map,
                    _ => serde_json::Map::new(),
                };
                merged.extend(traits.clone());
                entry.properties = Some(serde_json::Value::Object(merged));
            }
        }
        let key = session.key(event.project_id);
        lot.deltas.entry(key).or_default().add(event.ts, &event.name, &event.path);
        // L'événement n'est plus lu après : ses textes et ses propriétés passent sans copie.
        lot.events.push(EventRow {
            project_id: event.project_id,
            ts: event.ts,
            uuid: event.uuid.unwrap_or_else(ids::uuid_v7),
            name: std::mem::take(&mut event.name),
            actor_id: session.actor_id,
            distinct_id: event.distinct.take(),
            session_id: Some(session.id),
            host: std::mem::take(&mut event.host),
            path: std::mem::take(&mut event.path),
            props: with_title(event.props.take(), event.title.take()),
        });
    }

    // Visites créées : leurs compteurs sont ceux du lot. Les autres reçoivent leurs deltas.
    let mut created: Vec<NewSession> = lot.created.into_values().collect();
    for session in &mut created {
        if let Some(delta) = lot.deltas.remove(&(session.project_id, session.anchor_at, session.id)) {
            session.absorb(&delta);
        }
    }
    let created: Vec<&NewSession> = created.iter().collect();
    write::insert_sessions(&tx, &created).await?;
    let deltas: Vec<(SessionKey, SessionDelta)> = lot.deltas.into_iter().collect();
    write::apply_deltas(&tx, &deltas).await?;
    let written = lot.events.len();
    EventStore::default().persist(&tx, &PreparedBatch { events: lot.events }).await?;
    let seen: Vec<Seen> = lot.seen.into_values().collect();
    persons::upsert(&tx, &seen).await?;
    persons::link(&tx, &lot.links).await?;
    persons::add_overrides(&tx, &lot.overrides).await?;
    tx.commit().await?;
    Ok(Written { events: written, duplicates })
}

/// Visites ouvertes lues d'avance : pour chaque (projet, acteur) absent du cache, la visite la
/// plus récemment active dans la fenêtre de tous ses événements du lot, ou None s'il n'y en a pas.
type Open = HashMap<(i64, i64), Option<Session>>;

/// Lit en une requête les visites ouvertes de tous les candidats (acteur, empreintes) que le
/// cache ne couvre pas. La fenêtre d'un candidat englobe celle de chacun de ses événements :
/// une absence vaut pour tous, et la visite trouvée est celle que la recherche d'un événement
/// aurait trouvée chaque fois qu'elle l'accepte.
async fn open_sessions(
    tx: &Transaction<'_>,
    state: &State,
    batch: &[IngestEvent],
    actor_of: impl Fn(&IngestEvent) -> i64,
) -> Result<Open, AppError> {
    let mut windows: HashMap<(i64, i64), (DateTime<Utc>, DateTime<Utc>)> = HashMap::new();
    for event in batch {
        for candidate in [Some(actor_of(event)), event.fallbacks[0], event.fallbacks[1]].into_iter().flatten() {
            let key = (event.project_id, candidate);
            if state.sessions.get(&key).is_some_and(|s| s.accepts(event.ts)) {
                continue;
            }
            let window = windows.entry(key).or_insert((event.ts, event.ts));
            window.0 = window.0.min(event.ts);
            window.1 = window.1.max(event.ts);
        }
    }
    if windows.is_empty() {
        return Ok(Open::new());
    }
    let mut keys: Vec<write::ActorWindow> = windows.into_iter().collect();
    keys.sort();
    let found = write::find_open_sessions(tx, &keys, SESSION_MAX_HOURS, SESSION_GAP_MINUTES).await?;
    Ok(keys.into_iter().map(|(key, _)| (key, found.get(&key).copied().map(Session::from))).collect())
}

/// Visite de l'événement. Une visite anonyme retrouvée par un événement identifié (consentement
/// donné, connexion) devient celle de la personne : une surcharge limitée à cette visite lui
/// attribue les événements déjà écrits, qui ne sont jamais réécrits.
async fn resolve_session(
    tx: &Transaction<'_>,
    state: &mut State,
    open: &mut Open,
    lot: &mut Pending,
    event: &IngestEvent,
    actor: i64,
) -> Result<Session, AppError> {
    let project = event.project_id;
    let candidates = [Some(actor), event.fallbacks[0], event.fallbacks[1]];
    for candidate in candidates.into_iter().flatten() {
        let key = (project, candidate);
        let cached = state.sessions.get(&key).filter(|s| s.accepts(event.ts)).cloned();
        let found = match (cached, open.get(&key)) {
            (Some(session), _) => Some(session),
            (None, Some(None)) => None,
            (None, Some(Some(session))) if session.accepts(event.ts) => Some(session.clone()),
            // Rare : une visite plus ancienne que celle lue d'avance, ou un acteur dont la visite
            // vient d'être rattachée dans ce lot.
            (None, _) => {
                write::find_open_session(tx, project, candidate, event.ts, SESSION_MAX_HOURS, SESSION_GAP_MINUTES)
                    .await?
                    .map(Session::from)
            }
        };
        let Some(mut session) = found else { continue };
        session.last_at = session.last_at.max(event.ts);
        if event.identified && session.actor_id != actor {
            let session_key = session.key(project);
            match lot.created.get_mut(&session_key) {
                Some(created) => {
                    created.actor_id = actor;
                    created.identified = true;
                }
                None => write::adopt_session(tx, project, session.anchor_at, session.id, actor).await?,
            }
            lot.overrides.push(Override {
                project_id: project,
                old: session.actor_id,
                session_id: session.id,
                new: actor,
            });
            state.sessions.remove(&(project, session.actor_id));
            state.sessions.remove(&key);
            open.remove(&(project, session.actor_id));
            open.remove(&key);
            session.actor_id = actor;
        } else {
            state.sessions.insert(key, session.clone());
        }
        // Retrouvée sous une autre identité : la retrouver ensuite sous celle de l'événement.
        state.sessions.insert((project, actor), session.clone());
        return Ok(session);
    }

    let session =
        Session { id: ids::random_id(), actor_id: actor, anchor_at: event.ts, started_at: event.ts, last_at: event.ts };
    let acq = &event.acquisition;
    lot.created.insert(
        session.key(project),
        NewSession {
            project_id: project,
            anchor_at: session.anchor_at,
            id: session.id,
            actor_id: actor,
            identified: event.identified,
            started_at: event.ts,
            last_at: event.ts,
            pageviews: 0,
            actions: 0,
            events: 0,
            entry_host: event.host.clone(),
            entry_path: event.path.clone(),
            exit_path: event.path.clone(),
            exit_at: None,
            channel: acq.channel,
            referrer_host: acq.referrer_host.clone(),
            utm_source: acq.utm_source.clone(),
            utm_medium: acq.utm_medium.clone(),
            utm_campaign: acq.utm_campaign.clone(),
            device: event.agent.device,
            browser: event.agent.browser.to_string(),
            os: event.agent.os.to_string(),
            lang: event.lang.clone(),
            screen_w: event.screen_w,
            country: None,
        },
    );
    state.sessions.insert((project, actor), session.clone());
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_window() {
        let start: DateTime<Utc> = "2026-11-02T10:00:00Z".parse().unwrap();
        let s = Session {
            id: 1,
            actor_id: 1,
            anchor_at: start,
            started_at: start,
            last_at: start + chrono::Duration::minutes(10),
        };
        assert!(s.accepts(start + chrono::Duration::minutes(40)), "30 minutes après la dernière activité");
        assert!(!s.accepts(start + chrono::Duration::minutes(41)));
        assert!(!s.accepts(start - chrono::Duration::seconds(1)), "événement antérieur à la visite");
        let long = Session { last_at: start + chrono::Duration::hours(24), ..s };
        assert!(!long.accepts(start + chrono::Duration::hours(24) + chrono::Duration::minutes(5)), "durée maximale");
    }
}
