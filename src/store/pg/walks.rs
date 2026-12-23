//! Parcours (`crate::analysis::paths`) : lit les pages et les événements d'une visite après l'autre, et les passe à
//! `crate::analysis::walk`. Autour d'un entonnoir, `journeys` dit d'abord qui passe par l'étape choisie, et quand ; la base
//! lit ensuite ce que chacun a fait avant ou après.

use chrono::Duration;
use futures_util::{TryStreamExt, pin_mut};
use tokio_postgres::GenericClient;

use super::behind::Who;
use super::journeys::{self, BREATH, Reading, crowded};
use super::product;
use super::trends::{Frame, Scan};
use super::{Sql, session_where};
use crate::analysis::journey::{Pass, Stop};
use crate::analysis::paths::{Around, Paths, Side, Stage, Through};
use crate::analysis::steps::Across;
use crate::analysis::walk::{MOST_FOUND, Rules, Seek, Walk, Walker};
use crate::error::AppError;
use crate::store::{DayRange, Filters, PAGEVIEW, QueryContext, action_sql};

/// Un parcours sur les jours d'un `Frame`.
pub struct Asked<'a> {
    pub paths: &'a Paths,
    /// Lecture de l'entonnoir suivi, sur la même période.
    pub reading: Option<Reading<'a>>,
}

/// Les visites que compte la période, quand on ne suit pas un entonnoir, et les parcours suivis.
pub async fn read(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Asked<'_>,
) -> Result<(Option<u64>, Walk), AppError> {
    let mut walker = Walker::new(asked.paths.rules(scope.exempt), None);
    if frame.buckets.void.len() == frame.buckets.starts.len() {
        return Ok((None, walker.finish().unwrap_or_default()));
    }
    let steps = steps(client, scope, frame, asked).await?;
    let sql = lines(scope, frame, asked, &steps)?;
    let walk = loop {
        follow(client, &sql, &mut walker, &steps).await?;
        if let Some(walk) = walker.finish() {
            break walk;
        }
    };
    let visits = match asked.reading {
        Some(_) => None,
        None => Some(visits(client, scope, frame).await?),
    };
    Ok((visits, walk))
}

/// Qui passe par là.
pub async fn who(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Asked<'_>,
    seek: Seek,
) -> Result<Who, AppError> {
    let mut walker = Walker::new(asked.paths.rules(scope.exempt), Some(seek));
    if frame.buckets.void.len() < frame.buckets.starts.len() {
        let steps = steps(client, scope, frame, asked).await?;
        follow(client, &lines(scope, frame, asked, &steps)?, &mut walker, &steps).await?;
    }
    let mut found = walker.found();
    if found.len() >= MOST_FOUND {
        return Err(crowded());
    }
    found.sort_unstable();
    found.dedup();
    Ok(Who::known(found))
}

/// Les pages de la période, pour `GET /paths`.
pub async fn pages(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    filters: &Filters,
    rules: Rules,
) -> Result<Walk, AppError> {
    let mut sql = Sql::new();
    let visits = session_where(&mut sql, scope, range, filters);
    let bounds = bounds(&mut sql, scope, range);
    let kept = kept(&mut sql, Through::Pages, [&None, &None]);
    sql.text = whole(&kept, &bounds, &visits);
    let mut walker = Walker::new(rules, None);
    loop {
        follow(client, &sql, &mut walker, &Steps::default()).await?;
        if let Some(walk) = walker.finish() {
            return Ok(walk);
        }
    }
}

/// Les étapes d'un entonnoir où chaque parcours commence ou finit.
#[derive(Default)]
struct Steps<'a> {
    /// Un par parcours, dans l'ordre où la base les rend.
    stops: Vec<Stop>,
    /// Lettre de chaque étape, dans l'ordre.
    letters: Vec<&'a str>,
    side: Option<Side>,
}

impl Steps<'_> {
    /// L'étape où commence un parcours, et celle où il finit.
    fn ends(&self, stop: &Stop) -> (Option<Pass>, Option<Pass>) {
        match self.side {
            None => (None, None),
            Some(Side::Before) => (None, Some(stop.at)),
            Some(Side::Between) => (stop.before, Some(stop.at)),
            Some(Side::After | Side::Stopped) => (Some(stop.at), None),
        }
    }

    /// Pose cette étape dans le parcours. `page` : celle qu'on y voit.
    fn put(&self, walker: &mut Walker, pass: Option<Pass>, page: Option<&str>, visit: i64) {
        let letter = pass.and_then(|pass| Some((pass.ts, self.letters.get(usize::from(pass.series))?)));
        if let Some((ts, letter)) = letter {
            walker.step(letter, page, visit, ts);
        }
    }
}

async fn steps<'a>(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Asked<'a>,
) -> Result<Steps<'a>, AppError> {
    let (Some(around), Some(reading)) = (&asked.paths.funnel, &asked.reading) else { return Ok(Steps::default()) };
    let stops = journeys::stops(client, scope, frame, reading).await?;
    let letters = around.of.series.iter().map(|one| one.id.as_str()).collect();
    Ok(Steps { stops, letters, side: Some(around.side) })
}

/// Les événements à lire : ceux du site, pendant les visites de la période.
fn bounds(sql: &mut Sql, scope: &QueryContext, range: &DayRange) -> String {
    let (project, start, end) = (sql.bind(scope.id), sql.bind(range.start), sql.bind(range.events_end()));
    format!("e.project_id = {project} AND e.ts >= {start} AND e.ts < {end}")
}

/// Ce qu'un parcours enchaîne, parmi les événements `e`, et ce que visent son départ et son arrivée : ils se voient même
/// d'une autre sorte, et [`Walker`] écarte le reste.
fn kept(sql: &mut Sql, through: Through, ends: [&Option<Stage>; 2]) -> String {
    let page = format!("e.name = '{PAGEVIEW}'");
    let mut kept = match through {
        Through::Pages => page.clone(),
        Through::Events => format!("e.name <> '{PAGEVIEW}' AND {}", action_sql("e.name")),
        Through::All => action_sql("e.name"),
    };
    for end in ends.into_iter().flatten() {
        match end {
            Stage::Page(_) if through == Through::Events => kept.push_str(&format!(" OR {page}")),
            Stage::Page(_) => {}
            // Même un événement système, que rien d'autre ne montre.
            Stage::Event(name) => kept.push_str(&format!(" OR e.name = {}::text", sql.bind(name.clone()))),
        }
    }
    format!("({kept})")
}

/// Une page se dit par son chemin, un événement par son nom ; et son instant.
fn value() -> String {
    format!(
        "e.name = '{PAGEVIEW}', CASE WHEN e.name = '{PAGEVIEW}' THEN e.path ELSE e.name END,
         (EXTRACT(EPOCH FROM e.ts) * 1000)::int8"
    )
}

/// Des visites entières. Colonnes : le parcours, son visiteur, une page ou non, laquelle, l'instant, la visite, et si
/// c'est l'étape d'où il part (1) ou celle où il arrive (2).
fn whole(kept: &str, bounds: &str, visits: &str) -> String {
    format!(
        "SELECT e.session_id, s.actor_id, {value}, e.session_id, 0::int4
           FROM events e JOIN sessions s ON s.project_id = e.project_id AND s.id = e.session_id
          WHERE {visits} AND {bounds} AND {kept}
          ORDER BY e.session_id, e.ts, e.uuid",
        value = value(),
    )
}

fn lines(scope: &QueryContext, frame: &Frame<'_>, asked: &Asked<'_>, steps: &Steps<'_>) -> Result<Sql, AppError> {
    let mut scan = Scan::bare(scope, frame);
    let Paths { through, start, end, .. } = asked.paths;
    let kept = kept(&mut scan.sql, *through, [start, end]);
    let (Some(Around { of, side, .. }), Some(reading)) = (&asked.paths.funnel, &asked.reading) else {
        let bounds = bounds(&mut scan.sql, scope, &frame.range);
        let entries = journeys::entries(&mut scan, scope, &bounds)?;
        let visits = match entries {
            Some(entries) => format!("s.id IN ({entries})"),
            None => session_where(&mut scan.sql, scope, &frame.range, frame.filters),
        };
        scan.sql.text = whole(&kept, &bounds, &visits);
        return Ok(scan.sql);
    };
    let person = of.across == Across::Visitor && *side == Side::Between;
    // La visite où une personne franchit l'étape finit parfois après le délai.
    let more = if of.across == Across::Visitor { Duration::days(1) } else { Duration::zero() };
    let (project, start) = (scan.sql.bind(scope.id), scan.sql.bind(frame.range.start));
    let end = scan.sql.bind(reading.end(frame) + more);
    let mut list =
        |read: &dyn Fn(&Stop) -> Option<i64>| scan.sql.bind(steps.stops.iter().map(read).collect::<Vec<_>>());
    let who = list(&|one| Some(if person { one.who } else { one.visit }));
    let visitor = list(&|one| Some(one.visitor));
    let [first, last] = [0, 1].map(|end| {
        let pass = move |one: &Stop| if end == 0 { steps.ends(one).0 } else { steps.ends(one).1 };
        [list(&|one| pass(one).map(|pass| pass.ts)), list(&|one| pass(one).map(|pass| pass.event))]
    });
    let near = scan.sql.bind(steps.stops.iter().map(journeys::near).collect::<Vec<_>>());
    let (key, visits) = if person {
        let visits = format!(
            " JOIN sessions s ON s.project_id = e.project_id AND s.id = e.session_id AND s.identified
              AND s.anchor_at >= {start} AND s.anchor_at < {end}"
        );
        ("s.actor_id", visits)
    } else {
        ("e.session_id", String::new())
    };
    // Au même instant qu'une étape, rien ne dit ce qui est venu d'abord : les étapes d'avant la précèdent, le reste la
    // suit. Elle est lue aussi : la page qu'on y voit s'y recharge sans compter.
    let near_by = "COALESCE(u.near, '{}')::int8[]";
    let within = match side {
        Side::Before => format!("e.ms < u.ended OR e.event = u.last OR (e.ms = u.ended AND e.event = ANY({near_by}))"),
        Side::Between => format!(
            "(e.ms > u.begun AND e.ms < u.ended) OR e.event = u.first OR e.event = u.last
             OR (e.ms = u.begun AND u.begun < u.ended AND e.event <> ALL({near_by}))"
        ),
        Side::After | Side::Stopped => format!("e.ms > u.begun OR (e.ms = u.begun AND e.event <> ALL({near_by}))"),
    };
    scan.sql.text = format!(
        "SELECT u.n, u.visitor, e.page, e.value, e.ms, e.visit,
                CASE WHEN e.event = u.first THEN 1 WHEN e.event = u.last THEN 2 ELSE 0 END
           FROM unnest({who}::int8[], {visitor}::int8[], {begun}::int8[], {first}::int8[], {ended}::int8[],
                       {last}::int8[], {near}::text[])
                WITH ORDINALITY AS u(who, visitor, begun, first, ended, last, near, n)
           LEFT JOIN (SELECT {key}, {value}, e.session_id, {event}, e.uuid
                        FROM events e{visits}
                       WHERE e.project_id = {project} AND e.ts >= {start} AND e.ts < {end} AND {kept})
                     AS e(who, page, value, ms, visit, event, uuid)
             ON e.who = u.who AND ({within})
          ORDER BY u.n, e.ms, (e.event = u.first) IS NOT TRUE, (e.event = u.last) IS TRUE,
                   array_position({near_by}, e.event), e.uuid",
        begun = first[0],
        first = first[1],
        ended = last[0],
        last = last[1],
        value = value(),
        event = journeys::EVENT,
    );
    Ok(scan.sql)
}

/// Une lecture. Les lignes d'un même parcours se suivent, dans l'ordre du temps ; un parcours sans rien en a une vide.
async fn follow(
    client: &impl GenericClient,
    sql: &Sql,
    walker: &mut Walker,
    steps: &Steps<'_>,
) -> Result<(), AppError> {
    let rows = client.query_raw(&sql.text, sql.refs()).await?;
    pin_mut!(rows);
    /// Le parcours en cours, et la page de l'étape où il arrive.
    struct Open<'a> {
        who: (i64, i64),
        stop: Option<&'a Stop>,
        arrival: Option<(Option<String>, i64)>,
    }
    let shut = |walker: &mut Walker, open: Open<'_>| {
        if let Some(stop) = open.stop {
            let (page, visit) = open.arrival.unwrap_or((None, stop.visit));
            steps.put(walker, steps.ends(stop).1, page.as_deref(), visit);
        }
        walker.close(open.who.1)
    };
    let mut open: Option<Open<'_>> = None;
    let mut lines = 0;
    while let Some(row) = rows.try_next().await? {
        lines += 1;
        if lines % BREATH == 0 {
            tokio::task::yield_now().await;
        }
        let who: (i64, i64) = (row.get(0), row.get(1));
        let named = row.get::<_, Option<bool>>(2).zip(row.get::<_, Option<&str>>(3));
        let one: Option<(bool, &str, i64, i64)> = named.map(|(page, value)| (page, value, row.get(4), row.get(5)));
        let own: i32 = row.get(6);
        let page = one.filter(|one| one.0).map(|one| one.1);
        if open.as_ref().is_none_or(|open| open.who != who) {
            if let Some(done) = open.take() {
                shut(walker, done)?;
            }
            let stop = steps.stops.get((who.0 - 1).unsigned_abs() as usize);
            if let Some(stop) = stop {
                let visit = one.map_or(stop.visit, |one| one.3);
                steps.put(walker, steps.ends(stop).0, page.filter(|_| own == 1), visit);
            }
            open = Some(Open { who, stop, arrival: None });
        }
        match (own, one) {
            (0, Some((page, value, ts, visit))) => walker.push(page, value, visit, ts),
            (2, Some((.., visit))) => {
                if let Some(open) = &mut open {
                    open.arrival = Some((page.map(str::to_string), visit));
                }
            }
            _ => {}
        }
    }
    match open {
        Some(open) => shut(walker, open),
        None => Ok(()),
    }
}

/// Visites de la période qui remplissent les conditions, avec ou sans page vue.
async fn visits(client: &impl GenericClient, scope: &QueryContext, frame: &Frame<'_>) -> Result<u64, AppError> {
    let mut scan = Scan::bare(scope, frame);
    if frame.conditions.is_empty() && frame.extra.is_empty() {
        return Ok(product::visits(client, scope, &frame.range, frame.filters).await?.unsigned_abs());
    }
    // PostgreSQL refuse un paramètre qui ne sert pas : seules certaines conditions lisent des événements.
    let mut conditions = frame.conditions.groups.iter().flat_map(|group| &group.filters).chain(frame.extra);
    let bounds =
        if conditions.any(journeys::early) { bounds(&mut scan.sql, scope, &frame.range) } else { String::new() };
    let Some(entries) = journeys::entries(&mut scan, scope, &bounds)? else { return Ok(0) };
    scan.sql.text = format!("SELECT COUNT(*) FROM ({entries}) kept");
    Ok(client.query_one(&scan.sql.text, &scan.sql.refs()).await?.get::<_, i64>(0).unsigned_abs())
}
