//! Effacement par tranches : les données d'un site supprimé (tâche `projects_purge`), les visites et les événements d'une
//! personne (tâche `people_purge`).

use chrono::{DateTime, Utc};
use tokio_postgres::GenericClient;

use super::people::ActorSet;
use crate::error::AppError;

/// Lignes effacées par table et par tranche. Celles du même instant que la dernière partent avec elle.
const CHUNK: i64 = 10_000;

/// Tables partitionnées, lues dans l'ordre de leur clé primaire : (table, instant).
const TIMED: [(&str, &str); 2] = [("events", "ts"), ("sessions", "anchor_at")];

/// Autres tables qui grandissent avec les visites. Les définitions, les jetons et les accès, peu
/// nombreux, partent avec la ligne du projet (`ON DELETE CASCADE`).
const OTHERS: [&str; 7] = [
    "person_overrides",
    "person_distinct_ids",
    "persons",
    "groups",
    "audience_archive_breakdowns",
    "audience_archive_days",
    "matomo_imported_visits",
];

/// Efface une tranche des données du projet et rend le nombre de lignes ; 0 : il n'en reste plus.
/// Un petit site tient dans une seule tranche.
pub async fn chunk(client: &impl GenericClient, project: i64) -> Result<u64, AppError> {
    let mut total = 0;
    for (table, instant) in TIMED {
        let last: Option<DateTime<Utc>> = client
            .query_opt(
                &format!(
                    "SELECT {instant} FROM {table} WHERE project_id = $1 ORDER BY {instant} OFFSET {} LIMIT 1",
                    CHUNK - 1
                ),
                &[&project],
            )
            .await?
            .map(|row| row.get(0));
        total += client
            .execute(
                &format!(
                    "DELETE FROM {table} WHERE project_id = $1 AND {instant} <= COALESCE($2::timestamptz, 'infinity')"
                ),
                &[&project, &last],
            )
            .await?;
        if total >= CHUNK as u64 {
            return Ok(total);
        }
    }
    for table in OTHERS {
        total += client
            .execute(
                &format!(
                    "DELETE FROM {table} WHERE ctid = ANY (ARRAY(
                         SELECT ctid FROM {table} WHERE project_id = $1 LIMIT {CHUNK}))"
                ),
                &[&project],
            )
            .await?;
        if total >= CHUNK as u64 {
            return Ok(total);
        }
    }
    Ok(total)
}

/// Visites d'une personne effacées par tranche, avec tous leurs événements.
const VISITS: i64 = 200;

/// Efface une tranche de ce qu'une personne a fait, et rend le nombre d'événements et de visites ; zéro : il n'en reste
/// plus. Tout ce qui est sous ses numéros part, quelle que soit sa date : ce qu'elle fait après sa demande s'écrit sous un
/// autre (`erasures::pending`).
pub async fn person_chunk(client: &impl GenericClient, project: i64, set: &ActorSet) -> Result<(u64, u64), AppError> {
    let (old, session): (Vec<i64>, Vec<i64>) = set.visits.iter().copied().unzip();
    let visits = client
        .query(
            "SELECT id, LEAST(anchor_at, started_at), GREATEST(anchor_at, last_at), anchor_at FROM sessions
              WHERE project_id = $1 AND actor_id = ANY($2) ORDER BY anchor_at LIMIT $3",
            &[&project, &set.actors, &VISITS],
        )
        .await?;
    if !visits.is_empty() {
        let ids: Vec<i64> = visits.iter().map(|row| row.get(0)).collect();
        let anchors: Vec<DateTime<Utc>> = visits.iter().map(|row| row.get(3)).collect();
        let first: Option<DateTime<Utc>> = visits.iter().map(|row| row.get(1)).min();
        let last: Option<DateTime<Utc>> = visits.iter().map(|row| row.get(2)).max();
        let all: Vec<i64> = set.actors.iter().chain(&old).copied().collect();
        let events = client
            .execute(
                "DELETE FROM events WHERE project_id = $1 AND actor_id = ANY($2) AND ts BETWEEN $3 AND $4
                    AND session_id = ANY($5)",
                &[&project, &all, &first, &last, &ids],
            )
            .await?;
        let sessions = client
            .execute(
                "DELETE FROM sessions s USING unnest($2::timestamptz[], $3::bigint[]) AS gone(anchor_at, id)
                  WHERE s.project_id = $1 AND s.anchor_at = gone.anchor_at AND s.id = gone.id",
                &[&project, &anchors, &ids],
            )
            .await?;
        return Ok((events, sessions));
    }
    // Événements hors visite, ou dont la visite n'est plus là.
    let last: Option<DateTime<Utc>> = client
        .query_opt(
            "SELECT ts FROM events WHERE project_id = $1 AND actor_id = ANY($2) ORDER BY ts OFFSET $3 LIMIT 1",
            &[&project, &set.actors, &(CHUNK - 1)],
        )
        .await?
        .map(|row| row.get(0));
    let mut events = client
        .execute(
            "DELETE FROM events
              WHERE project_id = $1 AND actor_id = ANY($2) AND ts <= COALESCE($3::timestamptz, 'infinity')",
            &[&project, &set.actors, &last],
        )
        .await?;
    if events == 0 && !old.is_empty() {
        events = client
            .execute(
                "DELETE FROM events e USING unnest($2::bigint[], $3::bigint[]) AS gone(actor, session)
                  WHERE e.project_id = $1 AND e.actor_id = gone.actor AND e.session_id = gone.session",
                &[&project, &old, &session],
            )
            .await?;
    }
    Ok((events, 0))
}
