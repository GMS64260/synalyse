//! Catalogue d'un site : ce qu'il a envoyé récemment, pour que l'éditeur d'une analyse propose des noms au lieu de
//! les faire deviner. Un nom qui n'y est pas reste admis dans une définition.
//!
//! Les événements se comptent tous, sur trente jours. Les propriétés et leurs valeurs se lisent sur un
//! échantillon, les derniers événements : ce sont des suggestions, pas des mesures.
//!
//! Le mode sans bandeau tait un événement de moins de cinq visiteurs. L'API y ferme les propriétés et les valeurs,
//! dont ses analyses ne se servent pas.

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use tokio_postgres::GenericClient;
use utoipa::ToSchema;

use super::Sql;
use super::audience::Dimension;
use super::trends::GROUP_NAMED;
use crate::analysis::insight::{self, GROUP_KEY, GROUP_NAME, MAX_VALUE_CHARS, On, Property};
use crate::error::AppError;
use crate::exempt::MIN_COUNT;
use crate::store::{PAGE_TITLE, PAGEVIEW, QueryContext, day_start};

const DAYS: i64 = 30;
/// Événements, personnes ou visites lus pour des suggestions.
const SAMPLE: i64 = 5_000;
const MAX_NAMES: i64 = 500;
const MAX_KEYS: i64 = 200;
const MAX_SUGGESTIONS: i64 = 50;

/// Événement connu du site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = CatalogEvent)]
pub struct Event {
    name: String,
    /// Nombre de fois sur les trente derniers jours.
    count: i64,
}

/// Propriété connue du site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = CatalogProperty)]
pub struct Key {
    key: String,
    /// Nombre d'événements, ou de personnes, de l'échantillon qui l'ont.
    count: i64,
    /// Toutes ses valeurs y sont des nombres : elle se somme, se moyenne.
    numeric: bool,
}

/// Valeur connue d'une propriété.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = CatalogValue)]
pub struct Value {
    value: String,
    /// Nombre de fois dans l'échantillon.
    count: i64,
}

/// Noms des événements reçus, du plus fréquent au plus rare.
///
/// Les trente jours commencent à minuit, à l'heure du site : une fenêtre qui glisse à la minute donnerait, en mode
/// sans bandeau, l'heure de l'action qui en sort. L'ordre y suit les nombres arrondis, comme dans
/// `audience::breakdown`.
pub async fn events(
    client: &impl GenericClient,
    scope: &QueryContext,
    now: DateTime<Utc>,
) -> Result<Vec<Event>, AppError> {
    let first = now.with_timezone(&scope.tz).date_naive() - Duration::days(DAYS);
    let start = day_start(first, scope.tz).unwrap_or(now - Duration::days(DAYS));
    let (least, order) = if scope.exempt {
        (MIN_COUNT, format!("(COUNT(*) + {MIN_COUNT}) / 10 DESC"))
    } else {
        (0, "COUNT(*) DESC".into())
    };
    let rows = client
        .query(
            &format!(
                "SELECT name, COUNT(*) FROM events WHERE project_id = $1 AND ts >= $2 AND ts < $3
                  GROUP BY name HAVING COUNT(DISTINCT actor_id) >= {least}
                  ORDER BY {order}, name COLLATE \"C\" LIMIT $4"
            ),
            &[&scope.id, &start, &(now + Duration::days(1)), &MAX_NAMES],
        )
        .await?;
    Ok(rows.iter().map(|row| Event { name: row.get(0), count: scope.rounded(row.get(1)) }).collect())
}

/// `FROM` d'un échantillon : les derniers événements, d'un nom précis si `event` en donne un.
fn recent(sql: &mut Sql, scope: &QueryContext, event: Option<&str>, columns: &str, now: DateTime<Utc>) -> String {
    let mut wanted = format!(
        "e.project_id = {} AND e.ts >= {} AND e.ts < {}",
        sql.bind(scope.id),
        sql.bind(now - Duration::days(DAYS)),
        sql.bind(now + Duration::days(1)),
    );
    if let Some(name) = event {
        wanted.push_str(&format!(" AND e.name = {}::text", sql.bind(name.to_string())));
    }
    format!("(SELECT {columns} FROM events e WHERE {wanted} ORDER BY e.ts DESC LIMIT {SAMPLE}) sample")
}

/// `FROM` d'un échantillon de personnes, les dernières venues.
fn people(sql: &mut Sql, scope: &QueryContext, columns: &str) -> String {
    format!(
        "(SELECT {columns} FROM persons q WHERE q.project_id = {} AND q.deleted_at IS NULL
           ORDER BY q.last_seen DESC LIMIT {SAMPLE}) sample",
        sql.bind(scope.id)
    )
}

/// `FROM` d'un échantillon de groupes d'un type, les derniers venus.
fn groups(sql: &mut Sql, scope: &QueryContext, kind: &str, columns: &str) -> String {
    let (project, kind) = (sql.bind(scope.id), sql.bind(kind.to_string()));
    format!(
        "(SELECT {columns} FROM groups q JOIN group_types t ON t.project_id = q.project_id AND t.idx = q.type_idx
           WHERE q.project_id = {project} AND t.key = {kind}::text AND q.key IS NOT NULL
           ORDER BY q.last_seen DESC LIMIT {SAMPLE}) sample"
    )
}

/// Propriétés vues sur les événements, d'un nom précis ou de tous, sur les personnes, ou sur les groupes du type `group`.
pub async fn properties(
    client: &impl GenericClient,
    scope: &QueryContext,
    on: On,
    event: Option<&str>,
    group: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Vec<Key>, AppError> {
    let mut sql = Sql::new();
    let from = match on {
        On::Event => recent(&mut sql, scope, event, "e.props AS props", now),
        On::Person => people(&mut sql, scope, "q.properties AS props"),
        On::Group => {
            let kind = group.ok_or_else(|| AppError::bad("« group » attendu : la clé d'un type de groupe."))?;
            groups(&mut sql, scope, kind, "q.properties AS props")
        }
        On::Page | On::Session | On::Cohort => {
            return Err(AppError::bad("Seuls les événements, les personnes et les groupes ont des propriétés."));
        }
    };
    let title = sql.bind(PAGE_TITLE.to_string());
    let number = super::trends::number_sql("one.value");
    sql.text = format!(
        "SELECT one.key, COUNT(*), COALESCE(bool_and({number} IS NOT NULL) FILTER (WHERE one.value <> ''), false)
           FROM {from}, jsonb_each_text(CASE WHEN jsonb_typeof(sample.props) = 'object' THEN sample.props END) one
          WHERE one.key <> {title}::text
          GROUP BY one.key ORDER BY 2 DESC, one.key COLLATE \"C\" LIMIT {MAX_KEYS}"
    );
    let rows = client.query(&sql.text, &sql.refs()).await?;
    Ok(rows.iter().map(|row| Key { key: row.get(0), count: row.get(1), numeric: row.get(2) }).collect())
}

/// Valeurs vues d'une propriété, de la plus fréquente à la plus rare. `search` : celles qui contiennent ce texte.
pub async fn values(
    client: &impl GenericClient,
    scope: &QueryContext,
    property: &Property,
    event: Option<&str>,
    search: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Vec<Value>, AppError> {
    let mut sql = Sql::new();
    let from = match property.on {
        On::Session => match Dimension::parse(&property.key) {
            Some(Dimension::Session(_, expression)) => {
                let (project, start) = (sql.bind(scope.id), sql.bind(now - Duration::days(DAYS)));
                format!(
                    "(SELECT {expression} AS value FROM sessions s WHERE s.project_id = {project} AND s.anchor_at >= {start}
                       ORDER BY s.anchor_at DESC LIMIT {SAMPLE}) sample"
                )
            }
            _ => return Err(AppError::bad("Trait de visite inconnu.")),
        },
        On::Person => {
            let key = sql.bind(property.key.clone());
            people(&mut sql, scope, &format!("q.properties->>{key}::text AS value"))
        }
        On::Group => {
            let (kind, name) = insight::group_property(&property.key)
                .ok_or_else(|| AppError::bad("Propriété de groupe inconnue : « type:propriété » attendu."))?;
            let value = match name {
                GROUP_KEY => "q.key".to_string(),
                GROUP_NAME => GROUP_NAMED.to_string(),
                _ => format!("q.properties->>{}::text", sql.bind(name.to_string())),
            };
            groups(&mut sql, scope, kind, &format!("{value} AS value"))
        }
        On::Cohort => return Err(AppError::bad("Une personne est dans une cohorte (`in`), ou n'y est pas (`out`).")),
        On::Event => {
            let key = sql.bind(property.key.clone());
            recent(&mut sql, scope, event, &format!("e.props->>{key}::text AS value"), now)
        }
        On::Page => {
            let column = match property.key.as_str() {
                "path" => "e.path AS value".to_string(),
                "host" => "e.host AS value".to_string(),
                _ => format!("e.props->>'{PAGE_TITLE}' AS value"),
            };
            recent(&mut sql, scope, event.or(Some(PAGEVIEW)), &column, now)
        }
    };
    let mut wanted = format!("sample.value <> '' AND length(sample.value) <= {MAX_VALUE_CHARS}");
    if let Some(search) = search {
        wanted
            .push_str(&format!(" AND strpos(lower(sample.value), lower({}::text)) > 0", sql.bind(search.to_string())));
    }
    sql.text = format!(
        "SELECT sample.value, COUNT(*) FROM {from} WHERE {wanted}
          GROUP BY sample.value ORDER BY 2 DESC, sample.value COLLATE \"C\" LIMIT {MAX_SUGGESTIONS}"
    );
    let rows = client.query(&sql.text, &sql.refs()).await?;
    Ok(rows.iter().map(|row| Value { value: row.get(0), count: row.get(1) }).collect())
}
