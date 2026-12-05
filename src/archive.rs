//! Conservation des données d’audience. Une journée est agrégée et purgée dans la même transaction.

use std::{collections::HashSet, time::Duration};

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use deadpool_postgres::{Pool, Transaction};

use crate::error::AppError;
use crate::meta::persons;
use crate::store::pg::archive;
use crate::store::{ProjectScope, day_start};

const DAYS_PER_RUN: usize = 7;

pub async fn run_periodically(pool: Pool) {
    // Laisser démarrer l’ingestion avant de prendre des verrous de maintenance.
    let mut interval =
        tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(60), Duration::from_secs(3600));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        match run(&pool, Utc::now()).await {
            Ok(days) if days > 0 => tracing::info!(days, "journées d’audience archivées"),
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "archivage des données d’audience"),
        }
    }
}

pub async fn run(pool: &Pool, now: DateTime<Utc>) -> Result<usize, AppError> {
    let mut client = pool.get().await?;
    let projects = client.query("SELECT id FROM projects ORDER BY id", &[]).await?;
    let mut total = 0;
    for row in projects {
        let project: i64 = row.get(0);
        for _ in 0..DAYS_PER_RUN {
            let tx = client.transaction().await?;
            let Some(row) = tx.query_opt(
                "SELECT timezone, audience_retention_days FROM projects WHERE id = $1 FOR NO KEY UPDATE SKIP LOCKED",
                &[&project],
            ).await? else { break };
            let timezone: String = row.get(0);
            let tz = timezone.parse::<Tz>().unwrap_or(chrono_tz::UTC);
            let days: i32 = row.get(1);
            let cutoff = now.with_timezone(&tz).date_naive() - chrono::Duration::days(i64::from(days));
            let closed = now - chrono::Duration::hours(26);
            let scope = ProjectScope { id: project, tz };
            let Some(day) = archive::next_day(&*tx, &scope, cutoff, closed).await? else {
                break;
            };
            archive::archive_day(&*tx, &scope, day).await?;
            if let Some(before) = day_start(cutoff, tz) {
                persons::purge_inactive(&*tx, project, before).await?;
            }
            tx.commit().await?;
            total += 1;
        }
    }
    Ok(total)
}

/// Les imports datés prennent le verrou partagé du projet avant de vérifier les jours clos.
pub async fn sealed_days(
    tx: &Transaction<'_>,
    project: i64,
    days: Vec<NaiveDate>,
) -> Result<HashSet<NaiveDate>, AppError> {
    tx.query_one("SELECT id FROM projects WHERE id = $1 AND archived_at IS NULL FOR SHARE", &[&project]).await?;
    let rows = tx
        .query("SELECT day FROM audience_archive_days WHERE project_id = $1 AND day = ANY($2)", &[&project, &days])
        .await?;
    Ok(rows.iter().map(|row| row.get(0)).collect())
}
