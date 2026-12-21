//! Migration 0009 « étendre », étape Rust lourde et reprenable :
//! 1. DDL (`migrations/0009_etendre.sql`) : anciennes tables renommées en `*_v1`, nouveau schéma ;
//! 2. partitions des nouvelles tables pour chaque mois présent, le mois courant et le suivant ;
//! 3. copie mois par mois, une transaction par mois ;
//! 4. index secondaires d'`events` et de `sessions`, construits d'un bloc après la copie ;
//! 5. personnes et identifiants distincts ;
//! 6. libellés des journées archivées ;
//! 7. rapport de comptes dans `migration_report` ;
//! 8. statistiques du planificateur.
//!
//! L'avancement est noté dans `schema_migrations.progress`, dans la transaction de chaque tranche.

use chrono::{DateTime, NaiveDate, Utc};
use deadpool_postgres::{Client, Transaction};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use tokio_postgres::error::SqlState;

use super::{DDL_LOCK_TIMEOUT, LOCK_ATTEMPTS, LOCK_RETRY_DELAY, lock_timeout_message};
use crate::db::{month_of, months_between, next_month};
use crate::error::AppError;
use crate::store::pg::{partitions, v1};

const VERSION: i32 = 9;
const DDL: &str = include_str!("../../migrations/0009_etendre.sql");

/// Index secondaires, construits après la copie : un index rempli d'un bloc est plus compact et
/// plus vite construit qu'un index entretenu ligne à ligne pendant la copie (architecture § 3.7).
/// L'index par visite d'`events` n'est plus construit : la migration 0015 le retire (mesures de
/// l'étape 5a-4c).
const INDEXES: &str = "
    CREATE INDEX IF NOT EXISTS events_actor_idx ON events (project_id, actor_id, ts);
    CREATE INDEX IF NOT EXISTS sessions_actor_idx ON sessions (project_id, actor_id, anchor_at DESC);";

/// Essai de reprise : nombre de mois copiés après lequel l'étape s'arrête en erreur, comme si
/// le processus avait été interrompu. Sert aux tests d'intégration seulement.
const TEST_STOP_AFTER: &str = "SYNALYSE_TEST_0009_STOP_AFTER";

pub fn run(client: &mut Client) -> BoxFuture<'_, Result<(), AppError>> {
    Box::pin(run_steps(client))
}

async fn progress(client: &Client) -> Result<Option<Value>, AppError> {
    Ok(client
        .query_opt("SELECT progress FROM schema_migrations WHERE version = $1", &[&VERSION])
        .await?
        .map(|row| row.get(0)))
}

fn instant(day: NaiveDate) -> DateTime<Utc> {
    day.and_time(chrono::NaiveTime::MIN).and_utc()
}

/// Une tranche de la migration : sans délai d'exécution, même si le rôle propriétaire en a un.
async fn slice(client: &mut Client) -> Result<Transaction<'_>, AppError> {
    let tx = client.transaction().await?;
    tx.batch_execute("SET LOCAL statement_timeout = 0").await?;
    Ok(tx)
}

/// Taille sur disque des tables à copier, pour que l'exploitant sache quelle place prévoir.
async fn announce_sizes(client: &Client, suffix: &str) -> Result<(), AppError> {
    let mut total = 0;
    for table in ["events", "sessions", "visitors"] {
        total += v1::total_size(&***client, &format!("{table}{suffix}")).await?;
    }
    let mib = |bytes: i64| bytes / (1 << 20);
    tracing::info!(
        tables_mio = mib(total),
        espace_libre_conseille_mio = mib(total * 2),
        "0009 : volume des anciennes tables (events, sessions, visitors) ; la copie écrit des tables \
         environ 1,5 fois plus grosses et garde les anciennes : prévoir au moins le double en espace libre, \
         journal (WAL) compris"
    );
    Ok(())
}

/// Mois à copier : ceux des partitions des anciennes tables, lus dans le catalogue, ou, à défaut,
/// ceux qui séparent le premier et le dernier instant présents.
async fn months_to_copy(client: &Client) -> Result<Vec<NaiveDate>, AppError> {
    let mut months = Vec::new();
    match v1::partition_bounds(&***client).await? {
        Some(bounds) => {
            for (start, end) in bounds {
                let last = end - chrono::Duration::microseconds(1);
                months.extend(months_between(start.date_naive(), last.date_naive()));
            }
        }
        None => {
            if let Some((first, last)) = v1::time_span(&***client).await? {
                months.extend(months_between(first.date_naive(), last.date_naive()));
            }
        }
    }
    months.sort();
    months.dedup();
    Ok(months)
}

async fn run_steps(client: &mut Client) -> Result<(), AppError> {
    let started = std::time::Instant::now();
    let mut state = match progress(client).await? {
        Some(state) => {
            tracing::info!("0009 : reprise d'une migration interrompue");
            announce_sizes(client, "_v1").await?;
            state
        }
        None => {
            announce_sizes(client, "").await?;
            let mut attempt = 1;
            loop {
                let tx = client.transaction().await?;
                // Un serveur encore connecté retient les anciennes tables : on échoue vite au lieu
                // de bloquer derrière lui toutes les requêtes suivantes.
                tx.batch_execute(&format!("SET LOCAL lock_timeout = '{DDL_LOCK_TIMEOUT}'")).await?;
                match tx.batch_execute(DDL).await {
                    Ok(()) => {
                        tx.execute(
                            "INSERT INTO schema_migrations (version, name, heavy, completed, progress)
                             VALUES ($1, 'etendre', true, false, '{}')",
                            &[&VERSION],
                        )
                        .await?;
                        tx.commit().await?;
                        break;
                    }
                    // Un ANALYZE automatique sur des tables tout juste chargées peut interbloquer
                    // le renommage : la transaction n'a rien changé, elle est rejouée.
                    Err(e) if e.code() == Some(&SqlState::T_R_DEADLOCK_DETECTED) && attempt < LOCK_ATTEMPTS => {
                        drop(tx);
                        tracing::warn!(essai = attempt, "0009 : interblocage pendant le renommage, nouvel essai");
                        attempt += 1;
                        tokio::time::sleep(LOCK_RETRY_DELAY).await;
                    }
                    Err(e) => {
                        let what = "migration 9, renommage des anciennes tables";
                        let detail = match e.as_db_error() {
                            Some(db) => format!("{} ({})", db.message(), db.code().code()),
                            None => e.to_string(),
                        };
                        return Err(AppError::Internal(
                            lock_timeout_message(&e, what).unwrap_or_else(|| format!("{what} : {detail}")),
                        ));
                    }
                }
            }
            tracing::info!("0009 : anciennes tables renommées en *_v1, nouveau schéma créé");
            json!({})
        }
    };

    let today = Utc::now().date_naive();
    let data_months = months_to_copy(client).await?;
    let mut all_months = data_months.clone();
    all_months.extend(months_between(today, next_month(month_of(today))));
    all_months.sort();
    all_months.dedup();
    for month in &all_months {
        partitions::ensure(client, *month).await?;
    }

    let stop_after = std::env::var(TEST_STOP_AFTER).ok().and_then(|n| n.parse::<usize>().ok());
    let mut copied = 0;
    for month in &data_months {
        let key = month.format("%Y-%m").to_string();
        let done = state["mois"].as_array().is_some_and(|list| list.iter().any(|m| m.as_str() == Some(&key)));
        if done {
            continue;
        }
        if stop_after.is_some_and(|n| copied >= n) {
            return Err(AppError::Internal(format!("0009 : arrêt demandé par {TEST_STOP_AFTER} après {copied} mois")));
        }
        let (start, end) = (instant(*month), instant(next_month(*month)));
        let tx = slice(client).await?;
        let sessions = v1::copy_sessions(&*tx, start, end).await?;
        let events = v1::copy_events(&*tx, start, end).await?;
        tx.execute(
            "UPDATE schema_migrations
                SET progress = jsonb_set(progress, '{mois}', COALESCE(progress -> 'mois', '[]') || to_jsonb($2::text))
              WHERE version = $1",
            &[&VERSION, &key],
        )
        .await?;
        tx.commit().await?;
        copied += 1;
        tracing::info!(mois = %key, sessions, events, "0009 : mois copié");
    }

    if state.get("index").is_none() {
        let index_started = std::time::Instant::now();
        let tx = slice(client).await?;
        tx.batch_execute(INDEXES).await?;
        mark(&tx, json!({ "index": true })).await?;
        tx.commit().await?;
        tracing::info!(seconds = index_started.elapsed().as_secs_f64(), "0009 : index secondaires construits");
    }

    if state.get("personnes").is_none() {
        let tx = slice(client).await?;
        let collisions = v1::copy_persons(&*tx).await?;
        mark(&tx, json!({ "personnes": { "collisions": collisions } })).await?;
        tx.commit().await?;
        tracing::info!(collisions, "0009 : personnes et identifiants distincts copiés");
        state["personnes"] = json!({ "collisions": collisions });
    }

    if state.get("archives").is_none() {
        let tx = slice(client).await?;
        let (renamed, split) = v1::rename_archive_labels(&*tx).await?;
        mark(&tx, json!({ "archives": { "renommés": renamed, "scindés": split } })).await?;
        tx.commit().await?;
        tracing::info!(renamed, split, "0009 : libellés archivés renommés");
        state["archives"] = json!({ "renommés": renamed, "scindés": split });
    }

    if state.get("rapport").is_none() {
        let count = |path: &[&str]| path.iter().fold(&state, |v, key| &v[*key]).as_u64().unwrap_or(0);
        let archive = (count(&["archives", "renommés"]), count(&["archives", "scindés"]));
        let collisions = count(&["personnes", "collisions"]);
        let tx = slice(client).await?;
        v1::write_report(&*tx, VERSION, archive, collisions).await?;
        mark(&tx, json!({ "rapport": true })).await?;
        tx.commit().await?;
    }

    client.batch_execute("ANALYZE events; ANALYZE sessions; ANALYZE persons; ANALYZE person_distinct_ids").await?;
    client
        .execute("UPDATE schema_migrations SET completed = true, applied_at = now() WHERE version = $1", &[&VERSION])
        .await?;
    tracing::info!(seconds = started.elapsed().as_secs_f64(), "0009 : migration terminée");
    Ok(())
}

async fn mark(tx: &Transaction<'_>, patch: Value) -> Result<(), AppError> {
    tx.execute("UPDATE schema_migrations SET progress = progress || $2 WHERE version = $1", &[&VERSION, &patch])
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ddl_renames_before_creating() {
        let rename = DDL.find("RENAME TO").unwrap();
        assert!(rename < DDL.find("CREATE TABLE events").unwrap());
        for ddl in [DDL, INDEXES] {
            assert!(!ddl.contains("(project_id, name, ts)"), "pas d'index sur le nom (architecture § 3.7)");
        }
        // Les index secondaires attendent la fin de la copie.
        assert!(!DDL.contains("CREATE INDEX events_") && !DDL.contains("CREATE INDEX sessions_"));
        assert_eq!(INDEXES.matches("CREATE INDEX IF NOT EXISTS").count(), 2);
        assert!(!INDEXES.contains("session_id"), "plus d'index par visite sur les événements (0015)");
    }
}
