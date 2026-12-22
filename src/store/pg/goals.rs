//! Objectifs : conversions des visites de la période.

use tokio_postgres::GenericClient;

use super::{Sql, session_where};
use crate::error::AppError;
use crate::store::{DayRange, Filters, LEGACY_SYSTEM_NAMES, PAGEVIEW, QueryContext};

/// Un objectif et ses conversions dans la période.
#[derive(Debug, Clone, PartialEq)]
pub struct GoalReport {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub value: String,
    /// Événements qui remplissent l'objectif.
    pub hits: i64,
    /// Visites qui l'ont rempli au moins une fois.
    pub converted: i64,
    /// `converted` sur `sessions`, plafonné à 1 : arrondi, le premier peut dépasser le second.
    pub rate: f64,
    /// Visites de la période (filtres compris).
    pub sessions: i64,
}

/// Règle d'un objectif : ce qui le remplit.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Goal {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub value: String,
}

/// Objectif actif du projet, s'il existe encore.
pub async fn find(client: &impl GenericClient, project: i64, id: i64) -> Result<Option<Goal>, AppError> {
    let row = client
        .query_opt(
            "SELECT id, name, kind, value FROM goals WHERE id = $1 AND project_id = $2 AND deleted_at IS NULL",
            &[&id, &project],
        )
        .await?;
    Ok(row.map(|r| Goal { id: r.get(0), name: r.get(1), kind: r.get(2), value: r.get(3) }))
}

/// Vrai quand l'événement `e` remplit l'objectif dont ces expressions SQL donnent la règle ; `legacy` donne les
/// noms de `LEGACY_SYSTEM_NAMES`. Un objectif « événement » nommé comme un ancien événement du pont Matomo
/// (outlink, download, matomo_goal) continue de compter ces événements sous leur nom système. Une page vue
/// n'est jamais un événement, même pour un objectif enregistré sous le nom « $pageview ». En mode sans
/// bandeau, un début de chemin ne compte rien.
pub(crate) fn matches_sql(scope: &QueryContext, kind: &str, value: &str, legacy: &str) -> String {
    let by_prefix = !scope.exempt;
    format!(
        "CASE {kind}
             WHEN 'page' THEN e.name = '{PAGEVIEW}' AND e.path = {value}
             WHEN 'page_prefix' THEN {by_prefix} AND e.name = '{PAGEVIEW}' AND starts_with(e.path, {value})
             WHEN 'event' THEN e.name <> '{PAGEVIEW}'
                               AND (e.name = {value} OR ({value} = ANY({legacy}) AND e.name = '$' || {value}))
             WHEN 'matomo' THEN e.name = '$matomo_goal' AND e.props->>'goal_id' = {value}
         END"
    )
}

/// Anciens noms du pont Matomo, tels que [`matches_sql`] les attend.
pub(crate) fn legacy_names() -> Vec<String> {
    LEGACY_SYSTEM_NAMES.iter().map(|name| name.to_string()).collect()
}

/// Conversions de chaque objectif actif du projet, triés par nom. En mode sans bandeau, à la dizaine
/// comme une ligne de liste, et rien sous cinq visiteurs : un objectif peut viser n'importe quelle page,
/// et se calcule aussi sur le passé. Celui qui vise un début de chemin, créé avant ce mode, y vaut zéro.
pub async fn report(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    filters: &Filters,
) -> Result<Vec<GoalReport>, AppError> {
    let mut sql = Sql::new();
    let filter = session_where(&mut sql, scope, range, filters);
    let project = sql.bind(scope.id);
    let lower = sql.bind(range.start);
    let upper = sql.bind(range.events_end());
    let matches = matches_sql(scope, "g.kind", "g.value", &sql.bind(legacy_names()));
    sql.text = format!(
        "WITH selected AS (SELECT id, name, kind, value FROM goals WHERE project_id = {project} AND deleted_at IS NULL),
              visits AS (SELECT s.id, s.actor_id FROM sessions s WHERE {filter}),
              conversions AS (
                  SELECT g.id, COUNT(*) AS hits, COUNT(DISTINCT e.session_id) AS converted,
                         COUNT(DISTINCT v.actor_id) AS visitors
                  FROM events e JOIN visits v ON v.id = e.session_id
                  JOIN selected g ON {matches}
                  WHERE e.project_id = {project} AND e.ts >= {lower} AND e.ts < {upper}
                  GROUP BY g.id)
         SELECT g.id, g.name, g.kind, g.value, COALESCE(c.hits, 0), COALESCE(c.converted, 0),
                COALESCE(c.visitors, 0), (SELECT COUNT(*) FROM visits)
         FROM selected g LEFT JOIN conversions c ON c.id = g.id ORDER BY g.name, g.id"
    );
    Ok(client
        .query(&sql.text, &sql.refs())
        .await?
        .iter()
        .map(|r| {
            let (visitors, sessions): (i64, i64) = (r.get(6), r.get(7));
            let shown = |count: i64| if scope.hides(visitors) { 0 } else { scope.rounded(count) };
            let converted = shown(r.get(5));
            GoalReport {
                id: r.get(0),
                name: r.get(1),
                kind: r.get(2),
                value: r.get(3),
                hits: shown(r.get(4)),
                converted,
                rate: if sessions > 0 { (converted as f64 / sessions as f64).min(1.0) } else { 0.0 },
                sessions,
            }
        })
        .collect())
}
