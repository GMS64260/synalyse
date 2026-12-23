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
//! - **Un lien public passe à part.** N'importe qui peut l'ouvrir, et le rouvrir : ses réponses se gardent plus
//!   longtemps, se calculent une à la fois pour tout le serveur, et sans attendre le lecteur ([`Reports::publish`]).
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
use tokio::sync::{OwnedMutexGuard, OwnedSemaphorePermit, Semaphore, watch};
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
/// Garde d'une réponse rendue par un lien public, et place de toutes ces réponses.
const PUBLISHED: Duration = Duration::from_secs(1800);
const PUBLISHED_BYTES: usize = 4 << 20;

pub struct Reports {
    places: Arc<Semaphore>,
    /// Places qu'une organisation peut prendre à la fois.
    each: usize,
    /// Attente d'une place.
    wait: Duration,
    orgs: Mutex<HashMap<i64, Arc<Semaphore>>>,
    turns: Turns,
    cache: Mutex<Cache>,
    public: Public,
}

/// Réponses aux liens publics.
struct Public {
    /// Un calcul à la fois.
    place: Semaphore,
    /// Un calcul trop lourd y laisse une réponse vide : le refaire à chaque lecteur occuperait le serveur pour rien.
    cache: Mutex<Cache>,
    /// Calculs demandés ; leur canal se ferme quand ils finissent.
    jobs: Mutex<HashMap<Key, watch::Receiver<()>>>,
}

/// Calcul public en cours. Il quitte la liste quoi qu'il arrive, puis réveille ses lecteurs.
struct Job {
    reports: Arc<Reports>,
    key: Key,
    _done: watch::Sender<()>,
}

impl Drop for Job {
    fn drop(&mut self) {
        locked(&self.reports.public.jobs).remove(&self.key);
    }
}

fn locked<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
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
            cache: Mutex::new(Cache::of(CACHE_BYTES)),
            public: Public {
                place: Semaphore::new(1),
                cache: Mutex::new(Cache::of(PUBLISHED_BYTES)),
                jobs: Mutex::default(),
            },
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
        // Elle ne connaît rien de ce qui est arrivé après cet instant.
        let read = Instant::now();
        let out = self.once(pool, org, work).await?;
        let body = Bytes::from(serde_json::to_vec(&out).expect("réponse sérialisable"));
        self.keep(asked.key, body.clone(), read, asked.settled);
        Ok(body)
    }

    /// Résultat d'un calcul qu'on ne garde pas : il nomme des personnes, et une fiche effacée n'y doit pas rester.
    pub async fn once<T>(
        &self,
        pool: &Pool,
        org: i64,
        work: impl for<'a> FnOnce(&'a tokio_postgres::Client) -> BoxFuture<'a, Result<T, AppError>> + Send,
    ) -> Result<T, AppError> {
        let report = self.begin(pool, org).await?;
        let out = within(work(report.client())).await?;
        report.end().await?;
        Ok(out)
    }

    /// Réponse à un lien public. Le calcul n'appartient pas à qui le demande : fermer la page ne l'arrête pas, et cent
    /// lecteurs n'en lancent qu'un. Une réponse gardée, même périmée, passe avant un refus : la page dit de quand elle
    /// date.
    pub async fn publish<T: serde::Serialize + Send>(
        self: &Arc<Self>,
        pool: &Pool,
        org: i64,
        key: Key,
        work: impl for<'a> FnOnce(&'a tokio_postgres::Client) -> BoxFuture<'a, Result<T, AppError>> + Send + 'static,
    ) -> Result<Bytes, AppError> {
        let fresh = || locked(&self.public.cache).get(&key, Instant::now(), None);
        if let Some(body) = fresh() {
            return published(body);
        }
        let mut done = {
            let mut jobs = locked(&self.public.jobs);
            match jobs.get(&key) {
                Some(job) => job.clone(),
                // Fini entre les deux lectures : sa réponse y est avant qu'il quitte la liste.
                None => match fresh() {
                    Some(body) => return published(body),
                    None => {
                        let (tell, done) = watch::channel(());
                        jobs.insert(key, done.clone());
                        let job = Job { reports: self.clone(), key, _done: tell };
                        let pool = pool.clone();
                        tokio::spawn(async move { job.reports.prepare(&pool, org, key, work).await });
                        done
                    }
                },
            }
        };
        // Une erreur dit que le calcul est fini : rien ne passe jamais dans ce canal.
        let _ = tokio::time::timeout(self.wait, done.changed()).await;
        if let Some(body) = fresh() {
            return published(body);
        }
        locked(&self.public.cache).last(&key).ok_or_else(busy)
    }

    /// Calcule la réponse d'un lien public, et la garde.
    async fn prepare<T: serde::Serialize + Send>(
        &self,
        pool: &Pool,
        org: i64,
        key: Key,
        work: impl for<'a> FnOnce(&'a tokio_postgres::Client) -> BoxFuture<'a, Result<T, AppError>> + Send,
    ) {
        let Ok(_place) = self.public.place.acquire().await else { return };
        let body = match self.once(pool, org, work).await {
            Ok(out) => Some(Bytes::from(serde_json::to_vec(&out).expect("réponse sérialisable"))),
            // Rien n'y changera d'ici l'échéance.
            Err(AppError::TooHeavy(_) | AppError::BadRequest(_) | AppError::Closed(_)) => None,
            // Pas de place, ou une panne : le lecteur redemandera.
            Err(error) => {
                tracing::warn!(%error, "analyse d'un lien de partage non calculée");
                return;
            }
        };
        let now = Instant::now();
        let mut cache = locked(&self.public.cache);
        match body.filter(|body| cache.fits(body)) {
            Some(body) => cache.put(key, body, now, now + PUBLISHED),
            None => cache.give_up(key, now, now + PUBLISHED),
        }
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

    fn keep(&self, key: Key, body: Bytes, read: Instant, settled: bool) {
        let until = Instant::now() + if settled { SETTLED } else { FRESH };
        self.cache.lock().unwrap_or_else(PoisonError::into_inner).put(key, body, read, until);
    }
}

/// Réponse gardée d'un lien public.
fn published(body: Bytes) -> Result<Bytes, AppError> {
    if body.is_empty() {
        Err(AppError::TooHeavy(
            "Cette analyse ne peut pas être montrée ici : son calcul est trop lourd, ou échoue.".into(),
        ))
    } else {
        Ok(body)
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
struct Cache {
    /// Octets gardés au plus.
    limit: usize,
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
    fn of(limit: usize) -> Self {
        Self { limit, entries: HashMap::new(), order: VecDeque::new(), bytes: 0 }
    }

    /// La dernière réponse connue, même périmée. Un calcul qui n'a pas abouti n'en est plus une, son échéance passée.
    fn last(&self, key: &Key) -> Option<Bytes> {
        self.entries.get(key).map(|entry| entry.body.clone()).filter(|body| !body.is_empty())
    }

    fn get(&mut self, key: &Key, now: Instant, since: Option<Instant>) -> Option<Bytes> {
        let entry = self.entries.get(key).filter(|entry| entry.until > now)?;
        since.is_none_or(|since| entry.computed >= since).then(|| entry.body.clone())
    }

    /// Vrai si cette réponse se garde : une trop grosse chasserait toutes les autres.
    fn fits(&self, body: &Bytes) -> bool {
        body.len() <= self.limit / 4
    }

    /// Un calcul qui n'aboutit pas ne se retente qu'à l'échéance : d'ici là, la réponse d'avant sert encore ; sans elle,
    /// une réponse vide.
    fn give_up(&mut self, key: Key, now: Instant, until: Instant) {
        match self.entries.get_mut(&key).filter(|entry| !entry.body.is_empty()) {
            Some(entry) => entry.until = until,
            None => self.put(key, Bytes::new(), now, until),
        }
    }

    fn put(&mut self, key: Key, body: Bytes, computed: Instant, until: Instant) {
        if !self.fits(&body) {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.bytes -= old.body.len();
            self.order.retain(|other| *other != key);
        }
        self.bytes += body.len();
        self.order.push_back(key);
        self.entries.insert(key, Entry { body, computed, until });
        while self.bytes > self.limit {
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
        let mut cache = Cache::of(CACHE_BYTES);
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
        let after = later + Duration::from_secs(60);
        cache.give_up([1; 32], later, after);
        assert_eq!(cache.get(&[1; 32], later, None).map(|body| body.len()), Some(1 << 20), "la réponse d'avant");
        cache.give_up([6; 32], later, after);
        assert_eq!(cache.get(&[6; 32], later, None), Some(Bytes::new()), "sans elle, une réponse vide");
        assert!(
            cache.last(&[6; 32]).is_none() && cache.last(&[1; 32]).is_some(),
            "un refus périmé n'est pas une réponse"
        );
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

    /// Un lien public ne lance qu'un calcul pour tous ses lecteurs, et rend sa dernière réponse quand la place manque.
    #[tokio::test]
    async fn a_public_answer_outlives_its_readers() {
        let reports = Arc::new(Reports { wait: Duration::from_millis(30), ..Reports::new(10) });
        let pool = Pool::builder(deadpool_postgres::Manager::new(
            "host=/nulle/part user=x".parse().unwrap(),
            tokio_postgres::NoTls,
        ))
        .build()
        .unwrap();
        let ask = |key: Key| {
            let (reports, pool) = (reports.clone(), pool.clone());
            async move { reports.publish(&pool, 1, key, |_| Box::pin(async { Ok(3) })).await }
        };
        let held = reports.public.place.acquire().await.unwrap();
        assert!(matches!(ask([1; 32]).await, Err(AppError::Unavailable { .. })));
        assert!(matches!(ask([1; 32]).await, Err(AppError::Unavailable { .. })));
        assert_eq!(locked(&reports.public.jobs).len(), 1, "le second attend le calcul du premier");
        let now = Instant::now();
        locked(&reports.public.cache).put([1; 32], Bytes::from_static(b"1"), now, now);
        assert_eq!(ask([1; 32]).await.unwrap(), "1", "périmée, elle passe avant un refus");
        locked(&reports.public.cache).put([2; 32], Bytes::new(), now, now + PUBLISHED);
        assert!(matches!(ask([2; 32]).await, Err(AppError::TooHeavy(_))), "trop lourde, elle ne se recalcule pas");
        drop(held);
        // Sans base, le calcul échoue : il quitte quand même la liste, et rend sa place.
        for _ in 0..100 {
            if locked(&reports.public.jobs).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(locked(&reports.public.jobs).is_empty());
        assert_eq!(reports.public.place.available_permits(), 1);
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
