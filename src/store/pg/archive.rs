//! Conservation : agrégation d'une journée locale, puis purge de son détail, dans la même transaction.

use chrono::{DateTime, NaiveDate, Utc};
use tokio_postgres::GenericClient;

use super::audience::{Dimension, METRICS};
use crate::error::AppError;
use crate::store::{DayRange, ProjectScope, day_start};

/// Première journée locale antérieure à `cutoff` dont toutes les visites sont closes avant `closed`.
pub async fn next_day(
    client: &impl GenericClient,
    scope: &ProjectScope,
    cutoff: NaiveDate,
    closed: DateTime<Utc>,
) -> Result<Option<NaiveDate>, AppError> {
    let Some(before) = day_start(cutoff, scope.tz) else {
        return Ok(None);
    };
    Ok(client
        .query_opt(
            "SELECT (anchor_at AT TIME ZONE $4)::date AS day FROM sessions
              WHERE project_id = $1 AND anchor_at < $2
              GROUP BY day HAVING MAX(last_at) < $3 ORDER BY day LIMIT 1",
            &[&scope.id, &before, &closed, &scope.tz.name()],
        )
        .await?
        .map(|row| row.get(0)))
}

/// Agrège une journée (totaux et ventilations), puis supprime ses visites et leurs événements.
pub async fn archive_day(client: &impl GenericClient, scope: &ProjectScope, day: NaiveDate) -> Result<(), AppError> {
    let range = DayRange::new(day, day, scope.tz).ok_or_else(|| AppError::Internal(format!("jour {day} invalide")))?;
    let project = scope.id;
    let anchor = "s.project_id = $1 AND s.anchor_at >= $3 AND s.anchor_at < $4";
    client
        .execute(
            &format!(
                "INSERT INTO audience_archive_days (project_id, day, sessions, visitors, pageviews, events, bounces,
                                                   seconds, actions)
                 SELECT $1, $2, {METRICS} FROM sessions s WHERE {anchor}"
            ),
            &[&project, &day, &range.start, &range.end],
        )
        .await?;
    let dims: Vec<String> =
        Dimension::session_dims().iter().map(|(name, expr)| format!("('{name}', {expr})")).collect();
    client
        .execute(
            &format!(
                "INSERT INTO audience_archive_breakdowns (project_id, day, dimension, label, visitors, sessions,
                                                         pageviews, bounces, hits)
                 SELECT $1, $2, d.dimension, d.label, COUNT(DISTINCT s.actor_id), COUNT(*),
                        COALESCE(SUM(s.pageviews), 0), COUNT(*) FILTER (WHERE s.pageviews <= 1), 0
                   FROM sessions s CROSS JOIN LATERAL (VALUES {}) d(dimension, label)
                  WHERE {anchor}
                  GROUP BY d.dimension, d.label",
                dims.join(", ")
            ),
            &[&project, &day, &range.start, &range.end],
        )
        .await?;
    let bounds = client
        .query_one(
            "SELECT MIN(started_at), MAX(last_at) FROM sessions s WHERE s.project_id = $1 AND s.anchor_at >= $2
                AND s.anchor_at < $3",
            &[&project, &range.start, &range.end],
        )
        .await?;
    let (Some(first), Some(last)): (Option<DateTime<Utc>>, Option<DateTime<Utc>>) = (bounds.get(0), bounds.get(1))
    else {
        return Ok(());
    };
    let labels: Vec<String> = [Dimension::Page, Dimension::Event, Dimension::CustomEvent]
        .iter()
        .map(|dim| {
            let (label, predicate) = dim.event_sql().expect("dimension d'événement");
            format!("('{}', CASE WHEN {predicate} THEN {label} END)", dim.name())
        })
        .collect();
    client
        .execute(
            &format!(
                "INSERT INTO audience_archive_breakdowns (project_id, day, dimension, label, visitors, sessions,
                                                         pageviews, bounces, hits)
                 SELECT $1, $2, d.dimension, d.label, COUNT(DISTINCT s.actor_id), COUNT(DISTINCT e.session_id), 0, 0,
                        COUNT(*)
                   FROM events e JOIN sessions s ON s.project_id = e.project_id AND s.id = e.session_id
                   CROSS JOIN LATERAL (VALUES {}) d(dimension, label)
                  WHERE {anchor} AND e.project_id = $1 AND e.ts BETWEEN $5 AND $6 AND d.label IS NOT NULL
                  GROUP BY d.dimension, d.label",
                labels.join(", ")
            ),
            &[&project, &day, &range.start, &range.end, &first, &last],
        )
        .await?;
    client
        .execute(
            "DELETE FROM events e USING sessions s
              WHERE s.project_id = $1 AND s.anchor_at >= $2 AND s.anchor_at < $3
                AND e.project_id = s.project_id AND e.session_id = s.id AND e.ts BETWEEN $4 AND $5",
            &[&project, &range.start, &range.end, &first, &last],
        )
        .await?;
    client
        .execute(
            "DELETE FROM sessions WHERE project_id = $1 AND anchor_at >= $2 AND anchor_at < $3",
            &[&project, &range.start, &range.end],
        )
        .await?;
    Ok(())
}
