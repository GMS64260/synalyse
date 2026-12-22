//! Calcul des analyses : combien à la fois, combien de temps, ce qui se passe quand personne n'attend plus la
//! réponse, et les réponses gardées.
//!
//! - **Une place avant une connexion.** Une analyse relit toute sa période : quelques-unes à la fois suffisent à
//!   occuper PostgreSQL. Celles qui attendent leur place ne tiennent aucune connexion, et une organisation ne
//!   prend jamais toutes les places d'un serveur qui en a plusieurs.
//! - **Un seul calcul pour une même demande.** Un tableau de bord ouvert par dix personnes ne se calcule qu'une
//!   fois : les suivants attendent sans place ni connexion, puis lisent la réponse gardée. Si le premier s'en va,
//!   le deuxième prend son tour.
//! - **Un délai pour le calcul entier**, et non par requête : une analyse en lance jusqu'à vingt.
//! - **Un abandon ferme la connexion.** Quand le navigateur s'en va, ou que le délai passe, le calcul est détruit
//!   mais sa requête continue dans PostgreSQL, et le pool rendrait cette connexion occupée au suivant. Une demande
//!   d'annulation arriverait quand elle peut, parfois sur la requête d'un autre. Si la requête ne finit pas dans
//!   l'instant, la connexion quitte donc le pool et se ferme : PostgreSQL le voit en une seconde
//!   (`client_connection_check_interval`) et arrête tout. La place reste prise jusque-là.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use deadpool_postgres::{Client, Object, Pool};
use futures_util::future::BoxFuture;
use sha2::{Digest, Sha256};
use tokio::sync::{OwnedMutexGuard, OwnedSemaphorePermit, Semaphore};
use tokio_postgres::error::SqlState;

use crate::error::AppError;

/// Durée d'un calcul, toutes requêtes comprises.
const LIMIT: Duration = Duration::from_secs(30);
/// Attente d'une place.
const WAIT: Duration = Duration::from_secs(10);
/// Temps laissé à un calcul abandonné pour finir de lui-même : la plupart sont brefs, et leur connexion ressert.
const ENDING: Duration = Duration::from_millis(250);
/// Temps que garde sa place un calcul plus long, une fois sa connexion fermée : celui que met PostgreSQL à
/// l'arrêter.
const CLOSING: Duration = Duration::from_secs(2);
/// Connexions du pool laissées aux autres routes.
const SPARE: usize = 2;
/// Réponses gardées, en octets ; une seule n'en prend pas plus du quart.
const CACHE_BYTES: usize = 8 << 20;
/// Garde d'une réponse dont la période court encore, et de celles que le temps ne change plus. Un import ou
/// une visite tardive peut encore modifier le passé.
const FRESH: Duration = Duration::from_secs(60);
const SETTLED: Duration = Duration::from_secs(600);

pub struct Reports {
    places: Arc<Semaphore>,
    /// Places qu'une organisation peut prendre à la fois.
    each: usize,
    /// Attente d'une place.
    wait: Duration,
    orgs: Mutex<HashMap<i64, Arc<Semaphore>>>,
    turns: Turns,
    cache: Mutex<Cache>,
}

/// Demandes en cours de calcul.
type Turns = Mutex<HashMap<Key, Arc<tokio::sync::Mutex<()>>>>;

/// Tour d'une demande : tant qu'il existe, personne d'autre ne calcule la même.
struct Turn<'a> {
    turns: &'a Turns,
    key: Key,
    held: Option<OwnedMutexGuard<()>>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        drop(self.held.take());
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        // Seule la table le connaît encore : personne n'attend plus.
        if turns.get(&self.key).is_some_and(|one| Arc::strong_count(one) == 1) {
            turns.remove(&self.key);
        }
    }
}

fn busy() -> AppError {
    AppError::Unavailable {
        message: "Plusieurs analyses sont déjà en cours de calcul. Réessayez dans un instant.".into(),
        retry_after: 5,
    }
}

/// Places d'un calcul : celle du serveur et celle de l'organisation.
struct Place {
    _own: OwnedSemaphorePermit,
    _shared: OwnedSemaphorePermit,
}

impl Reports {
    /// `connections` : taille du pool partagé.
    pub fn new(connections: usize) -> Self {
        let places = connections.saturating_sub(SPARE).clamp(1, 3);
        Self {
            places: Arc::new(Semaphore::new(places)),
            each: (places - 1).max(1),
            wait: WAIT,
            orgs: Mutex::default(),
            turns: Turns::default(),
            cache: Mutex::default(),
        }
    }

    async fn place(&self, org: i64) -> Result<Place, AppError> {
        let own = {
            let mut orgs = self.orgs.lock().unwrap_or_else(PoisonError::into_inner);
            orgs.entry(org).or_insert_with(|| Arc::new(Semaphore::new(self.each))).clone()
        };
        let wait = async {
            let _own = own.acquire_owned().await.ok()?;
            let _shared = self.places.clone().acquire_owned().await.ok()?;
            Some(Place { _own, _shared })
        };
        tokio::time::timeout(self.wait, wait).await.ok().flatten().ok_or_else(busy)
    }

    /// Attend que personne ne calcule plus cette demande, le temps d'un calcul au plus.
    async fn turn(&self, key: Key) -> Result<Turn<'_>, AppError> {
        let lock = self.turns.lock().unwrap_or_else(PoisonError::into_inner).entry(key).or_default().clone();
        let mut turn = Turn { turns: &self.turns, key, held: None };
        turn.held = Some(tokio::time::timeout(LIMIT, lock.lock_owned()).await.map_err(|_| busy())?);
        Ok(turn)
    }

    /// Réponse à une demande de cette organisation, en JSON : celle qu'on a gardée, sinon le résultat de `work`.
    pub async fn answer<T: serde::Serialize>(
        &self,
        pool: &Pool,
        org: i64,
        asked: Asked,
        work: impl for<'a> FnOnce(&'a tokio_postgres::Client) -> BoxFuture<'a, Result<T, AppError>> + Send,
    ) -> Result<Bytes, AppError> {
        let arrived = Instant::now();
        if let Some(body) = self.kept(&asked.key, None).filter(|_| !asked.refresh) {
            return Ok(body);
        }
        let _turn = self.turn(asked.key).await?;
        // Calculée pendant l'attente, elle répond aussi à qui la voulait neuve.
        if let Some(body) = self.kept(&asked.key, asked.refresh.then_some(arrived)) {
            return Ok(body);
        }
        let report = self.begin(pool, org).await?;
        let out = within(work(report.client())).await?;
        report.end().await?;
        let body = Bytes::from(serde_json::to_vec(&out).expect("réponse sérialisable"));
        self.keep(asked.key, body.clone(), asked.settled);
        Ok(body)
    }

    /// Ouvre un calcul pour cette organisation : un instantané en lecture seule, sans boucle imbriquée
    /// (`api::stats::report_transaction` dit pourquoi).
    async fn begin(&self, pool: &Pool, org: i64) -> Result<Report, AppError> {
        let place = self.place(org).await?;
        // La garde existe avant BEGIN : un abandon pendant l'ouverture passe aussi par elle.
        let report = Report { client: Some(pool.get().await?), place: Some(place) };
        report
            .client()
            .batch_execute(
                "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
                 SET LOCAL enable_nestloop = off; SET LOCAL jit = off; SET LOCAL statement_timeout = '35s';
                 SET LOCAL client_connection_check_interval = '1s'",
            )
            .await?;
        Ok(report)
    }

    /// Réponse gardée pour cette demande ; avec `since`, seulement si elle a été calculée depuis.
    fn kept(&self, key: &Key, since: Option<Instant>) -> Option<Bytes> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner).get(key, Instant::now(), since)
    }

    fn keep(&self, key: Key, body: Bytes, settled: bool) {
        let now = Instant::now();
        let until = now + if settled { SETTLED } else { FRESH };
        self.cache.lock().unwrap_or_else(PoisonError::into_inner).put(key, body, now, until);
    }
}

/// Ce qu'on demande à [`Reports::answer`].
pub struct Asked {
    pub key: Key,
    /// Refaire le calcul même si sa réponse est gardée.
    pub refresh: bool,
    /// La période est finie : la réponse se garde plus longtemps.
    pub settled: bool,
}

/// Calcul en cours : sa connexion et sa place.
struct Report {
    client: Option<Client>,
    place: Option<Place>,
}

impl Report {
    fn client(&self) -> &tokio_postgres::Client {
        self.client.as_ref().expect("calcul ouvert")
    }

    /// Fin d'un calcul abouti : la connexion, au repos, retourne au pool. Sans cet appel, elle se ferme.
    async fn end(mut self) -> Result<(), AppError> {
        self.client().batch_execute("COMMIT").await?;
        drop(self.client.take());
        Ok(())
    }
}

impl Drop for Report {
    fn drop(&mut self) {
        let Some(client) = self.client.take() else { return };
        let place = self.place.take();
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            drop(Object::take(client));
            return;
        };
        runtime.spawn(async move {
            // PostgreSQL ne lit ce ROLLBACK qu'une fois sa requête finie.
            let ended = tokio::time::timeout(ENDING, client.batch_execute("ROLLBACK")).await;
            if !matches!(ended, Ok(Ok(()))) {
                drop(Object::take(client));
                tokio::time::sleep(CLOSING).await;
            }
            drop(place);
        });
    }
}

/// Attend un calcul, trente secondes au plus, et dit ce que l'appelant peut y changer s'il échoue.
async fn within<T>(work: impl Future<Output = Result<T, AppError>>) -> Result<T, AppError> {
    let heavy =
        |why: &str| AppError::TooHeavy(format!("{why} Réduisez la période, le nombre de séries ou la répartition."));
    match tokio::time::timeout(LIMIT, work).await {
        Err(_) => Err(heavy("Ce calcul dépasse trente secondes.")),
        Ok(Err(AppError::Database { state: Some(state), message })) => Err(match state {
            // Le même délai, vu par PostgreSQL, et la taille permise à ses fichiers de travail.
            SqlState::QUERY_CANCELED => heavy("Ce calcul dépasse trente secondes."),
            SqlState::CONFIGURATION_LIMIT_EXCEEDED => heavy("Ce calcul demande trop de place."),
            SqlState::INVALID_REGULAR_EXPRESSION => {
                AppError::bad("PostgreSQL ne sait pas lire le motif d'une condition. Écrivez-le autrement.")
            }
            _ => AppError::Database { state: Some(state), message },
        }),
        Ok(out) => out,
    }
}

/// Empreinte d'une demande, une fois tout résolu : le site, son fuseau, son mode, les jours, la définition et la
/// règle de ses objectifs. L'appelant n'en fait pas partie : son droit se vérifie avant de lire le cache.
pub type Key = [u8; 32];

pub fn key(parts: &impl serde::Serialize) -> Key {
    Sha256::digest(serde_json::to_vec(parts).expect("clé sérialisable")).into()
}

/// Réponses gardées, la plus ancienne partant la première.
#[derive(Default)]
struct Cache {
    entries: HashMap<Key, Entry>,
    order: VecDeque<Key>,
    bytes: usize,
}

struct Entry {
    body: Bytes,
    computed: Instant,
    until: Instant,
}

impl Cache {
    fn get(&mut self, key: &Key, now: Instant, since: Option<Instant>) -> Option<Bytes> {
        let entry = self.entries.get(key).filter(|entry| entry.until > now)?;
        since.is_none_or(|since| entry.computed >= since).then(|| entry.body.clone())
    }

    fn put(&mut self, key: Key, body: Bytes, computed: Instant, until: Instant) {
        if body.len() > CACHE_BYTES / 4 {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.bytes -= old.body.len();
            self.order.retain(|other| *other != key);
        }
        self.bytes += body.len();
        self.order.push_back(key);
        self.entries.insert(key, Entry { body, computed, until });
        while self.bytes > CACHE_BYTES {
            let Some(oldest) = self.order.pop_front() else { return };
            if let Some(old) = self.entries.remove(&oldest) {
                self.bytes -= old.body.len();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(mib: usize) -> Bytes {
        Bytes::from(vec![0; mib << 20])
    }

    #[test]
    fn the_oldest_answers_leave_first() {
        let mut cache = Cache::default();
        let now = Instant::now();
        let later = now + Duration::from_secs(60);
        (0..4u8).for_each(|n| cache.put([n; 32], body(2), now, later));
        assert!((0..4u8).all(|n| cache.get(&[n; 32], now, None).is_some()), "huit Mio tiennent");
        cache.put([4; 32], body(1), now, later);
        assert!(cache.get(&[0; 32], now, None).is_none() && cache.get(&[1; 32], now, None).is_some());
        assert_eq!(cache.bytes, 7 << 20);
        cache.put([1; 32], body(1), now, later);
        assert_eq!((cache.bytes, cache.order.len()), (6 << 20, 4), "une réponse refaite remplace l'ancienne");
        cache.put([5; 32], body(3), now, later);
        assert!(cache.get(&[5; 32], now, None).is_none(), "trop grosse pour être gardée");
        assert!(cache.get(&[1; 32], later, None).is_none(), "périmée");
        assert!(cache.get(&[1; 32], now, Some(now)).is_some() && cache.get(&[1; 32], now, Some(later)).is_none());
    }

    #[tokio::test]
    async fn the_same_question_waits_for_its_turn() {
        let reports = Reports::new(10);
        let first = reports.turn([1; 32]).await.unwrap();
        let _other = reports.turn([2; 32]).await.unwrap();
        let soon = |key| tokio::time::timeout(Duration::from_millis(20), reports.turn(key));
        assert!(soon([1; 32]).await.is_err(), "la même demande attend");
        drop(first);
        assert!(soon([1; 32]).await.is_ok_and(|turn| turn.is_ok()));
        assert_eq!(reports.turns.lock().unwrap().len(), 1, "un tour fini ne laisse rien");
    }

    #[test]
    fn places_leave_connections_to_the_other_routes() {
        let shape = |connections| {
            let reports = Reports::new(connections);
            (reports.places.available_permits(), reports.each)
        };
        assert_eq!([2, 3, 4, 5, 10].map(shape), [(1, 1), (1, 1), (2, 1), (3, 2), (3, 2)]);
    }

    #[tokio::test]
    async fn one_organization_never_takes_every_place() {
        let reports = Reports { wait: Duration::from_millis(20), ..Reports::new(10) };
        let held = [reports.place(1).await.unwrap(), reports.place(1).await.unwrap()];
        assert!(reports.place(1).await.is_err(), "la troisième attend, puis renonce");
        let other = reports.place(2).await.unwrap();
        assert!(reports.place(3).await.is_err(), "plus de place du tout");
        drop(other);
        assert!(reports.place(3).await.is_ok());
        drop(held);
        assert!(reports.place(1).await.is_ok());
    }

    #[tokio::test]
    async fn a_failure_says_what_to_change() {
        let failed = |state: SqlState| {
            within(async { Err::<(), _>(AppError::Database { message: "x".into(), state: Some(state) }) })
        };
        assert!(matches!(failed(SqlState::QUERY_CANCELED).await, Err(AppError::TooHeavy(_))));
        assert!(matches!(failed(SqlState::CONFIGURATION_LIMIT_EXCEEDED).await, Err(AppError::TooHeavy(_))));
        assert!(matches!(failed(SqlState::INVALID_REGULAR_EXPRESSION).await, Err(AppError::BadRequest(_))));
        assert!(matches!(failed(SqlState::UNDEFINED_COLUMN).await, Err(AppError::Database { .. })));
        assert!(within(async { Ok(3) }).await.is_ok_and(|n| n == 3));
    }
}
