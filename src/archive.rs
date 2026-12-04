//! Conservation des données d’audience. Une journée est agrégée et purgée dans la même transaction.

use std::{collections::HashSet, time::Duration};

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use deadpool_postgres::{Pool, Transaction};

use crate::error::AppError;

pub(crate) const CUSTOM_EVENT: &str = "e.kind = 1 AND NOT COALESCE(
    (e.name IN ('outlink', 'download') AND e.props ? 'target_host')
    OR (e.name = 'matomo_goal' AND e.props ? 'goal_id'), false)";

/// Même ordre et mêmes définitions pour les données détaillées et les journées archivées.
pub(crate) const METRICS: &str = "COUNT(*) AS sessions, COUNT(DISTINCT s.visitor_id) AS visitors,
    COALESCE(SUM(s.pageviews), 0) AS pageviews, COALESCE(SUM(s.events), 0) AS events,
    COUNT(*) FILTER (WHERE s.pageviews <= 1) AS bounces,
    COALESCE(SUM(EXTRACT(EPOCH FROM (s.last_at - s.started_at))), 0)::float8 AS seconds";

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
            let Some(row) = tx
                .query_opt(
                    "SELECT day FROM sessions WHERE project_id = $1 AND day < $2 GROUP BY day
                  HAVING MAX(last_at) < $3 ORDER BY day LIMIT 1",
                    &[&project, &cutoff, &closed],
                )
                .await?
            else {
                break;
            };
            let day: NaiveDate = row.get(0);
            archive_day(&tx, project, day).await?;
            tx.execute(
                "DELETE FROM visitors WHERE project_id = $1 AND last_seen < ($2::date::timestamp AT TIME ZONE $3)",
                &[&project, &cutoff, &tz.name()],
            )
            .await?;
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

async fn archive_day(tx: &Transaction<'_>, project: i64, day: NaiveDate) -> Result<(), AppError> {
    tx.execute(
        &format!("INSERT INTO audience_archive_days (project_id, day, sessions, visitors, pageviews, events, bounces, seconds)
                  SELECT $1, $2, {METRICS} FROM sessions s WHERE s.project_id = $1 AND s.day = $2"),
        &[&project, &day],
    ).await?;
    tx.execute(
        "INSERT INTO audience_archive_breakdowns (project_id, day, dimension, label, visitors, sessions, pageviews, bounces, hits)
         SELECT $1, $2, d.dimension, d.label, COUNT(DISTINCT s.visitor_id), COUNT(*), COALESCE(SUM(s.pageviews), 0),
                COUNT(*) FILTER (WHERE s.pageviews <= 1), 0
           FROM sessions s
           CROSS JOIN LATERAL (VALUES
             ('channel', s.channel::text), ('referrer', COALESCE(s.referrer_host, '')),
             ('utm_source', COALESCE(s.utm_source, '')), ('utm_medium', COALESCE(s.utm_medium, '')),
             ('utm_campaign', COALESCE(s.utm_campaign, '')), ('device', s.device::text),
             ('browser', s.browser), ('os', s.os), ('lang', COALESCE(s.lang, '')),
             ('entry', s.entry_path), ('exit', s.exit_path)
           ) d(dimension, label)
          WHERE s.project_id = $1 AND s.day = $2
          GROUP BY d.dimension, d.label", &[&project, &day],
    ).await?;
    let bounds = tx
        .query_one(
            "SELECT MIN(started_at), MAX(last_at) FROM sessions WHERE project_id = $1 AND day = $2",
            &[&project, &day],
        )
        .await?;
    let start: DateTime<Utc> = bounds.get(0);
    let end: DateTime<Utc> = bounds.get(1);
    tx.execute(
        &format!("INSERT INTO audience_archive_breakdowns (project_id, day, dimension, label, visitors, sessions, pageviews, bounces, hits)
         SELECT $1, $2, d.dimension, d.label, COUNT(DISTINCT e.visitor_id), COUNT(DISTINCT e.session_id), 0, 0, COUNT(*)
           FROM events e JOIN sessions s ON s.project_id = e.project_id AND s.id = e.session_id
           CROSS JOIN LATERAL (VALUES
             ('page', CASE WHEN e.kind = 0 THEN e.path END),
             ('event', CASE WHEN e.kind = 1 THEN COALESCE(e.name, '') END),
             ('custom_event', CASE WHEN {CUSTOM_EVENT} THEN COALESCE(e.name, '') END)
           ) d(dimension, label)
          WHERE s.project_id = $1 AND s.day = $2 AND e.ts BETWEEN $3 AND $4 AND d.label IS NOT NULL
          GROUP BY d.dimension, d.label"), &[&project, &day, &start, &end],
    ).await?;
    tx.execute(
        "DELETE FROM events e USING sessions s
          WHERE s.project_id = $1 AND s.day = $2 AND e.project_id = s.project_id AND e.session_id = s.id
            AND e.ts BETWEEN $3 AND $4",
        &[&project, &day, &start, &end],
    )
    .await?;
    tx.execute("DELETE FROM sessions WHERE project_id = $1 AND day = $2", &[&project, &day]).await?;
    Ok(())
}
