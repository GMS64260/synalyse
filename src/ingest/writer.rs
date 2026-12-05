//! Rédacteur : reçoit les événements par un canal et les écrit par lots, une transaction par
//! lot (architecture § 5.4) : identité, visites, puis `EventStore::persist`.
//!
//! Une visite regroupe les événements d'un même acteur tant que deux événements consécutifs
//! ne sont pas séparés de plus de trente minutes, sur 24 heures au plus. La recherche passe
//! par la base : plusieurs serveurs peuvent écrire pour le même projet, le cache en mémoire
//! n'est qu'un accélérateur. Les visites ouvertes des acteurs absents du cache sont lues en
//! une seule requête pour tout le lot.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use deadpool_postgres::{Pool, Transaction};
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot};

use super::IngestEvent;
use crate::error::AppError;
use crate::meta::persons::{self, Override, Seen};
use crate::store::pg::write;
use crate::store::{EventRow, EventStore, NewSession, PreparedBatch, SessionDelta, SessionKey, with_title};
use crate::{archive, db, ids, maint};

pub enum Msg {
    Event(Box<IngestEvent>),
    Import {
        project: i64,
        events: Vec<IngestEvent>,
        reply: oneshot::Sender<Result<usize, AppError>>,
        _slot: OwnedSemaphorePermit,
    },
}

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
    /// Mois dont les partitions existent.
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

pub async fn run(pool: Pool, owner: Pool, mut rx: mpsc::Receiver<Msg>) {
    let mut state = State::default();
    let mut pending = None;
    loop {
        let first = match pending.take() {
            Some(msg) => Some(msg),
            None => rx.recv().await,
        };
        let mut batch = match first {
            None => break,
            Some(Msg::Event(event)) => vec![*event],
            Some(Msg::Import { project, mut events, reply, _slot }) => {
                // Une visite détaillée peut avoir été purgée depuis le dernier import.
                // On relit la base pour les imports, sans réutiliser le cache du direct.
                let mut imported = State { months: std::mem::take(&mut state.months), ..State::default() };
                let result = write_batch(&pool, &owner, &mut imported, &mut events, Some(project)).await;
                state.months = imported.months;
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
                    Some(Msg::Event(event)) => batch.push(*event),
                    Some(import) => { pending = Some(import); break; },
                    None => break,
                },
                _ = &mut deadline => break,
            }
        }
        if let Err(error) = write_batch(&pool, &owner, &mut state, &mut batch, None).await {
            // Le cache peut contenir des visites qui n'ont pas été validées : on repart de la base.
            state.sessions.clear();
            tracing::error!(%error, events = batch.len(), "lot d'événements non écrit");
        }
    }
}

async fn write_batch(
    pool: &Pool,
    owner: &Pool,
    state: &mut State,
    batch: &mut [IngestEvent],
    imported_project: Option<i64>,
) -> Result<usize, AppError> {
    if batch.is_empty() {
        return Ok(0);
    }
    // Tri stable : à instant égal, l'ordre d'arrivée, que l'uuid v7 conserve.
    batch.sort_by_key(|e| e.ts);

    let missing: HashSet<NaiveDate> =
        batch.iter().map(|e| db::month_of(e.ts.date_naive())).filter(|m| !state.months.contains(m)).collect();
    if !missing.is_empty() {
        // Le mois suivant aussi : sa partition existe avant son premier événement.
        let mut maintenance = owner.get().await?;
        for month in missing {
            for month in [month, db::next_month(month)] {
                maint::ensure_partitions(&mut maintenance, month).await?;
            }
            state.months.insert(month);
        }
    }
    if state.sessions.len() > CACHE_MAX {
        state.sessions.clear();
    }

    let mut client = pool.get().await?;
    let tx = client.transaction().await?;
    let sealed = if let Some(project) = imported_project {
        let days: HashSet<_> = batch.iter().map(|e| e.ts.with_timezone(&e.tz).date_naive()).collect();
        archive::sealed_days(&tx, project, days.into_iter().collect()).await?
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
    for event in batch.iter_mut() {
        let day = event.ts.with_timezone(&event.tz).date_naive();
        if sealed.contains(&day) {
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
            uuid: ids::uuid_v7(),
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
    Ok(written)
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
