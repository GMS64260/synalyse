//! Ce qu'une tendance mesure d'autre qu'une valeur par pas (`crate::analysis::insight::Shape`) : son activité à chaque
//! heure de la semaine, et comment ses valeurs s'étalent.
//!
//! Les nombres qui s'étalent sont ceux d'une propriété, un par événement, ou un nombre de fois, un par personne reconnue ou
//! par visite. L'empreinte d'un visiteur anonyme change chaque jour : le compter une fois par jour ferait croire que presque
//! personne ne revient.

use chrono::NaiveDateTime;
use tokio_postgres::GenericClient;

use super::Sql;
use super::behind::Who;
use super::goals::Goal;
use super::trends::{At, Frame, Scan, days_of, number_sql, ranked, visit_count};
use crate::analysis::bins::{self, Slice};
use crate::analysis::insight::{Math, Series};
use crate::error::AppError;
use crate::store::QueryContext;

/// Nombres à partir desquels un histogramme met les extrêmes à part.
const ENOUGH: u64 = 20;
pub const DAYS: usize = 7;
pub const HOURS: usize = 24;

/// Activité par heure de la semaine, du lundi au dimanche.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Week {
    pub cells: Vec<Vec<f64>>,
    /// Par jour, toutes heures réunies ; par heure, tous jours réunis. Des visiteurs ne s'additionnent pas.
    pub days: Vec<f64>,
    pub hours: Vec<f64>,
    pub total: f64,
}

/// L'étendue d'un ensemble de nombres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extent {
    pub least: f64,
    pub low: f64,
    pub middle: f64,
    pub high: f64,
    pub most: f64,
    pub average: f64,
    pub count: u64,
}

/// L'étendue des valeurs d'une ligne : à chaque pas, et sur la période.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Extents {
    pub steps: Vec<Option<Extent>>,
    pub whole: Option<Extent>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Boxes {
    pub labels: Vec<Vec<String>>,
    pub lines: Vec<Extents>,
    /// Tout ce qui n'est pas dans les valeurs montrées de la répartition ; sans elle, rien.
    pub rest: Option<Extents>,
    pub aside: Aside,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Histogram {
    pub bins: Vec<Slice>,
    /// Tous les nombres sont entiers.
    pub whole: bool,
    pub count: u64,
    pub aside: Aside,
}

/// Ce qu'une lecture laisse de côté.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Aside {
    /// Événements dont la propriété est donnée, mais n'est pas un nombre.
    pub unread: i64,
    /// Visiteurs anonymes, quand on compte par personne.
    pub anonymous: i64,
}

/// Heure de la semaine d'une visite, à l'heure du site : jour de 1 à 7, puis heure.
fn clock(scan: &mut Scan<'_>) -> (String, String) {
    let at = format!("s.anchor_at AT TIME ZONE {}::text", scan.sql.bind(scan.scope.tz.name().to_string()));
    (format!("EXTRACT(ISODOW FROM {at})::int4"), format!("EXTRACT(HOUR FROM {at})::int4"))
}

/// Combien de fois une ligne de la lecture compte.
fn times(scan: &Scan<'_>, series: &Series) -> &'static str {
    visit_count(series).filter(|_| scan.on_visits()).map_or("COUNT(*)", |column| match column {
        "s.pageviews" => "SUM(s.pageviews)",
        _ => "SUM(s.events)",
    })
}

pub async fn week(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
) -> Result<Week, AppError> {
    let mut scan = Scan::new(scope, frame, &frame.range, series, goal)?;
    let value = match series.math {
        Math::Visitors => "COUNT(DISTINCT s.actor_id)",
        Math::Sessions => "COUNT(DISTINCT s.id)",
        _ => times(&scan, series),
    };
    let (day, hour) = clock(&mut scan);
    let source = scan.source();
    scan.sql.text =
        format!("SELECT {day}, {hour}, ({value})::float8 FROM {source} GROUP BY GROUPING SETS ((1, 2), (1), (2), ())");
    let mut out =
        Week { cells: vec![vec![0.0; HOURS]; DAYS], days: vec![0.0; DAYS], hours: vec![0.0; HOURS], total: 0.0 };
    for row in client.query(&scan.sql.text, &scan.sql.refs()).await? {
        let (day, hour): (Option<i32>, Option<i32>) = (row.get(0), row.get(1));
        let place = match (day.map(|day| day as usize - 1), hour.map(|hour| hour as usize)) {
            (Some(day), Some(hour)) => &mut out.cells[day][hour],
            (Some(day), None) => &mut out.days[day],
            (None, Some(hour)) => &mut out.hours[hour],
            (None, None) => &mut out.total,
        };
        *place = row.get::<_, Option<f64>>(2).unwrap_or_default();
    }
    Ok(out)
}

/// Les nombres qui s'étalent, à écrire après `WITH` : `hits`, ce qui se lit, et ce qui classe les valeurs d'une répartition.
struct Numbers {
    hits: String,
    score: &'static str,
    /// Colonne qui dit à qui est un nombre ; sans elle, chaque ligne de `hits` porte le sien dans `v`.
    each: Option<&'static str>,
}

fn numbers(scan: &mut Scan<'_>, series: &Series) -> Result<Numbers, AppError> {
    let (split, step) = (scan.labels()?, scan.step());
    if let Some(property) = &series.property {
        let text = scan.text(property.on, &property.key, At::Visit)?;
        let source = scan.source();
        let hits =
            format!("SELECT {split}{step} AS at, {} AS v, {text} <> '' AS given FROM {source}", number_sql(&text));
        return Ok(Numbers { hits, score: "COUNT(h.v)", each: None });
    }
    let person = series.math == Math::PerVisitor;
    let (unit, known) = if person { ("s.actor_id", "s.identified") } else { ("s.id", "true") };
    let n = times(scan, series);
    let keys = (1..=scan.frame.by.len() + 3).map(|rank| rank.to_string()).collect::<Vec<_>>().join(", ");
    let source = scan.source();
    let hits =
        format!("SELECT {split}{step} AS at, {unit} AS who, {known} AS known, {n} AS n FROM {source} GROUP BY {keys}");
    Ok(Numbers { hits, score: "COUNT(DISTINCT h.who) FILTER (WHERE h.known)", each: Some("h.who") })
}

/// Combien d'événements illisibles, puis d'anonymes, une lecture laisse de côté.
fn aside(numbers: &Numbers, series: &Series) -> &'static str {
    match (numbers.each, series.math) {
        (None, _) => "(SELECT COUNT(*) FROM hits WHERE given AND v IS NULL), 0::int8",
        (_, Math::PerVisitor) => "0::int8, (SELECT COUNT(DISTINCT who) FROM hits WHERE NOT known)",
        _ => "0::int8, 0::int8",
    }
}

pub async fn boxes(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
) -> Result<Boxes, AppError> {
    let blank = || Extents { steps: vec![None; frame.buckets.starts.len()], whole: None };
    let mut scan = Scan::new(scope, frame, &frame.range, series, goal)?;
    let numbers = numbers(&mut scan, series)?;
    let split = !frame.by.is_empty();
    let (top, on) = if split {
        ranked(&mut scan, None, numbers.score, true, frame.limit)
    } else {
        (String::from("SELECT 1::int4 AS rank"), String::from("true"))
    };
    // `whole` : la ligne compte pour toute la période.
    let each = match numbers.each {
        None => String::from(
            "SELECT t.rank, w.whole, CASE WHEN NOT w.whole THEN h.at END AS at, h.v FROM hits h
               CROSS JOIN (VALUES (true), (false)) w(whole) LEFT JOIN top t ON {on} WHERE h.v IS NOT NULL",
        ),
        Some(who) => format!(
            "SELECT t.rank, GROUPING(h.at) = 1 AS whole, h.at, SUM(h.n)::float8 AS v FROM hits h LEFT JOIN top t ON {{on}}
              WHERE h.known GROUP BY GROUPING SETS ((t.rank, {who}, h.at), (t.rank, {who}))"
        ),
    };
    let each = each.replace("{on}", &on);
    let names = (0..frame.by.len()).map(|rank| format!("t.l{rank}")).collect::<Vec<_>>().join(", ");
    let aside = aside(&numbers, series);
    let hits = &numbers.hits;
    scan.sql.text = format!(
        "WITH hits AS ({hits}), top AS ({top}), each AS ({each})
         SELECT 0 AS what, t.rank, NULL::timestamp AS at, NULL::float8[] AS shown, 0::int8, 0::int8, ARRAY[{names}]::text[]
           FROM top t WHERE {split}
         UNION ALL
         SELECT 1, rank, at, ARRAY[MIN(v), {quarters}, MAX(v), AVG(v)], COUNT(*), 0, NULL FROM each GROUP BY rank, whole, at
         UNION ALL
         SELECT 2, 0, NULL, NULL, {aside}, NULL
         ORDER BY 1, 2",
        quarters = ["0.25", "0.5", "0.75"].map(|part| format!("percentile_cont({part}) WITHIN GROUP (ORDER BY v)")).join(", "),
    );
    let mut out = Boxes::default();
    if !split {
        (out.labels, out.lines) = (vec![Vec::new()], vec![blank()]);
    }
    let unknown = frame.unknown(false);
    for row in client.query(&scan.sql.text, &scan.sql.refs()).await? {
        match row.get::<_, i32>(0) {
            0 => {
                out.labels.push(row.get(6));
                out.lines.push(blank());
            }
            1 => {
                let line = match row.get::<_, Option<i32>>(1) {
                    Some(rank) => out.lines.get_mut(rank as usize - 1),
                    None => Some(out.rest.get_or_insert_with(blank)),
                };
                let (Some(line), [least, low, middle, high, most, average]) =
                    (line, row.get::<_, Vec<f64>>(3)[..].try_into().unwrap_or([0.0; 6]))
                else {
                    continue;
                };
                let count = row.get::<_, i64>(4).unsigned_abs();
                let extent = Some(Extent { least, low, middle, high, most, average, count });
                match row.get::<_, Option<NaiveDateTime>>(2) {
                    None => line.whole = extent,
                    Some(at) => {
                        if let Some(step) = frame.buckets.rank(at).filter(|step| !unknown[*step]) {
                            line.steps[step] = extent;
                        }
                    }
                }
            }
            _ => out.aside = Aside { unread: row.get(4), anonymous: row.get(5) },
        }
    }
    Ok(out)
}

/// Les nombres d'un histogramme, un par ligne, à écrire après `WITH` : `hits` puis `each (who, v)`.
fn listed(scan: &mut Scan<'_>, series: &Series) -> Result<(String, Numbers), AppError> {
    let numbers = numbers(scan, series)?;
    let each = match numbers.each {
        None => String::from("SELECT v FROM hits WHERE v IS NOT NULL"),
        Some(who) => format!("SELECT SUM(h.n)::float8 AS v FROM hits h WHERE h.known GROUP BY {who}"),
    };
    Ok((format!("hits AS ({}), each AS ({each})", numbers.hits), numbers))
}

pub async fn histogram(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
) -> Result<Histogram, AppError> {
    let mut scan = Scan::new(scope, frame, &frame.range, series, goal)?;
    let (with, numbers) = listed(&mut scan, series)?;
    // Ce qui reste de côté : le centième à chaque bout, et au moins un nombre quand il y en a assez.
    let text = format!(
        "WITH {with}
         SELECT percentile_disc(0.01) WITHIN GROUP (ORDER BY v), percentile_disc(0.99) WITHIN GROUP (ORDER BY v),
                BOOL_AND(v = floor(v)), COUNT(*), {}, MIN(v), MAX(v),
                (SELECT v FROM each ORDER BY v OFFSET 1 LIMIT 1), (SELECT v FROM each ORDER BY v DESC OFFSET 1 LIMIT 1)
           FROM each",
        aside(&numbers, series)
    );
    let row = client.query_one(&text, &scan.sql.refs()).await?;
    let mut out = Histogram { aside: Aside { unread: row.get(4), anonymous: row.get(5) }, ..Histogram::default() };
    let (Some(low), Some(high)) = (row.get::<_, Option<f64>>(0), row.get::<_, Option<f64>>(1)) else { return Ok(out) };
    (out.whole, out.count) = (row.get(2), row.get::<_, i64>(3).unsigned_abs());
    let (low, high) = match (row.get::<_, Option<f64>>(8), row.get::<_, Option<f64>>(9)) {
        (Some(second), Some(last)) if out.count >= ENOUGH => (low.max(second), high.min(last)),
        _ => (low, high),
    };
    let edges = bins::stretched(bins::edges(low, high, out.whole), row.get(6), row.get(7));
    let given = scan.sql.bind(edges.clone());
    let text = format!("WITH {with} SELECT width_bucket(v, {given}::float8[]), COUNT(*) FROM each GROUP BY 1");
    let mut counts = vec![0; edges.len() + 1];
    for row in client.query(&text, &scan.sql.refs()).await? {
        counts[row.get::<_, i32>(0) as usize] = row.get::<_, i64>(1).unsigned_abs();
    }
    let bound = |rank: usize| edges.get(rank).copied();
    let slices = counts.iter().enumerate().map(|(rank, count)| Slice {
        from: rank.checked_sub(1).and_then(bound),
        to: bound(rank),
        count: *count,
    });
    // Les extrêmes ne se montrent que s'il y en a.
    out.bins = slices.filter(|one| one.count > 0 || (one.from.is_some() && one.to.is_some())).collect();
    Ok(out)
}

/// Condition sur le nombre `v` d'une tranche.
fn inside(sql: &mut Sql, v: &str, (from, to): (Option<f64>, Option<f64>)) -> String {
    let from = from.map(|from| format!("{v} >= {}::float8", sql.bind(from)));
    let to = to.map(|to| format!("{v} < {}::float8", sql.bind(to)));
    let clauses: Vec<String> = from.into_iter().chain(to).collect();
    if clauses.is_empty() { format!("{v} IS NOT NULL") } else { clauses.join(" AND ") }
}

/// Qui est venu à cette heure de la semaine.
pub fn who_at(
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
    (day, hour): (i32, i32),
) -> Result<Who, AppError> {
    let mut scan = Scan::new(scope, frame, &frame.range, series, goal)?;
    let (of_day, of_hour) = clock(&mut scan);
    let (day, hour) = (scan.sql.bind(day), scan.sql.bind(hour));
    scan.visits.push(format!("{of_day} = {day}::int4 AND {of_hour} = {hour}::int4"));
    let text = format!("SELECT s.actor_id AS who FROM {}", scan.source());
    Ok(Who { sql: scan.sql, with: String::new(), text })
}

/// Qui a un nombre dans cette tranche, sur toute la période ou à ce pas.
pub fn who_within(
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
    step: Option<usize>,
    bounds: (Option<f64>, Option<f64>),
) -> Result<Who, AppError> {
    let range = days_of(scope, frame, step)?;
    let mut scan = Scan::new(scope, frame, &range, series, goal)?;
    let text = if let Some(property) = &series.property {
        let text = scan.text(property.on, &property.key, At::Visit)?;
        let clause = inside(&mut scan.sql, &number_sql(&text), bounds);
        scan.visits.push(clause);
        format!("SELECT s.actor_id AS who FROM {}", scan.source())
    } else {
        let unit = if series.math == Math::PerVisitor {
            scan.visits.push("s.identified".into());
            "s.actor_id"
        } else {
            "s.id"
        };
        let n = times(&scan, series);
        let having = inside(&mut scan.sql, n, bounds);
        format!("SELECT MAX(s.actor_id) AS who FROM {} GROUP BY {unit} HAVING {having}", scan.source())
    };
    Ok(Who { sql: scan.sql, with: String::new(), text })
}
