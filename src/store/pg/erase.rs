//! Effacement des données d'un site supprimé, par tranches (tâche `projects_purge`).

use chrono::{DateTime, Utc};
use tokio_postgres::GenericClient;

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
