//! Rédacteur : reçoit les événements par deux files et les écrit par lots, une transaction par
//! lot (architecture § 5.4) : verrous, identité, visites, puis `EventStore::persist`.
//!
//! - **File du direct** (`/i`, `/matomo.php`) : bornée en octets (`admission::queue`, 16 Mio au
//!   palier S), pas en messages. Un envoi y entre en entier ou pas du tout : sans place, il est
//!   perdu, compté (`queue_full`) et reçoit 503. La place d'un événement est rendue quand son lot
//!   est écrit : le lot en cours d'écriture reste compté.
//! - **File d'import** (API) : une tâche à part, un appel à la fois, pour qu'un import de 5 000
//!   événements ne retarde pas la collecte. Après un import, la tâche du direct oublie les visites
//!   en cache du projet.
//! - **Transaction d'un lot** : `statement_timeout` de 5 s ; verrous consultatifs de toutes les
//!   identités du lot (visiteur, empreintes de repli), triés et pris en une seule instruction
//!   (§ 3.3) : deux lots, de deux serveurs ou des deux files, ne s'interbloquent pas et n'ouvrent
//!   pas deux visites pour la même personne. Ni `NOTIFY` ni DDL (P11) : un mois absent est demandé
//!   à la tâche « partitions » hors de la transaction.
//! - **Base arrêtée ou injoignable** ([`unreachable`]) : en direct, le lot attend qu'elle réponde de
//!   nouveau ([`await_database`]), puis il est réessayé ; les suivants attendent dans la file, qui
//!   perd et compte (`queue_full`) ce qui n'y tient plus. Un lot que la base coupe pendant son
//!   écriture [`OUTAGE_TRIES`] fois est perdu : il la fait peut-être tomber. Un import n'attend pas :
//!   son client rejoue.
//! - **Erreurs** ([`tries`], [`next_step`]) : une autre erreur passagère (interblocage,
//!   sérialisation, délai dépassé ou instruction annulée) donne un seul nouvel essai. Une tranche
//!   d'import qui dépasse encore le délai après lui est coupée en deux, une fois ; une moitié qui le
//!   dépasse encore fait répondre 503 à l'import, qui rejoue. Une erreur de données (classes SQLSTATE
//!   22, 23 et 54) fait couper le lot en deux, récursivement, jusqu'à isoler l'événement que la base
//!   refuse : il est écarté et compté (`data_error`), le reste du lot est écrit. Une autre erreur, ou
//!   une erreur passagère qui persiste en direct, perd la partie, comptée (`write_error`), et fait
//!   échouer un import.
//!
//! Il ne crée jamais de partition (§ 3.7) : un mois absent est demandé à la tâche « partitions ».
//! En direct, les événements de ce mois sont écartés et comptés (le retard est borné : la tâche
//! tient toujours le mois courant et le suivant) ; un import reçoit 503 et réessaie.
//!
//! Un import n'attend jamais un verrou d'import : si un autre import du même projet s'écrit, ou si
//! la conservation archive ce projet, il reçoit 503 et réessaie.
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

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use deadpool_postgres::{Pool, Transaction};
use tokio::sync::{mpsc, oneshot};
use tokio_postgres::error::SqlState;

use super::CanonicalEvent;
use crate::admission::{self, Reserved};
use crate::error::AppError;
use crate::jobs::retention::sealed_days;
use crate::meta::groups::{self, Group, Place};
use crate::meta::persons::{self, Change, Links, Override, Seen};
use crate::meta::{erasures, merges};
use crate::store::pg::{archive, partitions, write};
use crate::store::{EventRow, EventStore, NewSession, PreparedBatch, SessionDelta, SessionKey};
use crate::{db, ids, metrics};

/// Message de la file du direct.
pub enum Msg {
    /// Événement en direct, et sa place dans la file, rendue à la fin de l'écriture de son lot.
    Event(Box<CanonicalEvent>, Reserved),
    /// Un import a écrit dans ce projet : ses visites en cache ne font plus foi.
    Forget(i64),
}

/// Appel d'import en attente d'écriture.
struct Import {
    project: i64,
    events: Vec<CanonicalEvent>,
    reply: oneshot::Sender<Result<Written, AppError>>,
    /// Place de l'appel dans le budget d'admission, rendue après l'écriture.
    _held: Reserved,
}

/// Les deux files du rédacteur.
#[derive(Clone)]
pub struct Queues {
    live: mpsc::UnboundedSender<Msg>,
    imports: mpsc::Sender<Import>,
}

/// Lance les deux tâches d'écriture. Elles s'arrêtent quand toutes les `Queues` sont détruites,
/// après avoir écrit ce qui reste ; la tâche rendue se termine avec elles.
pub fn start(pool: Pool) -> (Queues, tokio::task::JoinHandle<()>) {
    let (live, inbox) = mpsc::unbounded_channel();
    let (imports, import_inbox) = mpsc::channel(1);
    let forget = live.downgrade();
    let live_task = tokio::spawn(run(pool.clone(), inbox));
    let import_task = tokio::spawn(run_imports(pool, import_inbox, forget));
    let both = tokio::spawn(async move {
        let _ = import_task.await;
        let _ = live_task.await;
    });
    (Queues { live, imports }, both)
}

fn stopped() -> AppError {
    AppError::Internal("rédacteur arrêté".into())
}

impl Queues {
    /// Met en file les événements d'un envoi en direct, tous ou aucun. Sans place, ils sont
    /// perdus et comptés, et l'envoi reçoit 503 : le navigateur ne rejoue pas, mais la perte
    /// est visible.
    pub fn send(&self, events: Vec<CanonicalEvent>) -> Result<(), AppError> {
        if events.is_empty() {
            return Ok(());
        }
        let sizes: Vec<usize> = events.iter().map(metrics::event_bytes).collect();
        let Some(mut held) = admission::queue().try_reserve(sizes.iter().sum()) else {
            metrics::lose(metrics::Loss::QueueFull, events.len() as u64);
            if let Some(skipped) = QUEUE_FULL_LOG.allow() {
                tracing::warn!(evenements = events.len(), autres = skipped, "file d'écriture pleine, envoi abandonné");
            }
            return Err(admission::full());
        };
        for (event, size) in events.into_iter().zip(sizes) {
            let part = held.split(size);
            self.live.send(Msg::Event(Box::new(event), part)).map_err(|_| stopped())?;
        }
        Ok(())
    }

    /// Écrit un appel d'import et attend son bilan. `held` : sa place dans le budget d'admission.
    pub async fn import(&self, project: i64, events: Vec<CanonicalEvent>, held: Reserved) -> Result<Written, AppError> {
        let (reply, done) = oneshot::channel();
        self.imports.send(Import { project, events, reply, _held: held }).await.map_err(|_| stopped())?;
        done.await.map_err(|_| stopped())?
    }
}

/// Bilan d'un lot écrit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Written {
    pub events: usize,
    /// Messages sur une personne ou ses groupes, pris en compte sans rien ajouter aux visites.
    pub told: usize,
    /// Événements d'import déjà présents (même uuid au même instant), non réécrits.
    pub duplicates: usize,
    /// Événements que la base refuse, isolés par la bissection et écartés.
    pub refused: usize,
}

impl Written {
    fn add(&mut self, other: Written) {
        self.events += other.events;
        self.told += other.told;
        self.duplicates += other.duplicates;
        self.refused += other.refused;
    }
}

/// Délai conseillé à un import qui vise un mois absent : la tâche « partitions » regarde les
/// demandes toutes les dix secondes.
const RETRY_AFTER_SECONDS: u64 = 15;
/// Délai conseillé à un import qui trouve son projet occupé (autre import, archivage d'une journée).
const BUSY_RETRY_SECONDS: u64 = 5;
/// Durée maximale d'une instruction dans la transaction d'un lot, attente des verrous comprise.
const STATEMENT_TIMEOUT: &str = "5s";
/// Événements d'un import écrits par transaction, au moins et au plus. Une tranche prend un verrou
/// d'identité par visiteur et par personne (le double de ses événements au pire), dans la table
/// des verrous de PostgreSQL, commune à tout le serveur. Une tranche par transaction plutôt qu'un
/// appel entier : moins de verrous tenus à la fois ; des tranches plus grandes : moins de coût
/// fixe par transaction (mesuré en release, 39 000 événements par seconde en tranches de 5 000
/// contre 16 000 en tranches de 1 000).
const IMPORT_TRANSACTION_MIN: usize = 1000;
const IMPORT_TRANSACTION_MAX: usize = 5000;
/// Événements d'une tranche par place de `max_locks_per_transaction`. Avec 30 connexions, la table
/// tient environ 80 fois ce réglage (mesuré : 5 600 verrous pour 64, 20 300 pour 256). Une tranche
/// en prend au plus 40 fois, un lot en direct 2 000 au plus (500 événements, quatre identités
/// chacun) : 1 280 événements avec la valeur par défaut (64), 5 000 avec `deploy/petit` (256),
/// soit un appel entier par transaction.
const IMPORT_EVENTS_PER_LOCK_SLOT: usize = 20;

/// Taille des tranches d'un import, d'après `max_locks_per_transaction` ; le minimum si la base ne
/// répond pas (l'écriture dira pourquoi).
async fn import_transaction_size(pool: &Pool) -> usize {
    let locks = match pool.get().await {
        Ok(client) => client
            .query_one("SELECT current_setting('max_locks_per_transaction')::int", &[])
            .await
            .ok()
            .map(|row| row.get::<_, i32>(0)),
        Err(_) => None,
    };
    tranche_size(locks)
}

fn tranche_size(max_locks_per_transaction: Option<i32>) -> usize {
    max_locks_per_transaction.map_or(IMPORT_TRANSACTION_MIN, |locks| {
        (usize::try_from(locks).unwrap_or(0) * IMPORT_EVENTS_PER_LOCK_SLOT)
            .clamp(IMPORT_TRANSACTION_MIN, IMPORT_TRANSACTION_MAX)
    })
}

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
    /// Clés du cache écrites par la tentative en cours : elles décrivent des visites que la base
    /// n'a peut-être pas reçues, et sont oubliées si la tentative échoue.
    touched: Vec<(i64, i64)>,
}

impl State {
    fn remember(&mut self, key: (i64, i64), session: Session) {
        self.sessions.insert(key, session);
        self.touched.push(key);
    }

    /// Une tentative a échoué : ses visites sont relues en base à la suivante. Le reste du cache
    /// est gardé (un lot refusé ne fait pas relire les visites de tous les autres).
    fn forget_attempt(&mut self) {
        for key in std::mem::take(&mut self.touched) {
            self.sessions.remove(&key);
        }
    }
}

/// Ce que le lot en cours prépare avant de l'écrire.
#[derive(Default)]
struct Pending<'a> {
    /// Visites créées par le lot, écrites d'un bloc avec leurs compteurs.
    created: HashMap<SessionKey, NewSession>,
    deltas: HashMap<SessionKey, SessionDelta>,
    seen: HashMap<(i64, i64), Seen>,
    links: Vec<(i64, String, i64)>,
    overrides: Vec<Override>,
    /// Fiches de groupes, par projet et par numéro.
    groups: BTreeMap<(i64, i64), groups::Seen>,
    events: Vec<EventRow<'a>>,
}

async fn run(pool: Pool, mut rx: mpsc::UnboundedReceiver<Msg>) {
    let mut state = State::default();
    loop {
        // Les places des événements suivent le lot jusqu'à la fin de son écriture : un lot qui
        // attend une base lente reste compté.
        let mut held = Vec::new();
        let mut batch = Vec::new();
        match rx.recv().await {
            None => break,
            Some(Msg::Event(event, place)) => {
                held.push(place);
                batch.push(*event);
            }
            Some(Msg::Forget(project)) => {
                state.sessions.retain(|(id, _), _| *id != project);
                continue;
            }
        }
        let deadline = tokio::time::sleep(BATCH_WAIT);
        tokio::pin!(deadline);
        while batch.len() < BATCH_MAX {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(Msg::Event(event, place)) => {
                        held.push(place);
                        batch.push(*event);
                    }
                    Some(Msg::Forget(project)) => state.sessions.retain(|(id, _), _| *id != project),
                    None => break,
                },
                _ = &mut deadline => break,
            }
        }
        let size = batch.len();
        // Les événements écrits sont comptés partie par partie, par `write_resilient`. Seule la
        // recherche des partitions, avant toute écriture, échoue ici (base joignable, mais en erreur).
        if let Err(error) = write_resilient(&pool, &mut state, batch, None).await {
            metrics::lose(metrics::Loss::WriteError, size as u64);
            tracing::error!(%error, evenements = size, "lot d'événements non écrit");
        }
        drop(held);
    }
}

async fn run_imports(pool: Pool, mut rx: mpsc::Receiver<Import>, forget: mpsc::WeakUnboundedSender<Msg>) {
    while let Some(Import { project, events, reply, _held }) = rx.recv().await {
        // Une visite détaillée peut avoir été purgée depuis le dernier import : on relit la base,
        // sans cache.
        let result = write_resilient(&pool, &mut State::default(), events, Some(project)).await;
        if let Some(live) = forget.upgrade() {
            let _ = live.send(Msg::Forget(project));
        }
        let _ = reply.send(result);
    }
}

/// Nature d'une erreur d'écriture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    /// Interblocage, sérialisation, connexion perdue, base qui redémarre, instruction trop
    /// longue (attente d'un verrou tenu par l'autre file ou un autre serveur) ou annulée : [`tries`]
    /// dit combien d'essais. Ce qui suit le dernier dépend de [`next_step`].
    Transient,
    /// La base refuse une valeur du lot : bissection jusqu'à l'événement fautif, écarté.
    Data,
    /// Table des verrous pleine : la partie est coupée en deux (moins de verrous) ; un événement
    /// seul qui échoue encore est perdu comme sur une autre erreur, pas compté comme refusé.
    Capacity,
    /// Autre : la partie est perdue (direct) ou l'appel échoue (import).
    Other,
}

/// La base est arrêtée, redémarre ou ne se laisse pas joindre : ce n'est pas l'affaire du lot, et rien
/// ne s'écrira avant son retour. Sans code SQLSTATE, la connexion est perdue, refusée ou fermée.
fn unreachable(error: &AppError) -> bool {
    match error {
        AppError::Database { state: Some(state), .. } => {
            *state == SqlState::ADMIN_SHUTDOWN
                || *state == SqlState::CRASH_SHUTDOWN
                || *state == SqlState::CANNOT_CONNECT_NOW
                || state.code().starts_with("08")
        }
        AppError::Database { state: None, .. } => true,
        _ => false,
    }
}

fn failure(error: &AppError) -> Failure {
    if unreachable(error) {
        return Failure::Transient;
    }
    match error {
        // Des personnes du lot changent sans cesse : la moitié d'un lot en porte moitié moins.
        AppError::Moved => Failure::Capacity,
        AppError::Database { state: Some(state), .. } => {
            let code = state.code();
            if *state == SqlState::T_R_DEADLOCK_DETECTED
                || *state == SqlState::T_R_SERIALIZATION_FAILURE
                || *state == SqlState::QUERY_CANCELED
            {
                Failure::Transient
            } else if *state == SqlState::OUT_OF_MEMORY {
                Failure::Capacity
            } else if ["22", "23", "54"].iter().any(|class| code.starts_with(class)) {
                Failure::Data
            } else {
                Failure::Other
            }
        }
        _ => Failure::Other,
    }
}

/// Essais au plus d'une partie du direct que la base coupe pendant qu'elle s'écrit. Un redémarrage
/// en coûte un ; un lot qui la ferait tomber à chaque fois ne la fait pas tomber sans fin.
const OUTAGE_TRIES: u8 = 5;
/// Pause entre deux essais de joindre une base arrêtée.
const OUTAGE_PAUSE: Duration = Duration::from_secs(1);

/// Essais au plus d'une partie dont une personne change pendant qu'elle prend ses verrous. Rien n'est écrit à ce stade :
/// recommencer ne coûte que des lectures.
const MOVED_TRIES: u8 = 20;
/// Pause avant de recommencer, un peu plus longue à chaque fois.
const MOVED_PAUSE: Duration = Duration::from_millis(5);

/// Essais au plus d'une partie en échec sur `error`, le premier compris.
fn tries(error: &AppError, import: bool) -> u8 {
    match failure(error) {
        _ if matches!(error, AppError::Moved) => MOVED_TRIES,
        Failure::Transient if !import && unreachable(error) => OUTAGE_TRIES,
        Failure::Transient => 2,
        _ => 1,
    }
}

/// Instruction interrompue par `statement_timeout` (ou annulée).
fn timed_out(error: &AppError) -> bool {
    matches!(error, AppError::Database { state: Some(state), .. } if *state == SqlState::QUERY_CANCELED)
}

/// Coupes au plus par appel de `write_resilient`, pour les erreurs de données et de capacité : un
/// lot que la base refuse en bloc (des événements fautifs partout) ne coûte pas 2N transactions ;
/// au-delà, une partie refusée est écartée entière, et comptée.
const MAX_SPLITS: usize = 32;

/// Coupes sur délai dépassé au plus par tranche d'import, hors de [`MAX_SPLITS`]. Une seule : la
/// moitié d'une tranche de 5 000 événements lourds tient dans le délai même sous charge dans une
/// base de 3 M d'événements (étape 5a-4c). Si elle le dépasse encore, la base est lente pour tout
/// le monde : couper davantage ne ferait qu'allonger l'attente (10 s par partie, nouvel essai
/// compris) avant le même échec.
const MAX_TIMEOUT_SPLITS: u8 = 1;

/// Suite donnée à une partie qui échoue encore, nouvel essai compris s'il y en a eu un.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    /// Coupée en deux, chaque moitié écrite à son tour.
    Split,
    /// Écartée et comptée comme refusée (événement fautif isolé, ou coupes épuisées).
    Refuse,
    /// Perdue et comptée (direct).
    Lose,
    /// L'appel d'import échoue ; les parties déjà écrites le restent.
    Fail,
}

/// Décision pour une partie de `len` événements en échec. `late` : le délai d'instruction est
/// encore dépassé ([`timed_out`]) ; `timeout_splits` : coupes sur délai déjà subies par cette
/// partie ; `splits` : coupes de données ou de capacité déjà faites dans l'appel.
///
/// Le délai ne fait couper qu'à l'import : un lot du direct (500 événements au plus) tient dans le
/// délai quand la base va bien, et la tâche unique du direct ne doit pas attendre davantage.
fn next_step(kind: Failure, late: bool, import: bool, len: usize, timeout_splits: u8, splits: usize) -> Next {
    match kind {
        Failure::Data | Failure::Capacity if len > 1 && splits < MAX_SPLITS => Next::Split,
        Failure::Data => Next::Refuse,
        Failure::Transient if late && import && len > 1 && timeout_splits < MAX_TIMEOUT_SPLITS => Next::Split,
        _ if import => Next::Fail,
        _ => Next::Lose,
    }
}

/// Écrit un lot : une erreur passagère donne un nouvel essai ([`write_part`]), puis la suite de
/// [`next_step`] : une erreur de données ou de capacité fait couper le lot en deux jusqu'à isoler les
/// événements refusés, un délai encore dépassé coupe une tranche d'import une fois. Une autre erreur
/// perd la partie en cours en direct (comptée), ou interrompt un import : les parties déjà écrites le
/// restent (un import rejoué les compte comme doublons). Un import interrompu par le délai reçoit
/// 503 et `Retry-After`. En direct, une base injoignable est attendue.
async fn write_resilient(
    pool: &Pool,
    state: &mut State,
    mut batch: Vec<CanonicalEvent>,
    imported_project: Option<i64>,
) -> Result<Written, AppError> {
    // Tri stable : à instant égal, l'ordre d'arrivée, que l'uuid v7 conserve. L'uuid est tiré une
    // fois : un nouvel essai écrit le même événement.
    batch.sort_by_key(|e| e.ts);
    for event in &mut batch {
        event.uuid.get_or_insert_with(ids::uuid_v7);
    }
    if imported_project.is_none() {
        // Rien n'est encore écrit : la recherche se reprend telle quelle au retour de la base.
        while let Err(error) = drop_missing_months(pool, state, &mut batch).await {
            if !unreachable(&error) {
                return Err(error);
            }
            pause(&error).await;
        }
    }
    unite_logins(pool, &batch).await;
    let mut total = Written::default();
    // Parties à écrire, la prochaine en dernier : l'ordre chronologique est gardé. Un import s'écrit
    // par tranches (`import_transaction_size`) : ses verrous d'identité restent en nombre borné et
    // ne sont tenus que le temps d'une partie. Un lot en direct (500 événements au plus) n'est pas
    // coupé.
    let tranche = match imported_project {
        Some(_) => import_transaction_size(pool).await,
        None => usize::MAX,
    };
    // Tranches égales : 5 000 événements en tranches de 4 096 au plus font deux tranches de 2 500.
    let tranche = batch.len().div_ceil(batch.len().div_ceil(tranche).max(1)).max(1);
    // Chaque partie porte ses coupes sur délai (`MAX_TIMEOUT_SPLITS`).
    let mut parts: Vec<(Vec<CanonicalEvent>, u8)> = Vec::new();
    while batch.len() > tranche {
        let rest = batch.split_off(tranche);
        parts.push((std::mem::replace(&mut batch, rest), 0));
    }
    parts.push((batch, 0));
    parts.reverse();
    let mut splits = 0;
    while let Some((part, timeout_splits)) = parts.pop() {
        let error = match write_part(pool, state, &part, imported_project).await {
            Ok(written) => {
                metrics::written(written.events as u64, imported_project.is_some());
                total.add(written);
                continue;
            }
            Err(error) => error,
        };
        let kind = failure(&error);
        // Délai encore dépassé après le nouvel essai : le travail de la partie plutôt qu'une attente
        // de verrou. Le délai borne chaque instruction ; sous la charge de référence, dans une base
        // de 3 M d'événements, une transaction de 1 000 événements lourds prend de 0,5 à 1,2 s
        // (étape 5a-4c) : l'instruction la plus lourde d'une tranche de 5 000 peut approcher 5 s.
        let late = timed_out(&error);
        match next_step(kind, late, imported_project.is_some(), part.len(), timeout_splits, splits) {
            Next::Split => {
                let timeout_splits = if kind == Failure::Transient {
                    timeout_splits + 1
                } else {
                    splits += 1;
                    timeout_splits
                };
                let mut first = part;
                let second = first.split_off(first.len() / 2);
                parts.push((second, timeout_splits));
                parts.push((first, timeout_splits));
            }
            Next::Refuse => {
                // Événement fautif isolé, ou coupes épuisées : la partie est écartée. En direct, une
                // perte ; à l'import, un refus que la réponse annonce au client.
                if imported_project.is_some() {
                    metrics::reject(metrics::Rejection::Import, part.len() as u64);
                } else {
                    metrics::lose(metrics::Loss::DataError, part.len() as u64);
                }
                if let Some(skipped) = REFUSED_LOG.allow() {
                    tracing::warn!(%error, evenements = part.len(), autres = skipped, "événements refusés par la base, écartés");
                }
                total.refused += part.len();
            }
            // Un import échoue (le client rejoue, les parties écrites comptent comme doublons).
            // Un délai qui persiste tient à la base, lente pour l'instant, pas à l'appel : 503.
            Next::Fail if late => {
                tracing::warn!(%error, evenements = part.len(), "import interrompu : délai encore dépassé après une coupe");
                return Err(AppError::Unavailable {
                    message: "L'écriture est trop lente pour l'instant : réessayez.".into(),
                    retry_after: BUSY_RETRY_SECONDS,
                });
            }
            Next::Fail => return Err(error),
            // En direct, la partie est perdue et comptée, la suite est écrite.
            Next::Lose => {
                metrics::lose(metrics::Loss::WriteError, part.len() as u64);
                tracing::error!(%error, evenements = part.len(), "lot d'événements non écrit");
            }
        }
    }
    Ok(total)
}

/// Essais au plus d'une réunion de personnes qu'une erreur passagère interrompt.
const LOGIN_TRIES: u8 = 3;

/// Visiteurs reconnus qui se connectent dans ce lot : leur fiche d'avant rejoint celle de l'utilisateur avant que rien ne
/// s'écrive, et leur visite continue. Une réunion qui échoue laisse deux fiches, que l'écran sait réunir : le lot, lui,
/// s'écrit.
async fn unite_logins(pool: &Pool, batch: &[CanonicalEvent]) {
    let mut logins: Vec<merges::Login> = Vec::new();
    for event in batch {
        let (Some(before), Some(user)) = (&event.before, &event.distinct) else { continue };
        let known = logins
            .iter_mut()
            .find(|login| login.project_id == event.project_id && login.before == **before && login.user == *user);
        match known {
            Some(login) => login.at = login.at.max(event.ts),
            None => logins.push(merges::Login {
                project_id: event.project_id,
                before: before.to_string(),
                user: user.clone(),
                at: event.ts,
            }),
        }
    }
    for login in &logins {
        let mut done = 0;
        while let Err(error) = merges::login(pool, login).await {
            if unreachable(&error) {
                pause(&error).await;
                continue;
            }
            done += 1;
            if matches!(error, AppError::Moved) && done < MOVED_TRIES {
                tokio::time::sleep(MOVED_PAUSE * u32::from(done)).await;
                continue;
            }
            if done >= LOGIN_TRIES || failure(&error) != Failure::Transient {
                tracing::warn!(%error, projet = login.project_id, "fiches non réunies à la connexion d'un utilisateur");
                break;
            }
        }
    }
}

/// Écrit une partie, nouveaux essais compris ([`tries`]). En échec, les visites que la partie avait
/// mises en cache sont oubliées.
async fn write_part(
    pool: &Pool,
    state: &mut State,
    part: &[CanonicalEvent],
    imported_project: Option<i64>,
) -> Result<Written, AppError> {
    let import = imported_project.is_some();
    // Une personne qui change et une panne passagère se comptent à part : l'une n'use pas les essais de l'autre.
    let (mut done, mut moved) = (0, 0);
    loop {
        state.touched.clear();
        let error = match timed_write(pool, state, part, imported_project).await {
            Ok(written) => return Ok(written),
            Err(error) => error,
        };
        state.forget_attempt();
        let count = if matches!(error, AppError::Moved) { &mut moved } else { &mut done };
        *count += 1;
        if *count >= tries(&error, import) {
            return Err(error);
        }
        metrics::retried();
        if matches!(error, AppError::Moved) {
            tokio::time::sleep(MOVED_PAUSE * u32::from(moved)).await;
            continue;
        }
        tracing::warn!(%error, evenements = part.len(), "lot interrompu par une erreur passagère : nouvel essai");
        // En direct, une validation à l'issue inconnue (connexion perdue pendant le COMMIT) a pu
        // passer : la partie est alors en base, entière. Un import le voit seul, ses événements déjà
        // présents comptant comme doublons.
        if !import && await_database(pool, part).await {
            tracing::warn!(evenements = part.len(), "lot validé malgré l'erreur passagère");
            let told = part.iter().filter(|event| event.silent).count();
            return Ok(Written { events: part.len() - told, told, ..Written::default() });
        }
    }
}

/// `write_batch`, sa durée comptée.
async fn timed_write(
    pool: &Pool,
    state: &mut State,
    part: &[CanonicalEvent],
    imported_project: Option<i64>,
) -> Result<Written, AppError> {
    let started = std::time::Instant::now();
    let result = write_batch(pool, state, part, imported_project).await;
    metrics::write_time(started.elapsed(), imported_project.is_some());
    result
}

/// Journaux que des envois forgés pourraient multiplier : une ligne par intervalle au plus.
static REFUSED_LOG: metrics::Throttle = metrics::Throttle::new();
static QUEUE_FULL_LOG: metrics::Throttle = metrics::Throttle::new();
static OUTAGE_LOG: metrics::Throttle = metrics::Throttle::new();

/// Attend que la base réponde (tout de suite si elle est joignable), et dit si la partie y est déjà.
async fn await_database(pool: &Pool, part: &[CanonicalEvent]) -> bool {
    let started = std::time::Instant::now();
    let mut waited = false;
    loop {
        match committed(pool, part).await {
            Err(error) if unreachable(&error) => {
                waited = true;
                pause(&error).await;
            }
            result => {
                if waited {
                    tracing::info!(
                        secondes = started.elapsed().as_secs(),
                        octets_en_file = admission::queue().used(),
                        "la base répond de nouveau, l'écriture reprend"
                    );
                }
                // Base joignable mais en erreur : le nouvel essai tranchera.
                return result.unwrap_or(false);
            }
        }
    }
}

/// Base injoignable : le journal le dit, une fois par minute au plus, avant l'essai suivant.
async fn pause(error: &AppError) {
    if let Some(skipped) = OUTAGE_LOG.allow() {
        tracing::warn!(
            %error,
            octets_en_file = admission::queue().used(),
            autres = skipped,
            "base injoignable : les événements attendent dans la file"
        );
    }
    tokio::time::sleep(OUTAGE_PAUSE).await;
}

/// Vrai si la partie est déjà en base : ses événements sont écrits ensemble ou pas du tout, le
/// premier suffit.
async fn committed(pool: &Pool, part: &[CanonicalEvent]) -> Result<bool, AppError> {
    let written = part.iter().find(|e| !e.silent);
    let Some((first, uuid)) = written.and_then(|e| Some((e, e.uuid?))) else { return Ok(false) };
    write::event_present(&**pool.get().await?, first.project_id, first.ts, uuid).await
}

/// Réglage d'essai des tests du rédacteur (`SYNALYSE_TEST_POISON_PATH`, binaire de développement
/// seulement).
#[cfg(debug_assertions)]
fn poison_path() -> Option<&'static str> {
    static POISON: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    POISON.get_or_init(|| std::env::var("SYNALYSE_TEST_POISON_PATH").ok().filter(|v| !v.is_empty())).as_deref()
}

/// Un événement du chemin d'essai reçoit à l'écriture un hôte que la base refuse, comme le ferait
/// une valeur que la normalisation aurait laissé passer.
fn poisoned(path: &str) -> bool {
    #[cfg(debug_assertions)]
    {
        poison_path() == Some(path)
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = path;
        false
    }
}

/// Un lot qui porte un événement du chemin d'essai suivi de « -passager » échoue une fois par
/// événement, juste avant sa validation, sur une erreur de sérialisation (40001) : le nouvel
/// essai doit l'écrire, une fois.
fn transient_trial(batch: &[CanonicalEvent]) -> Result<(), AppError> {
    #[cfg(debug_assertions)]
    if let Some(poison) = poison_path() {
        static FAILED: std::sync::Mutex<Vec<ids::Uuid>> = std::sync::Mutex::new(Vec::new());
        let path = format!("{poison}-passager");
        let mut failed = FAILED.lock().expect("verrou");
        for event in batch.iter().filter(|e| e.path == path) {
            if let Some(uuid) = event.uuid
                && !failed.contains(&uuid)
            {
                failed.push(uuid);
                return Err(AppError::Database {
                    message: "échec passager simulé".into(),
                    state: Some(SqlState::T_R_SERIALIZATION_FAILURE),
                });
            }
        }
    }
    let _ = batch;
    Ok(())
}

/// Clés des verrous consultatifs d'un lot : toutes les identités sous lesquelles il peut trouver,
/// ouvrir ou rattacher une visite ou une fiche (visiteur, empreintes de repli, personnes déjà
/// connues de ses identifiants). Triées et sans doublon, pour être prises en une seule passe.
fn lock_keys(batch: &[CanonicalEvent], known: &Links) -> Vec<i64> {
    let mut keys: Vec<i64> = batch
        .iter()
        .flat_map(|e| {
            [Some(e.visitor), e.fallbacks[0], e.fallbacks[1]]
                .into_iter()
                .flatten()
                .map(|actor| persons::lock_key(e.project_id, actor))
        })
        .chain(known.iter().map(|((project, _), link)| persons::lock_key(*project, link.person)))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// Direct : écarte les événements des mois sans partition, comptés une fois, et demande ces mois
/// à la tâche « partitions ». Hors de toute transaction (P11).
async fn drop_missing_months(pool: &Pool, state: &mut State, batch: &mut Vec<CanonicalEvent>) -> Result<(), AppError> {
    let mut months: Vec<NaiveDate> = batch.iter().map(|e| db::month_of(e.ts.date_naive())).collect();
    months.sort_unstable();
    months.dedup();
    let unknown: Vec<NaiveDate> = months.iter().copied().filter(|m| !state.months.contains(m)).collect();
    if unknown.is_empty() {
        return Ok(());
    }
    let client = pool.get().await?;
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
    }
    Ok(())
}

/// Écrit un lot trié, dont chaque événement a son uuid, en une transaction.
async fn write_batch(
    pool: &Pool,
    state: &mut State,
    batch: &[CanonicalEvent],
    imported_project: Option<i64>,
) -> Result<Written, AppError> {
    if batch.is_empty() {
        return Ok(Written::default());
    }
    let mut client = pool.get().await?;
    if state.sessions.len() > CACHE_MAX {
        state.sessions.clear();
    }

    // Import : journées archivées lues d'abord, sans verrou ; leurs événements ne demandent aucun
    // mois. Elles sont relues sous verrou dans la transaction.
    let mut months = Vec::new();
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
    // Une instruction bloquée (verrou, base saturée) n'immobilise pas le rédacteur.
    tx.batch_execute(&format!("SET LOCAL statement_timeout = '{STATEMENT_TIMEOUT}'")).await?;
    let mut skipped = vec![false; batch.len()];
    let mut duplicates = 0;
    if let Some(project) = imported_project
        && !write::try_lock_import(&tx, project).await?
    {
        return Err(AppError::Unavailable {
            message: "Un autre import de ce projet est en cours d'écriture : réessayez.".into(),
            retry_after: BUSY_RETRY_SECONDS,
        });
    }
    // Identité : une seule lecture des correspondances pour tout le lot, avant les verrous : la
    // personne d'un identifiant n'est pas toujours son visiteur (fiches reprises par la migration
    // 0009), et deux files qui l'atteignent par deux visiteurs différents se verrouillent ainsi
    // l'une l'autre.
    let mut keys: Vec<(i64, String)> =
        batch.iter().filter_map(|e| e.distinct.as_ref().map(|d| (e.project_id, d.clone()))).collect();
    keys.sort();
    keys.dedup();
    let known = locked_links(&tx, batch, &keys).await?;
    let sealed = if let Some(project) = imported_project {
        let busy = |message: &str| AppError::Unavailable { message: message.into(), retry_after: BUSY_RETRY_SECONDS };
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
            batch.iter().map(|e| (e.ts, e.uuid.unwrap_or_else(ids::uuid_v7))).collect();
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

    for (skipped, event) in skipped.iter_mut().zip(batch) {
        *skipped |= sealed.contains(&event.ts.with_timezone(&event.tz).date_naive());
    }
    let mut lot = Pending::default();
    let (people, erased) = open_people(&tx, batch, &skipped, known, &mut lot).await?;
    let actor_of = |event: &CanonicalEvent| {
        let person = event.distinct.as_ref().and_then(|distinct| people.get(&(event.project_id, distinct.clone())));
        person.copied().unwrap_or(event.visitor)
    };
    let mut open = open_sessions(&tx, state, batch, actor_of).await?;
    let kept = |i: usize| !skipped[i] && !erased.contains(&i);
    let places = group_places(&tx, batch, kept).await?;
    let (mut placeless, mut told) = (0, 0);

    for (i, event) in batch.iter().enumerate() {
        if !kept(i) {
            continue;
        }
        let day = event.ts.with_timezone(&event.tz).date_naive();
        let actor = actor_of(event);
        if event.distinct.is_some() {
            let entry = lot.seen.entry((event.project_id, actor)).or_insert_with(|| Seen {
                project_id: event.project_id,
                id: actor,
                identified: false,
                change: Change::default(),
                first: event.ts,
                last: event.ts,
                first_day: None,
            });
            entry.identified |= event.user;
            entry.absorb(event.ts, (!event.silent).then_some(day));
            if let Some(change) = &event.change {
                entry.change.then((**change).clone());
            }
        }
        let groups = lot.join(event, &places);
        placeless += event.groups.len() - groups.iter().flatten().count();
        // Un message sur la personne ou ses groupes n'est ni une visite ni un événement.
        if event.silent {
            told += 1;
            continue;
        }
        let session = resolve_session(&tx, state, &mut open, &mut lot, event, actor).await?;
        let key = session.key(event.project_id);
        lot.deltas.entry(key).or_default().add(event.ts, &event.name, &event.path);
        // Empruntés au lot : un lot refusé se réécrit, en entier ou par moitiés, sans copie.
        lot.events.push(EventRow {
            project_id: event.project_id,
            ts: event.ts,
            uuid: event.uuid.unwrap_or_else(ids::uuid_v7),
            name: Cow::Borrowed(&event.name),
            actor_id: session.actor_id,
            distinct_id: event.distinct.as_deref().map(Cow::Borrowed),
            session_id: Some(session.id),
            host: if poisoned(&event.path) { Cow::Borrowed("\0") } else { Cow::Borrowed(&event.host) },
            path: Cow::Borrowed(&event.path),
            groups,
            props: event.props.as_ref().map(Cow::Borrowed),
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
    groups::upsert(&tx, &lot.groups).await?;
    transient_trial(batch)?;
    tx.commit().await?;
    metrics::reject(metrics::Rejection::Erased, erased.len() as u64);
    metrics::reject(metrics::Rejection::Group, placeless as u64);
    Ok(Written { events: written, told, duplicates, refused: erased.len() })
}

impl Pending<'_> {
    /// Numéros des groupes d'un événement, à la place de leur type, une fois leurs fiches complétées. Un groupe dont le type
    /// n'a pas de place n'y est pas.
    fn join(&mut self, event: &CanonicalEvent, places: &groups::Places) -> [Option<i64>; groups::TYPES] {
        let mut numbers = [None; groups::TYPES];
        let place = |group: &Group| places.get(&(event.project_id, group.kind.clone())).copied();
        for group in event.groups.iter() {
            let Some(place) = place(group) else { continue };
            numbers[place.rank] = Some(group.number(event.project_id, place));
            self.group(event, group, place);
        }
        for (group, traits) in event.group_traits.as_deref().into_iter().flatten() {
            let Some(place) = place(group) else { continue };
            self.group(event, group, place).change.then(Change { set: traits.clone(), ..Change::default() });
        }
        numbers
    }

    fn group(&mut self, event: &CanonicalEvent, group: &Group, place: Place) -> &mut groups::Seen {
        let id = (event.project_id, group.number(event.project_id, place));
        let seen = self.groups.entry(id).or_insert_with(|| groups::Seen {
            place: place.rank,
            key: group.key.clone(),
            change: Change::default(),
            first: None,
            last: event.ts,
        });
        seen.last = seen.last.max(event.ts);
        // Un message sur lui n'est pas une première fois.
        if !event.silent {
            seen.first = Some(seen.first.map_or(event.ts, |first| first.min(event.ts)));
        }
        seen
    }
}

/// Places des types de groupes que nomment les événements gardés d'un lot.
async fn group_places(
    tx: &Transaction<'_>,
    batch: &[CanonicalEvent],
    kept: impl Fn(usize) -> bool,
) -> Result<groups::Places, AppError> {
    let events = batch.iter().enumerate().filter(|(rank, event)| !event.groups.is_empty() && kept(*rank));
    let mut wanted: Vec<(i64, &str)> = events
        .flat_map(|(_, event)| event.groups.iter().map(|group| (event.project_id, group.kind.as_str())))
        .collect();
    if wanted.is_empty() {
        return Ok(groups::Places::new());
    }
    wanted.sort_unstable();
    wanted.dedup();
    groups::places(tx, &wanted).await
}

/// Fois où un lot suit, sans rendre ses verrous, une personne réunie à une autre pendant qu'il les attendait.
const FOLLOWED: usize = 8;

/// Prend les verrous des identités du lot, triés, en une passe (§ 3.3), et rend les personnes de ses identifiants, relues
/// sous ces verrous : une personne réunie à une autre ou effacée pendant l'attente ne reçoit plus rien.
async fn locked_links(
    tx: &Transaction<'_>,
    batch: &[CanonicalEvent],
    keys: &[(i64, String)],
) -> Result<Links, AppError> {
    let mut known = persons::resolve(tx, keys).await?;
    let mut held = lock_keys(batch, &known);
    write::lock_actors(tx, &held).await?;
    for _ in 0..FOLLOWED {
        let now = persons::resolve(tx, keys).await?;
        if now == known {
            return Ok(known);
        }
        let more: Vec<i64> = lock_keys(&[], &now).into_iter().filter(|key| held.binary_search(key).is_err()).collect();
        if !write::try_lock_actors(tx, &more).await? {
            break;
        }
        held.extend(more);
        held.sort_unstable();
        known = now;
    }
    Err(AppError::Moved)
}

/// Un événement du lot, dont l'auteur a une fiche ou va en avoir une.
struct Named {
    rank: usize,
    /// Projet et identifiant distinct.
    key: (i64, String),
    /// Projet et [`persons::author`].
    author: (i64, i64),
}

/// Personne de chaque identifiant du lot, ouverte s'il n'en a pas, et rangs des événements d'une personne effacée, faits
/// avant sa demande : ils ne s'écrivent pas.
///
/// Une personne s'ouvre sous le numéro que donne son identifiant, sauf s'il est à une autre ([`persons::taken`]).
async fn open_people(
    tx: &Transaction<'_>,
    batch: &[CanonicalEvent],
    skipped: &[bool],
    links: Links,
    lot: &mut Pending<'_>,
) -> Result<(HashMap<(i64, String), i64>, HashSet<usize>), AppError> {
    let named = batch.iter().enumerate().filter(|(rank, _)| !skipped[*rank]);
    let named: Vec<Named> = named
        .filter_map(|(rank, event)| {
            let distinct = event.distinct.as_ref()?;
            let author = (event.project_id, persons::author(event.project_id, distinct, event.user));
            Some(Named { rank, key: (event.project_id, distinct.clone()), author })
        })
        .collect();
    let mut authors: Vec<(i64, i64)> = named.iter().map(|one| one.author).collect();
    authors.sort_unstable();
    authors.dedup();
    let asked = erasures::pending(tx, &authors).await?;
    let late = |one: &Named| asked.get(&one.author).is_some_and(|asked| batch[one.rank].ts <= *asked);
    // L'identifiant d'un consentement ne vaut pas pour l'utilisateur qui s'écrit pareil.
    let apart = |one: &Named| batch[one.rank].user && links.get(&one.key).is_some_and(|link| link.joined);
    let number = |one: &Named| (one.key.0, batch[one.rank].visitor);
    let opening = named.iter().filter(|one| !late(one) && (!links.contains_key(&one.key) || apart(one)));
    let mut numbers: Vec<(i64, i64)> = opening.map(number).collect();
    numbers.sort_unstable();
    numbers.dedup();
    let taken = persons::taken(&**tx, &numbers).await?;

    let mut refused = HashSet::new();
    let mut opened = Vec::new();
    let mut people: HashMap<(i64, String), i64> = links.iter().map(|(key, link)| (key.clone(), link.person)).collect();
    for one in named {
        if late(&one) {
            refused.insert(one.rank);
            continue;
        }
        let known = people.get(&one.key).copied();
        let apart = apart(&one) && known == links.get(&one.key).map(|link| link.person);
        if known.is_some() && !apart {
            continue;
        }
        let (project, number) = number(&one);
        let person = if taken.contains(&(project, number)) { ids::random_id() } else { number };
        if apart {
            persons::separate(tx, project, &one.key.1, person).await?;
        } else {
            lot.links.push((project, one.key.1.clone(), person));
        }
        let since = asked.get(&one.author).copied();
        opened.push(persons::Opened { project, waiting: one.author.1, person, since });
        people.insert(one.key, person);
    }
    persons::claim(tx, &opened).await?;
    Ok((people, refused))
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
    batch: &[CanonicalEvent],
    actor_of: impl Fn(&CanonicalEvent) -> i64,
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
    lot: &mut Pending<'_>,
    event: &CanonicalEvent,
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
            state.remember(key, session.clone());
        }
        // Retrouvée sous une autre identité : la retrouver ensuite sous celle de l'événement.
        state.remember((project, actor), session.clone());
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
            country: event.place.as_ref().map(|place| place.country.clone()),
            region: event.place.as_ref().and_then(|place| place.region.clone()),
            city: event.place.as_ref().and_then(|place| place.city.clone()),
        },
    );
    state.remember((project, actor), session.clone());
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tranches d'import : 20 événements par place de la table des verrous, de 1 000 à 5 000.
    #[test]
    fn tranches_follow_the_lock_table() {
        assert_eq!(tranche_size(None), 1000);
        assert_eq!(tranche_size(Some(10)), 1000);
        assert_eq!(tranche_size(Some(-1)), 1000);
        assert_eq!(tranche_size(Some(64)), 1280);
        assert_eq!(tranche_size(Some(256)), 5000);
        assert_eq!(tranche_size(Some(10_000)), 5000);
    }

    /// Un délai dépassé est une erreur passagère (nouvel essai) ; seul lui est reconnu par
    /// `timed_out`, pas les autres erreurs passagères ni le manque de mémoire.
    #[test]
    fn timeouts_are_transient() {
        let db = |state: SqlState| AppError::Database { message: "essai".into(), state: Some(state) };
        let timeout = db(SqlState::QUERY_CANCELED);
        assert_eq!(failure(&timeout), Failure::Transient);
        assert!(timed_out(&timeout));
        for other in [SqlState::T_R_DEADLOCK_DETECTED, SqlState::T_R_SERIALIZATION_FAILURE, SqlState::OUT_OF_MEMORY] {
            assert!(!timed_out(&db(other.clone())), "{other:?}");
        }
        assert!(!timed_out(&AppError::Database { message: "connexion perdue".into(), state: None }));
    }

    /// Base arrêtée ou injoignable : attendue en direct, avec un nombre d'essais borné ; un seul
    /// nouvel essai pour une autre erreur passagère et à l'import, aucun pour le reste.
    #[test]
    fn a_stopped_database_is_waited_for() {
        let db = |state: Option<SqlState>| AppError::Database { message: "essai".into(), state };
        for state in [
            None,
            Some(SqlState::ADMIN_SHUTDOWN),
            Some(SqlState::CRASH_SHUTDOWN),
            Some(SqlState::CANNOT_CONNECT_NOW),
            Some(SqlState::CONNECTION_FAILURE),
        ] {
            let error = db(state);
            assert!(unreachable(&error), "{error}");
            assert_eq!(failure(&error), Failure::Transient, "{error}");
            assert_eq!((tries(&error, false), tries(&error, true)), (OUTAGE_TRIES, 2), "{error}");
        }
        for state in [SqlState::T_R_DEADLOCK_DETECTED, SqlState::T_R_SERIALIZATION_FAILURE, SqlState::QUERY_CANCELED] {
            let error = db(Some(state));
            assert!(!unreachable(&error), "{error}");
            assert_eq!((tries(&error, false), tries(&error, true)), (2, 2), "{error}");
        }
        for error in [db(Some(SqlState::UNIQUE_VIOLATION)), db(Some(SqlState::OUT_OF_MEMORY)), stopped()] {
            assert!(!unreachable(&error), "{error}");
            assert_eq!((tries(&error, false), tries(&error, true)), (1, 1), "{error}");
        }
    }

    /// Suite d'une partie en échec : coupe sur délai à l'import seulement, une fois par tranche et
    /// hors du budget des refus ; bissection des refus et de la capacité jusqu'au budget.
    #[test]
    fn failed_parts_follow_the_rules() {
        use Failure::*;
        // Délai encore dépassé : une coupe à l'import, puis l'échec (503) ; jamais en direct.
        assert_eq!(next_step(Transient, true, true, 5000, 0, 0), Next::Split);
        assert_eq!(next_step(Transient, true, true, 5000, 0, MAX_SPLITS), Next::Split, "hors du budget des refus");
        assert_eq!(next_step(Transient, true, true, 2500, 1, 0), Next::Fail);
        assert_eq!(next_step(Transient, true, true, 1, 0, 0), Next::Fail);
        assert_eq!(next_step(Transient, true, false, 500, 0, 0), Next::Lose);
        // Autre erreur passagère qui persiste : jamais coupée.
        assert_eq!(next_step(Transient, false, true, 5000, 0, 0), Next::Fail);
        assert_eq!(next_step(Transient, false, false, 500, 0, 0), Next::Lose);
        // Refus : bissection jusqu'à l'événement, puis écarté ; budget épuisé : écarté entier.
        assert_eq!(next_step(Data, false, true, 2, 0, 0), Next::Split);
        assert_eq!(next_step(Data, false, false, 1, 0, 0), Next::Refuse);
        assert_eq!(next_step(Data, false, true, 300, 1, MAX_SPLITS), Next::Refuse);
        // Capacité : coupée tant qu'il le faut ; un événement seul est perdu, ou l'import échoue.
        assert_eq!(next_step(Capacity, false, false, 64, 0, 0), Next::Split);
        assert_eq!(next_step(Capacity, false, false, 1, 0, 0), Next::Lose);
        assert_eq!(next_step(Capacity, false, true, 1, 0, 0), Next::Fail);
        assert_eq!(next_step(Other, false, true, 5000, 0, 0), Next::Fail);
        assert_eq!(next_step(Other, false, false, 500, 0, 0), Next::Lose);
    }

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
