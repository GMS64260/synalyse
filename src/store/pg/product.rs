//! Analyse produit : lecture en flux des événements des visites de la période.

use futures_util::{TryStreamExt, pin_mut};
use tokio_postgres::GenericClient;

use super::{Sql, session_where};
use crate::error::AppError;
use crate::store::{DayRange, Filters, PAGEVIEW, QueryContext};

/// Événement lu pour les moteurs d'analyse.
#[derive(Debug, Clone, Copy)]
pub struct EventHit<'a> {
    pub session: i64,
    pub visitor: i64,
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
    scope: &QueryContext,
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
        "SELECT e.session_id, s.actor_id, e.name, e.path, (EXTRACT(EPOCH FROM e.ts) * 1000)::bigint
           FROM events e
           JOIN sessions s ON s.project_id = e.project_id AND s.id = e.session_id
          WHERE {filter} AND e.ts >= {lower} AND e.ts < {upper} {only}
          ORDER BY e.session_id, e.ts, e.uuid"
    );
    let rows = client.query_raw(&sql.text, sql.refs()).await?;
    pin_mut!(rows);
    while let Some(row) = rows.try_next().await? {
        each(&EventHit {
            session: row.get(0),
            visitor: row.get(1),
            name: row.get(2),
            path: row.get(3),
            ts_ms: row.get(4),
        });
    }
    Ok(())
}

/// Visites détaillées de la période (filtres compris), qu'elles aient une page vue ou non.
pub async fn visits(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    filters: &Filters,
) -> Result<i64, AppError> {
    let mut sql = Sql::new();
    let filter = session_where(&mut sql, scope, range, filters);
    sql.text = format!("SELECT COUNT(*) FROM sessions s WHERE {filter}");
    Ok(client.query_one(&sql.text, &sql.refs()).await?.get(0))
}
