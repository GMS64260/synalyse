//! Conservation : agrégation d'une journée locale, puis purge de son détail, dans la même transaction.

use chrono::{DateTime, NaiveDate, Utc};
use tokio_postgres::GenericClient;

use super::audience::{Dimension, METRICS};
use crate::error::AppError;
use crate::store::{DayRange, ProjectScope, QueryContext, day_start};

/// Première journée locale antérieure à `cutoff` à archiver : celle de la plus ancienne visite
/// expirée, ou d'un événement sans visite plus ancien encore. La journée d'une visite attend que
/// toutes ses visites soient closes avant `closed`.
///
/// Chaque recherche est bornée à une journée, pas à tout le détail expiré :
/// - la plus ancienne visite vient de la clé `(project_id, anchor_at, id)`, en un accès ;
/// - sous le début de sa journée, il ne reste que des événements sans visite et des lignes
///   supprimées pas encore nettoyées : les visites antérieures sont déjà archivées, et un
///   événement ne précède jamais le début de sa visite. Le parcours de la clé primaire s'arrête
///   au premier.
///
/// Les jours sont calculés par `DayRange`, comme dans `archive_day` : la journée choisie contient
/// toujours ce qui l'a fait choisir.
pub async fn next_day(
    client: &impl GenericClient,
    scope: &ProjectScope,
    cutoff: NaiveDate,
    closed: DateTime<Utc>,
) -> Result<Option<NaiveDate>, AppError> {
    let Some(before) = day_start(cutoff, scope.tz) else {
        return Ok(None);
    };
    let first: Option<DateTime<Utc>> = client
        .query_one(
            "SELECT min(anchor_at) FROM sessions WHERE project_id = $1 AND anchor_at < $2",
            &[&scope.id, &before],
        )
        .await?
        .get(0);
    let first = match first {
        Some(anchor) => {
            let day = anchor.with_timezone(&scope.tz).date_naive();
            let range =
                DayRange::new(day, day, scope.tz).ok_or_else(|| AppError::Internal(format!("jour {day} invalide")))?;
            Some((day, range))
        }
        None => None,
    };
    let below = first.as_ref().map_or(before, |(_, range)| range.start.min(before));
    let sessionless: Option<DateTime<Utc>> = client
        .query_one(
            "SELECT min(ts) FROM events WHERE project_id = $1 AND ts < $2 AND session_id IS NULL",
            &[&scope.id, &below],
        )
        .await?
        .get(0);
    if let Some(ts) = sessionless {
        return Ok(Some(ts.with_timezone(&scope.tz).date_naive()));
    }
    let Some((day, range)) = first else {
        return Ok(None);
    };
    let done: bool = client
        .query_one(
            "SELECT COALESCE(MAX(last_at) < $4, true) FROM sessions
              WHERE project_id = $1 AND anchor_at >= $2 AND anchor_at < $3",
            &[&scope.id, &range.start, &range.end, &closed],
        )
        .await?
        .get(0);
    Ok(done.then_some(day))
}

/// Ce qu'`archive_day` a fait d'une journée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Archived {
    /// La journée avait des visites : elle est archivée (et scellée pour les imports).
    pub sessions: bool,
    /// Événements sans visite supprimés.
    pub events: u64,
    /// Lignes supprimées en tout (visites, leurs événements, événements sans visite).
    pub rows: u64,
}

/// Agrège une journée (totaux et ventilations), puis supprime ses visites, leurs événements et
/// les événements sans visite du jour. Les rapports d'audience ne lisent que les visites et leurs
/// événements : un événement sans visite est purgé sans entrer dans l'archive, et une journée qui
/// n'a que de tels événements n'est pas archivée (rien à y compter, rien à sceller).
///
/// Une journée déjà archivée peut revenir quand le fuseau du projet a changé (des visites
/// rangées hier dans le lendemain tombent aujourd'hui dans ce jour) : ses comptes s'ajoutent à
/// ceux de l'archive. Les visiteurs uniques de ce jour deviennent alors une estimation majorée.
///
/// L'archive n'a pas de fin : en mode sans bandeau, elle ne garde que ce que le mode montre, et un jour
/// de moins de cinq visites n'y laisse que ses totaux. Ses répartitions décriraient ses rares visiteurs.
pub async fn archive_day(
    client: &impl GenericClient,
    scope: &QueryContext,
    day: NaiveDate,
) -> Result<Archived, AppError> {
    let range = DayRange::new(day, day, scope.tz).ok_or_else(|| AppError::Internal(format!("jour {day} invalide")))?;
    let project = scope.id;
    let anchor = "s.project_id = $1 AND s.anchor_at >= $3 AND s.anchor_at < $4";
    let archived = client
        .query_opt(
            &format!(
                "INSERT INTO audience_archive_days AS a (project_id, day, sessions, visitors, pageviews, events,
                                                        bounces, seconds, actions)
                 SELECT $1, $2, {METRICS} FROM sessions s WHERE {anchor} HAVING COUNT(*) > 0
                 ON CONFLICT (project_id, day) DO UPDATE SET
                     sessions = a.sessions + EXCLUDED.sessions, visitors = a.visitors + EXCLUDED.visitors,
                     pageviews = a.pageviews + EXCLUDED.pageviews, events = a.events + EXCLUDED.events,
                     bounces = a.bounces + EXCLUDED.bounces, seconds = a.seconds + EXCLUDED.seconds,
                     actions = a.actions + EXCLUDED.actions
                 RETURNING sessions"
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
        let events = delete_sessionless(client, project, &range).await?;
        return Ok(Archived { sessions: false, events, rows: events });
    };
    if archived.is_some_and(|row| !scope.hides(row.get(0))) {
        let dims: Vec<String> =
            Dimension::session_dims(scope.exempt).map(|(name, expr)| format!("('{name}', {expr})")).collect();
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
                     SELECT $1, $2, d.dimension, d.label, COUNT(DISTINCT s.actor_id), COUNT(DISTINCT e.session_id),
                            0, 0, COUNT(*)
                       FROM events e JOIN sessions s ON s.project_id = e.project_id AND s.id = e.session_id
                       CROSS JOIN LATERAL (VALUES {}) d(dimension, label)
                      WHERE {anchor} AND e.project_id = $1 AND e.ts BETWEEN $5 AND $6 AND d.label IS NOT NULL
                      GROUP BY d.dimension, d.label",
                    labels.join(", ")
                ),
                &[&project, &day, &range.start, &range.end, &first, &last],
            )
            .await?;
    }
    let session_events = client
        .execute(
            "DELETE FROM events e USING sessions s
              WHERE s.project_id = $1 AND s.anchor_at >= $2 AND s.anchor_at < $3
                AND e.project_id = s.project_id AND e.session_id = s.id AND e.ts BETWEEN $4 AND $5",
            &[&project, &range.start, &range.end, &first, &last],
        )
        .await?;
    let sessions = client
        .execute(
            "DELETE FROM sessions WHERE project_id = $1 AND anchor_at >= $2 AND anchor_at < $3",
            &[&project, &range.start, &range.end],
        )
        .await?;
    let events = delete_sessionless(client, project, &range).await?;
    Ok(Archived { sessions: true, events, rows: session_events + sessions + events })
}

/// Événements sans visite d'une journée : parcours de la clé primaire sur la journée, où il ne
/// reste que ceux-là une fois les visites purgées. Un index partiel sur `session_id IS NULL`
/// viendra avec les événements serveur (5b), construit partition par partition.
async fn delete_sessionless(client: &impl GenericClient, project: i64, range: &DayRange) -> Result<u64, AppError> {
    Ok(client
        .execute(
            "DELETE FROM events WHERE project_id = $1 AND ts >= $2 AND ts < $3 AND session_id IS NULL",
            &[&project, &range.start, &range.end],
        )
        .await?)
}

/// Journées déjà archivées parmi `days`, lues sans verrou : un import n'y écrira pas et ne
/// demande pas leurs mois. La vérification qui fait foi est refaite sous verrou (`sealed_days`).
pub async fn archived_days(
    client: &impl GenericClient,
    project: i64,
    days: &[NaiveDate],
) -> Result<std::collections::HashSet<NaiveDate>, AppError> {
    let rows = client
        .query("SELECT day FROM audience_archive_days WHERE project_id = $1 AND day = ANY($2)", &[&project, &days])
        .await?;
    Ok(rows.iter().map(|row| row.get(0)).collect())
}
