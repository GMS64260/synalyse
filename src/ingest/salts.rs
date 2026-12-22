//! Sels de l'empreinte quotidienne (architecture § 8.4).
//!
//! Sans consentement, un visiteur est reconnu par une empreinte de l'adresse et du navigateur,
//! salée par un sel tiré chaque jour (UTC) et partagé entre les serveurs par la table
//! `visitor_salts`. Une fois le sel effacé, l'empreinte ne permet plus de retrouver l'adresse : la table
//! est réécrite, l'ancien sel ne reste pas dans son fichier ([`purge`]).
//!
//! - La table est `UNLOGGED` (migration 0010) : ni journal, ni réplica, ni sauvegarde physique ;
//!   `pg_dump` reçoit `--no-unlogged-table-data`.
//! - Le sel de la veille sert encore deux heures après minuit (retard de c.js plafonné à une
//!   heure, plus les trente minutes d'une visite), puis il est effacé : par la tâche
//!   `salts_purge`, programmée à 2 h UTC sur le serveur de rôle `worker`, et, même sans lui, par
//!   chaque processus qui reçoit des événements, au premier événement après 2 h UTC (et au
//!   premier après son démarrage).
//! - Chaque serveur prépare le sel du lendemain dans les six dernières heures du jour
//!   ([`SaltStore::prepare`], appelé par le battement) : une base arrêtée à minuit UTC n'arrête pas la
//!   collecte, dont les envois attendent son retour dans la file d'écriture. Une panne commencée
//!   plus tôt, et qui passe minuit, fait encore refuser les envois jusqu'à son retour.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use deadpool_postgres::Pool;
use tokio_postgres::Transaction;

use crate::auth::limiter;
use crate::error::AppError;
use crate::ids;

/// Durée de vie du sel de la veille après minuit UTC.
const KEPT_AFTER_MIDNIGHT_HOURS: i64 = 2;
/// Avance de la préparation du sel du lendemain sur minuit UTC.
const READY_BEFORE_MIDNIGHT_HOURS: i64 = 6;
/// Délai entre deux essais d'effacement, tant qu'ils échouent.
const PURGE_RETRY_SECONDS: i64 = 60;

/// Plus ancien jour dont le sel sert encore à `now`.
pub fn oldest_kept(now: DateTime<Utc>) -> NaiveDate {
    (now - chrono::Duration::hours(KEPT_AFTER_MIDNIGHT_HOURS)).date_naive()
}

/// Prochain effacement : 2 h UTC, aujourd'hui ou demain.
pub fn next_purge(now: DateTime<Utc>) -> DateTime<Utc> {
    let time = NaiveTime::from_hms_opt(KEPT_AFTER_MIDNIGHT_HOURS as u32, 0, 0).expect("heure valide");
    let today = now.date_naive().and_time(time).and_utc();
    if now < today { today } else { today + chrono::Duration::days(1) }
}

/// Efface les sels qui ne servent plus, et rend leur nombre. Un `DELETE` laisserait leurs lignes dans le
/// fichier de la table, lisibles par l'administrateur de la base jusqu'à ce que PostgreSQL les écrase : la
/// table est vidée, ce qui lui donne un fichier neuf, et les sels encore utiles y sont remis.
pub async fn purge(tx: &Transaction<'_>, now: DateTime<Utc>) -> Result<usize, AppError> {
    // Une sauvegarde en cours tient la table. Plutôt que de l'attendre, et de faire attendre la collecte
    // derrière lui, l'effacement échoue après deux secondes et se refait une minute plus tard.
    tx.batch_execute("SET LOCAL lock_timeout = '2s'; LOCK TABLE visitor_salts IN ACCESS EXCLUSIVE MODE").await?;
    let salts = tx.query("SELECT day, salt FROM visitor_salts", &[]).await?;
    let oldest = oldest_kept(now);
    let kept: Vec<(NaiveDate, Vec<u8>)> =
        salts.iter().map(|row| (row.get(0), row.get(1))).filter(|(day, _)| *day >= oldest).collect();
    let expired = salts.len() - kept.len();
    if expired > 0 {
        tx.batch_execute("TRUNCATE visitor_salts").await?;
        for (day, salt) in &kept {
            tx.execute("INSERT INTO visitor_salts (day, salt) VALUES ($1, $2)", &[day, salt]).await?;
        }
    }
    Ok(expired)
}

/// Sels lus ou tirés par ce serveur, gardés en mémoire tant qu'ils servent. None : pas de sel
/// pour ce jour (aucun événement la veille), absence gardée pour ne pas relire la base.
#[derive(Default)]
pub struct SaltStore {
    salts: RwLock<HashMap<NaiveDate, Option<[u8; 32]>>>,
    purge: Mutex<Purge>,
}

/// Effacements faits par ce processus.
#[derive(Default)]
struct Purge {
    /// Plus ancien jour gardé lors du dernier effacement.
    kept: Option<NaiveDate>,
    /// Dernier essai.
    tried: Option<DateTime<Utc>>,
}

impl SaltStore {
    /// Sel connu pour `day`, après avoir oublié ceux qui ne servent plus.
    fn cached(&self, day: NaiveDate, now: DateTime<Utc>) -> Option<Option<[u8; 32]>> {
        let oldest = oldest_kept(now);
        {
            let salts = self.salts.read().expect("verrou des sels");
            if salts.keys().all(|d| *d >= oldest) {
                return salts.get(&day).copied();
            }
        }
        let mut salts = self.salts.write().expect("verrou des sels");
        salts.retain(|d, _| *d >= oldest);
        salts.get(&day).copied()
    }

    fn remember(&self, day: NaiveDate, salt: Option<[u8; 32]>) {
        self.salts.write().expect("verrou des sels").insert(day, salt);
    }

    /// Si ce processus doit effacer les sels expirés (jamais fait, ou un jour de plus a expiré
    /// depuis : premier appel après 2 h UTC), le marque fait et rend l'état précédent, à remettre
    /// si l'effacement échoue. Après un échec, une minute de répit : base arrêtée, les envois ne
    /// l'attendent pas l'un après l'autre et ne remplissent pas le journal.
    fn claim_purge(&self, now: DateTime<Utc>) -> Option<Option<NaiveDate>> {
        let oldest = oldest_kept(now);
        let mut purge = self.purge.lock().expect("verrou de l'effacement");
        if purge.kept.is_some_and(|day| day >= oldest)
            || purge.tried.is_some_and(|last| now - last < chrono::Duration::seconds(PURGE_RETRY_SECONDS))
        {
            return None;
        }
        purge.tried = Some(now);
        Some(purge.kept.replace(oldest))
    }

    /// Efface les sels expirés au premier événement qui suit leur expiration. Un échec est
    /// journalisé et retenté au premier événement une minute plus tard, sans bloquer la collecte.
    async fn purge_when_due(&self, pool: &Pool, now: DateTime<Utc>) {
        let Some(previous) = self.claim_purge(now) else { return };
        let result = async {
            let mut client = pool.get().await?;
            let tx = client.transaction().await?;
            purge(&tx, now).await?;
            tx.commit().await?;
            // Après les sels : leur effacement tient la promesse faite aux visiteurs, et ne dépend pas de lui.
            limiter::purge(&**client).await
        }
        .await;
        if let Err(error) = result {
            self.purge.lock().expect("verrou de l'effacement").kept = previous;
            tracing::warn!(%error, "effacement des sels expirés");
        }
    }

    /// Sel du jour, tiré par le premier serveur qui en a besoin.
    pub async fn today(&self, pool: &Pool, now: DateTime<Utc>) -> Result<[u8; 32], AppError> {
        self.purge_when_due(pool, now).await;
        let day = now.date_naive();
        match self.cached(day, now) {
            Some(Some(salt)) => Ok(salt),
            _ => self.draw(pool, day).await,
        }
    }

    /// Tire et garde en mémoire le sel du lendemain, dans les dernières heures du jour. Sans effet s'il
    /// est déjà là.
    pub async fn prepare(&self, pool: &Pool, now: DateTime<Utc>) -> Result<(), AppError> {
        if let Some(day) = self.to_prepare(now) {
            self.draw(pool, day).await?;
        }
        Ok(())
    }

    fn to_prepare(&self, now: DateTime<Utc>) -> Option<NaiveDate> {
        let day = (now + chrono::Duration::hours(READY_BEFORE_MIDNIGHT_HOURS)).date_naive();
        (day != now.date_naive() && self.cached(day, now).is_none()).then_some(day)
    }

    /// Tire le sel de `day`, ou lit celui qu'un autre serveur a déjà tiré.
    async fn draw(&self, pool: &Pool, day: NaiveDate) -> Result<[u8; 32], AppError> {
        let client = pool.get().await?;
        let candidate = ids::random_bytes::<32>();
        client
            .execute(
                "INSERT INTO visitor_salts (day, salt) VALUES ($1, $2) ON CONFLICT (day) DO NOTHING",
                &[&day, &candidate.as_slice()],
            )
            .await?;
        let stored: Vec<u8> = client.query_one("SELECT salt FROM visitor_salts WHERE day = $1", &[&day]).await?.get(0);
        let salt: [u8; 32] = stored.try_into().map_err(|_| AppError::Internal("sel de taille inattendue".into()))?;
        self.remember(day, Some(salt));
        Ok(salt)
    }

    /// Sel de la veille, tant qu'il sert (deux heures après minuit) ; jamais tiré après coup.
    pub async fn previous(&self, pool: &Pool, now: DateTime<Utc>) -> Result<Option<[u8; 32]>, AppError> {
        let Some(day) = now.date_naive().pred_opt() else { return Ok(None) };
        if day < oldest_kept(now) {
            return Ok(None);
        }
        if let Some(salt) = self.cached(day, now) {
            return Ok(salt);
        }
        let client = pool.get().await?;
        let row = client.query_opt("SELECT salt FROM visitor_salts WHERE day = $1", &[&day]).await?;
        let salt = match row {
            Some(row) => Some(
                row.get::<_, Vec<u8>>(0)
                    .try_into()
                    .map_err(|_| AppError::Internal("sel de taille inattendue".into()))?,
            ),
            None => None,
        };
        self.remember(day, salt);
        Ok(salt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn the_previous_salt_lives_two_hours_after_midnight() {
        let d = |s: &str| s.parse::<NaiveDate>().unwrap();
        assert_eq!(oldest_kept(at("2026-12-05T01:59:59Z")), d("2026-12-04"));
        assert_eq!(oldest_kept(at("2026-12-05T02:00:00Z")), d("2026-12-05"));
        assert_eq!(oldest_kept(at("2026-12-05T23:00:00Z")), d("2026-12-05"));
    }

    #[test]
    fn purge_is_scheduled_at_two() {
        assert_eq!(next_purge(at("2026-12-05T01:00:00Z")), at("2026-12-05T02:00:00Z"));
        assert_eq!(next_purge(at("2026-12-05T02:00:00Z")), at("2026-12-06T02:00:00Z"));
        assert_eq!(next_purge(at("2026-12-05T23:59:00Z")), at("2026-12-06T02:00:00Z"));
    }

    #[test]
    fn each_process_purges_once_after_two() {
        let store = SaltStore::default();
        assert!(store.claim_purge(at("2026-12-05T00:10:00Z")).is_some(), "premier événement du processus");
        assert!(store.claim_purge(at("2026-12-05T01:59:59Z")).is_none(), "la veille sert encore");
        let after = store.claim_purge(at("2026-12-05T02:00:00Z"));
        assert_eq!(after, Some(Some("2026-12-04".parse().unwrap())), "premier événement après 2 h");
        assert!(store.claim_purge(at("2026-12-05T02:00:01Z")).is_none(), "une seule fois");
        assert!(store.claim_purge(at("2026-12-05T23:59:59Z")).is_none());
        let kept = store.claim_purge(at("2026-12-06T02:00:00Z")).expect("le lendemain à 2 h");
        // Effacement en échec : retenté, mais pas à chaque envoi.
        store.purge.lock().unwrap().kept = kept;
        assert!(store.claim_purge(at("2026-12-06T02:00:59Z")).is_none());
        assert_eq!(store.claim_purge(at("2026-12-06T02:01:00Z")), Some(kept));
        assert!(store.claim_purge(at("2026-12-06T02:02:00Z")).is_none(), "réussi");
    }

    /// Le sel du lendemain est préparé à partir de 18 h UTC, une fois, et sert dès minuit.
    #[test]
    fn tomorrow_is_ready_before_midnight() {
        let store = SaltStore::default();
        let tomorrow: NaiveDate = "2026-12-06".parse().unwrap();
        assert_eq!(store.to_prepare(at("2026-12-05T00:10:00Z")), None);
        assert_eq!(store.to_prepare(at("2026-12-05T17:59:59Z")), None);
        assert_eq!(store.to_prepare(at("2026-12-05T18:00:00Z")), Some(tomorrow));
        store.remember(tomorrow, Some([3; 32]));
        assert_eq!(store.to_prepare(at("2026-12-05T23:59:59Z")), None, "déjà prêt");
        assert_eq!(store.cached(tomorrow, at("2026-12-06T00:00:00Z")), Some(Some([3; 32])));
        assert_eq!(store.to_prepare(at("2026-12-06T00:00:00Z")), None);
        assert_eq!(store.to_prepare(at("2026-12-06T18:00:00Z")), Some("2026-12-07".parse().unwrap()));
    }

    #[test]
    fn expired_salts_leave_memory() {
        let store = SaltStore::default();
        store.remember("2026-12-04".parse().unwrap(), Some([1; 32]));
        store.remember("2026-12-05".parse().unwrap(), Some([2; 32]));
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        assert_eq!(store.cached(day("2026-12-04"), at("2026-12-05T01:00:00Z")), Some(Some([1; 32])));
        assert_eq!(store.cached(day("2026-12-04"), at("2026-12-05T02:00:00Z")), None, "oublié à 2 h");
        assert_eq!(store.salts.read().unwrap().len(), 1);
        assert_eq!(store.cached(day("2026-12-05"), at("2026-12-05T02:00:00Z")), Some(Some([2; 32])));
    }
}
