//! Analyse produit : lecture en flux des événements des visites de la période.

use futures_util::{TryStreamExt, pin_mut};
use tokio_postgres::GenericClient;

use super::{Sql, session_where};
use crate::error::AppError;
use crate::store::{DayRange, Filters, PAGEVIEW, ProjectScope};

/// Événement lu pour les moteurs d'analyse.
#[derive(Debug, Clone, Copy)]
pub struct EventHit<'a> {
    pub session: i64,
    pub ts_ms: i64,
    pub name: &'a str,
    pub path: &'a str,
}

impl EventHit<'_> {
    pub fn is_pageview(&self) -> bool {
        self.name == PAGEVIEW
    }
}

/// Passe un à un à `each` les événements des visites de la période (filtres compris), groupés
/// par visite et triés par date puis par ordre d'écriture. La mémoire ne dépend pas du volume.
pub async fn each_event(
    client: &impl GenericClient,
    scope: &ProjectScope,
    range: &DayRange,
    filters: &Filters,
    pageviews_only: bool,
    mut each: impl FnMut(&EventHit),
) -> Result<(), AppError> {
    let mut sql = Sql::new();
    let filter = session_where(&mut sql, scope, range, filters);
    let lower = sql.bind(range.start);
    let upper = sql.bind(range.events_end());
    let only = if pageviews_only { format!("AND e.name = '{PAGEVIEW}'") } else { String::new() };
    sql.text = format!(
        "SELECT e.session_id, e.name, e.path, (EXTRACT(EPOCH FROM e.ts) * 1000)::bigint
           FROM events e
           JOIN sessions s ON s.project_id = e.project_id AND s.id = e.session_id
          WHERE {filter} AND e.ts >= {lower} AND e.ts < {upper} {only}
          ORDER BY e.session_id, e.ts, e.uuid"
    );
    let rows = client.query_raw(&sql.text, sql.refs()).await?;
    pin_mut!(rows);
    while let Some(row) = rows.try_next().await? {
        each(&EventHit { session: row.get(0), name: row.get(1), path: row.get(2), ts_ms: row.get(3) });
    }
    Ok(())
}
