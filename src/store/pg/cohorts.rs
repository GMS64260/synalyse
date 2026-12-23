//! Lecture d'une rétention (`crate::analysis::retention`) : les départs, un par personne et par pas, puis les retours,
//! un par personne et par pas, joints dans la base, qui ne rend que des comptes.
//!
//! Seules les personnes reconnues se suivent : un visiteur anonyme change d'empreinte chaque jour. Un geste compte au
//! pas où commence sa visite, comme partout.

use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use tokio_postgres::GenericClient;

use super::Sql;
use super::behind::Who;
use super::goals::Goal;
use super::journeys::{early, entries};
use super::trends::{Frame, Scan, ranked};
use crate::analysis::insight::What;
use crate::analysis::interval::Interval;
use crate::analysis::retention::{Grid, Retention, Start, Table};
use crate::error::AppError;
use crate::store::{DayRange, QueryContext, day_start};

/// Ce que lit une rétention.
pub struct Cohorts {
    /// Valeurs montrées de la répartition.
    pub labels: Vec<Vec<String>>,
    /// Une par valeur montrée.
    pub values: Vec<Table>,
    /// Le reste ; tout, sans répartition.
    pub rest: Table,
    /// Anonymes qui font le départ pendant la période, laissés de côté.
    pub unknown: u64,
}

/// Colonnes ajoutées aux textes d'une lecture : l'instant du geste, celui de l'événement ou celui de la visite.
fn instant(scan: &mut Scan<'_>) -> String {
    if !scan.on_events() {
        return "s.anchor_at".into();
    }
    scan.read.push("e.ts".into());
    format!("e.x{}", scan.read.len() - 1)
}

/// Ce qu'une lecture demande de plus que `frame`.
pub struct Asked<'a> {
    pub grid: &'a Grid,
    pub retention: &'a Retention,
    /// Objectif du départ, puis du retour.
    pub goals: &'a [Option<Goal>],
    pub now: DateTime<Utc>,
}

/// Les lectures d'une rétention, à écrire après `WITH` : `starts`, tous les départs ; `ranked (who, at, ts, value)`, ceux
/// des personnes reconnues, `value` étant le rang de leur valeur dans `top` ; `pairs (value, at, who, rank)`, leurs
/// retours. `only` : la seule valeur à lire. None si la période n'a rien à lire.
fn lectures(
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Asked<'_>,
    only: Option<&[Vec<String>]>,
) -> Result<Option<(Sql, String)>, AppError> {
    let Asked { grid, retention, goals, now } = *asked;
    let known = frame.unknown(false);
    let (Some(departure), Some(first)) = (retention.series.first(), known.iter().position(|unknown| !unknown)) else {
        return Ok(None);
    };
    let bad = || AppError::bad("Date invalide.");
    let interval = frame.buckets.interval;
    let goal = |rank: usize| goals.get(rank).and_then(Option::as_ref);

    // Le premier départ de toujours se cherche dans tout ce que le site garde. Celui de tout le site est écrit sur la
    // fiche de chacun.
    let ever = retention.start == Start::FirstEver;
    let whole = departure.what() == What::Everything && departure.filters.is_empty();
    let since = frame.kept.detail_from.max(frame.kept.measured_from).filter(|_| ever && !whole);
    let from = since.map_or(frame.range.from, |since| since.min(frame.range.from));
    let start = day_start(from, scope.tz).ok_or_else(bad)?;
    let mut scan =
        Scan::bare(scope, frame).own(&DayRange { from, start, ..frame.range }, departure, goal(0), frame.by)?;
    let (at, step, labels) = (instant(&mut scan), scan.step(), scan.labels()?);
    let source = scan.source();

    let begin = scan.sql.bind(frame.range.start);
    // Un paramètre que rien ne lit est refusé par la base.
    let common = frame.conditions.groups.iter().flat_map(|group| &group.filters);
    let bounds = if common.chain(frame.extra).any(early) {
        let (project, end) = (scan.sql.bind(scope.id), scan.sql.bind(frame.range.events_end()));
        format!("e.project_id = {project} AND e.ts >= {begin} AND e.ts < {end}")
    } else {
        String::new()
    };
    let entered = entries(&mut scan, scope, &bounds)?.map(|visits| format!("h.visit IN ({visits})"));
    let within = std::iter::once(format!("h.anchor >= {begin}")).chain(entered).collect::<Vec<_>>().join(" AND ");
    // Du premier de toujours, les conditions de la visite se vérifient après l'avoir trouvé ; des autres, avant.
    let (before, after) = if ever { ("true", within.as_str()) } else { (within.as_str(), "true") };
    let per = if retention.start == Start::Recurring { "h.known, h.who, h.at" } else { "h.known, h.who" };
    let unit = interval.name();
    let (files, born) = if ever && whole {
        let files = format!(" LEFT JOIN persons b ON b.project_id = {} AND b.id = h.who", scan.sql.bind(scope.id));
        let tz = scan.sql.bind(scope.tz.name().to_string());
        (files, format!(" AND (NOT h.known OR date_trunc('{unit}', b.first_seen AT TIME ZONE {tz}::text) >= h.at)"))
    } else {
        Default::default()
    };
    let names: String = (0..frame.by.len()).map(|rank| format!(", h.l{rank}")).collect();
    // Deux départs du même instant, sous deux valeurs : toujours le même, sans quoi la liste des personnes ne
    // répondrait pas au nombre.
    let tied: String = (0..frame.by.len()).map(|rank| format!(", h.l{rank} COLLATE \"C\"")).collect();
    // `hits` : le départ de chacun, sous le nom qu'attend le classement des valeurs.
    let starts = format!(
        "all_starts AS (SELECT {labels}s.actor_id AS who, s.identified AS known, s.id AS visit, s.anchor_at AS anchor,
                               {step} AS at, {at} AS ts FROM {source}),
         kept_starts AS (SELECT DISTINCT ON ({per}) h.* FROM all_starts h WHERE {before} ORDER BY {per}, h.ts, h.visit{tied}),
         starts AS (SELECT h.who, h.known, h.at, h.ts{names} FROM kept_starts h{files} WHERE {after}{born}),
         hits AS (SELECT * FROM starts WHERE known)"
    );
    let (top, on) = if frame.by.is_empty() {
        (String::from("SELECT 0::int4 AS rank WHERE false"), String::from("false"))
    } else {
        ranked(&mut scan, only, "COUNT(DISTINCT h.who)", false, frame.limit)
    };

    // Les retours : jusqu'à la fin du dernier pas, jamais après l'instant de la lecture.
    let last = grid.steps.starts.last().copied().unwrap_or(frame.buckets.starts[first]);
    let to = (interval.next(last) - Duration::days(1)).date();
    let end = day_start(interval.next(last).date(), scope.tz).ok_or_else(bad)?;
    let range = DayRange { from: frame.range.from, to, start: frame.range.start, end: end.min(now) };
    let everything = Default::default();
    let back = retention.series.get(1).unwrap_or(&everything);
    // La seconde lecture continue les paramètres de la première.
    let mut scan = scan.next().own(&range, back, goal(1), &[])?;
    // Revenir sur le site demande une autre visite, même si une condition porte sur ce qu'on y fait.
    let at = if back.what() == What::Everything { "s.anchor_at".into() } else { instant(&mut scan) };
    let step = scan.step();
    let returns = scan.source();
    let rank = match interval {
        Interval::Hour | Interval::Day => "(r.at::date - h.at::date)".to_string(),
        Interval::Week => "(r.at::date - h.at::date) / 7".to_string(),
        Interval::Month => {
            let month = |at: &str| format!("(EXTRACT(YEAR FROM {at}) * 12 + EXTRACT(MONTH FROM {at}))::int4");
            format!("({} - {})", month("r.at"), month("h.at"))
        }
    };
    let with = format!(
        "{starts}, top AS ({top}),
              ranked AS (SELECT h.who, h.at, h.ts, COALESCE(t.rank, 0) AS value FROM hits h LEFT JOIN top t ON {on}),
              returns AS (SELECT s.actor_id AS who, {step} AS at, MAX({at}) AS ts FROM {returns}
                             AND s.identified AND s.actor_id IN (SELECT who FROM hits) GROUP BY 1, 2),
              pairs AS (SELECT h.value, h.at, h.who, {rank} AS rank FROM ranked h
                          JOIN returns r ON r.who = h.who AND r.at >= h.at AND r.ts > h.ts)"
    );
    Ok(Some((scan.sql, with)))
}

/// Qui est de cette cohorte ; à ce pas après le départ s'il est donné, qui y est revenu, ou n'y est pas revenu si
/// `missed`. `labels` : la valeur de la répartition ; sans elle, `frame` n'en a pas.
pub fn who(
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Asked<'_>,
    (cohort, step, missed): (usize, Option<u32>, bool),
    labels: &[String],
) -> Result<Who, AppError> {
    let only = [labels.to_vec()];
    let labels = (!labels.is_empty()).then_some(&only[..]);
    let Some((mut sql, with)) = lectures(scope, frame, asked, labels)? else { return Ok(Who::known(Vec::new())) };
    let mut text =
        format!("SELECT h.who FROM ranked h WHERE h.at = {}::timestamp", sql.bind(frame.buckets.starts[cohort]));
    if labels.is_some() {
        text.push_str(" AND h.value = 1");
    }
    if let Some(step) = step {
        let last = if asked.retention.cumulative { asked.grid.columns as i32 } else { step as i32 };
        let (step, last) = (sql.bind(step as i32), sql.bind(last));
        text.push_str(&format!(
            " AND {}EXISTS (SELECT 1 FROM pairs c WHERE c.who = h.who AND c.at = h.at AND c.rank BETWEEN {step} AND {last})",
            if missed { "NOT " } else { "" }
        ));
    }
    Ok(Who { sql, with, text })
}

/// Lit les départs de la période de `frame`, et leurs retours sur tous les pas de la grille.
pub async fn read(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Asked<'_>,
) -> Result<Cohorts, AppError> {
    let Asked { grid, retention, .. } = *asked;
    let empty = || Table::new(grid);
    let mut out = Cohorts { labels: Vec::new(), values: Vec::new(), rest: empty(), unknown: 0 };
    let Some((mut sql, with)) = lectures(scope, frame, asked, None)? else { return Ok(out) };
    let most = sql.bind(grid.columns as i32);
    // Un cumul garde le dernier retour de chacun : la somme des suivants donne le reste.
    let (last, group) = if retention.cumulative { ("MAX(rank)", " GROUP BY value, at, who") } else { ("rank", "") };
    let shown = (0..frame.by.len()).map(|rank| format!("t.l{rank}")).collect::<Vec<_>>().join(", ");
    sql.text = format!(
        "WITH {with},
              cells AS (SELECT value, at, {last} AS rank FROM pairs WHERE rank <= {most}{group})
         SELECT 0 AS what, t.rank AS value, NULL::timestamp AS at, 0 AS rank, 0::int8 AS people, ARRAY[{shown}]::text[] AS labels
           FROM top t
         UNION ALL SELECT 1, value, at, 0, COUNT(*), NULL FROM ranked GROUP BY value, at
         UNION ALL SELECT 2, value, at, rank, COUNT(*), NULL FROM cells GROUP BY value, at, rank
         UNION ALL SELECT 3, 0, NULL, 0, COUNT(DISTINCT who), NULL FROM starts WHERE NOT known
         ORDER BY 1, 2"
    );
    for row in client.query(&sql.text, &sql.refs()).await? {
        let (what, value): (i32, i32) = (row.get(0), row.get(1));
        let people = row.get::<_, i64>(4).unsigned_abs();
        match what {
            0 => {
                out.labels.push(row.get(5));
                out.values.push(empty());
                continue;
            }
            3 => {
                out.unknown = people;
                continue;
            }
            _ => {}
        }
        // La valeur zéro réunit ce qui n'est pas montré.
        let place = usize::try_from(value - 1).ok();
        let table = place.map_or(Some(&mut out.rest), |place| out.values.get_mut(place));
        let cohort = row.get::<_, Option<NaiveDateTime>>(2).and_then(|at| grid.cohort(at));
        let (Some(table), Some(cohort)) = (table, cohort) else { continue };
        let column = usize::try_from(row.get::<_, i32>(3)).unwrap_or_default();
        match what {
            1 => table.sizes[cohort] = people,
            _ => table.returned[cohort][column] = people,
        }
    }
    if retention.cumulative {
        out.values.iter_mut().chain([&mut out.rest]).for_each(Table::cumulate);
    }
    Ok(out)
}

/// Premier instant où plus rien ne peut changer la rétention de cette période.
pub fn horizon(grid: &Grid, scope: &QueryContext) -> Option<DateTime<Utc>> {
    let last = grid.steps.starts.last()?;
    day_start(grid.steps.interval.next(*last).date(), scope.tz)
}
