//! Entonnoirs (`crate::analysis::steps`) : lit les événements qui servent, triés, et les passe à
//! `crate::analysis::journey`. Une ligne ne porte que des nombres : qui, quand, quelles étapes, et le rang de la valeur
//! d'une répartition, que la base choisit.
//!
//! Les conditions communes choisissent la visite où l'on entre ; celles d'une étape portent sur son événement.

use std::cmp::Ordering;

use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use futures_util::{TryStreamExt, pin_mut};
use serde::Serialize;
use tokio_postgres::{GenericClient, Row};
use utoipa::ToSchema;

use super::behind::Who;
use super::firsts::{self, First};
use super::goals::Goal;
use super::trends::{At, Frame, Scan, columns, ranked};
use super::{Sql, session_where, walks};
use crate::analysis::bins;
use crate::analysis::insight::{Condition, Matching, Math, On, Op, Series, What};
use crate::analysis::journey::{Calculator, Halt, Hit, MOST_FOUND, MOST_STOPS, Outcome, Seek, Stop};
use crate::analysis::steps::{Across, Attribution, Funnel, Order, Window};
use crate::error::AppError;
use crate::exempt;
use crate::store::{DayRange, PAGEVIEW, QueryContext, action_sql};

/// Pages montrées à la suite d'une étape.
const NEXT_PAGES: i64 = 5;
/// De quoi reconnaître un événement parmi ceux du même instant.
pub(super) const EVENT: &str = "uuid_hash_extended(e.uuid, 0)";
/// Lignes lues avant de rendre la main : le délai d'une demande se vérifie alors.
pub(super) const BREATH: usize = 256;

/// Un entonnoir sur les jours d'un `Frame`.
pub struct Reading<'a> {
    pub funnel: &'a Funnel,
    /// Objectif de chaque étape, puis de chaque exclusion.
    pub goals: &'a [Option<Goal>],
    /// Valeurs d'une répartition déjà choisies par la période que celle-ci compare.
    pub labels: Option<&'a [Vec<String>]>,
    /// Instant de la lecture, après lequel rien ne compte pour une personne, et d'où se juge un délai écoulé.
    pub now: DateTime<Utc>,
    /// Étape dont on veut savoir qui y passe, ou s'y arrête.
    pub stop: Option<Halt>,
    /// Avec [`Attribution::Every`], une personne a une suite par valeur : combien la mémoire permet d'en suivre.
    pub tracked: usize,
    /// Au plus combien d'entrées suivre une à une.
    pub trace: usize,
    /// Nombre dont on veut les personnes ; avec une répartition, celui de la seule valeur de `labels`.
    pub seek: Option<Seek>,
}

impl Reading<'_> {
    /// Fin de ce qui se lit. Une personne se suit jusqu'au bout du délai, mais jamais après l'instant de la lecture.
    pub(super) fn end(&self, frame: &Frame<'_>) -> DateTime<Utc> {
        match self.funnel.across {
            Across::Visitor => horizon(frame.range.end, self.funnel).min(self.now),
            Across::Visit => frame.range.events_end(),
        }
    }
}

/// Dernier instant où une suite commencée dans la période peut aboutir : une visite dure un jour au plus.
pub fn horizon(end: DateTime<Utc>, funnel: &Funnel) -> DateTime<Utc> {
    match funnel.across {
        Across::Visit => end,
        Across::Visitor => end + Duration::days(1) + Duration::milliseconds(funnel.window.map_or(0, Window::millis)),
    }
}

/// Ce que le mode sans bandeau ferme. Les nombres d'une étape n'y dépendent que d'elle et de celles d'avant.
pub(super) fn open(funnel: &Funnel, extra: &[Condition]) -> Result<(), AppError> {
    let refused = |why: &str| Err(exempt::closed(why));
    if funnel.across == Across::Visitor {
        return refused("un entonnoir y suit une visite, pas une personne d'une visite à l'autre.");
    }
    if funnel.order != Order::Loose || funnel.window.is_some() || funnel.timing.is_some() {
        return refused("un entonnoir y suit ses étapes dans l'ordre, sans délai ni durée à choisir.");
    }
    let conditions = funnel.conditions.is_empty() && funnel.series.iter().all(|one| one.filters.is_empty());
    if !conditions || !extra.is_empty() || !funnel.exclude.is_empty() || funnel.breakdown.is_some() {
        return refused(
            "les conditions, les exclusions et les répartitions sont fermées, un croisement pourrait isoler un visiteur.",
        );
    }
    if funnel.series.iter().any(|one| one.math != Math::Total) {
        return refused("une première fois demande de suivre une personne d'une visite à l'autre.");
    }
    let precise = |one: &Series| match one.what() {
        What::Everything => false,
        What::Events(names) => names.len() == 1,
        What::Page(_) | What::Goal(_) => true,
    };
    if !funnel.series.iter().all(precise) {
        return refused("une étape d'entonnoir y est une page, un objectif ou un seul événement.");
    }
    Ok(())
}

/// Vrai si une condition se lit sur un événement, avant de connaître sa visite.
pub(super) fn early(one: &Condition) -> bool {
    matches!(one.on, On::Event | On::Page)
}

/// Vrai si une condition porte sur ce que dit un événement : lui-même, sa page ou son groupe.
pub(super) fn on_event(one: &Condition) -> bool {
    early(one) || one.on == On::Group
}

/// Condition sur une visite entière. Celle qui porte sur un événement est remplie si l'un des siens la remplit ;
/// négative, si aucun ne la contredit.
fn on_visit(scan: &mut Scan<'_>, one: &Condition, bounds: &str) -> Result<String, AppError> {
    if !on_event(one) {
        return scan.condition(one, At::Visit);
    }
    let (op, none) = match one.op {
        Op::IsNot => (Op::Is, true),
        Op::NotContains => (Op::Contains, true),
        Op::NotMatches => (Op::Matches, true),
        Op::NotSet => (Op::Set, true),
        op => (op, false),
    };
    let clause = scan.condition(&Condition { op, ..one.clone() }, At::Event)?;
    let not = if none { "NOT " } else { "" };
    Ok(format!("{not}EXISTS (SELECT 1 FROM events e WHERE {bounds} AND e.session_id = s.id AND {clause})"))
}

/// Visites où l'on peut entrer, quand la période ne suffit pas à le dire. `bounds` : les événements à lire.
pub(super) fn entries(scan: &mut Scan<'_>, scope: &QueryContext, bounds: &str) -> Result<Option<String>, AppError> {
    let frame = scan.frame;
    if frame.conditions.is_empty() && frame.extra.is_empty() && frame.filters.is_empty() {
        return Ok(None);
    }
    let common = asked(frame).map(|(conditions, matching)| (conditions.iter().collect(), matching)).collect();
    let extra = vec![(frame.extra.iter().collect(), Matching::All)];
    visits(scan, scope, bounds, &[(common, frame.conditions.matching), (extra, Matching::All)]).map(Some)
}

fn word(matching: Matching) -> &'static str {
    if matching == Matching::Any { " OR " } else { " AND " }
}

/// Groupes de conditions d'une analyse, sans les vides.
fn asked<'a>(frame: &Frame<'a>) -> impl Iterator<Item = (&'a [Condition], Matching)> + use<'a> {
    let groups = frame.conditions.groups.iter().filter(|group| !group.filters.is_empty());
    groups.map(|group| (&group.filters[..], group.matching))
}

/// Des groupes de conditions, chacun avec ce qui réunit les siennes, et ce qui les réunit.
type Asked<'a> = (Vec<(Vec<&'a Condition>, Matching)>, Matching);

/// Visites de la période qui passent les filtres et remplissent toutes ces exigences.
fn visits(scan: &mut Scan<'_>, scope: &QueryContext, bounds: &str, required: &[Asked<'_>]) -> Result<String, AppError> {
    let frame = scan.frame;
    // Une visite y est celle d'une personne, même quand des groupes se comptent. Les fiches lues ne servent qu'ici : le reste
    // de la lecture joint les siennes.
    let read = (std::mem::take(&mut scan.person), std::mem::take(&mut scan.groups), scan.unit.take());
    let mut clauses = vec![session_where(&mut scan.sql, scope, &frame.range, frame.filters)];
    for (groups, outer) in required {
        let mut parts = Vec::new();
        for (conditions, matching) in groups.iter().filter(|(conditions, _)| !conditions.is_empty()) {
            let inner = conditions.iter().map(|one| on_visit(scan, one, bounds)).collect::<Result<Vec<_>, _>>()?;
            parts.push(format!("({})", inner.join(word(*matching))));
        }
        if !parts.is_empty() {
            clauses.push(format!("({})", parts.join(word(*outer))));
        }
    }
    let people = scan.people();
    (scan.person, scan.groups, scan.unit) = read;
    Ok(format!("SELECT s.id FROM sessions s{people} WHERE {}", clauses.join(" AND ")))
}

/// Ce que doit remplir un départ : sa visite, dont `visit` est le numéro, et quand des groupes se comptent, celui qui part
/// pour ce qu'on demande à son type ; un autre groupe de la même visite ne le remplit pas à sa place. `own` reçoit une
/// condition sur ce groupe, écrite sur la lecture de `scan`, et rend de quoi la lire.
pub(super) fn departs(
    scan: &mut Scan<'_>,
    scope: &QueryContext,
    bounds: &str,
    visit: &str,
    mut own: impl FnMut(String) -> String,
) -> Result<Option<String>, AppError> {
    let frame = scan.frame;
    let extra = (!frame.extra.is_empty()).then_some((frame.extra, Matching::All));
    if !asked(frame).chain(extra).any(|(conditions, _)| conditions.iter().any(|one| scan.on_unit(one))) {
        return Ok(entries(scan, scope, bounds)?.map(|visits| format!("{visit} IN ({visits})")));
    }
    let mut split = |(conditions, matching): (&[Condition], Matching)| -> Result<String, AppError> {
        let (its, others): (Vec<&Condition>, Vec<&Condition>) = conditions.iter().partition(|one| scan.on_unit(one));
        let mut parts = Vec::new();
        if !its.is_empty() {
            let inner = its.iter().map(|one| scan.condition(one, At::Visit)).collect::<Result<Vec<_>, _>>()?;
            parts.push(own(format!("({})", inner.join(word(matching)))));
        }
        if !others.is_empty() {
            let visits = visits(scan, scope, bounds, &[(vec![(others, matching)], Matching::All)])?;
            parts.push(format!("{visit} IN ({visits})"));
        }
        Ok(format!("({})", parts.join(word(matching))))
    };
    let common = asked(frame).map(&mut split).collect::<Result<Vec<_>, _>>()?;
    let mut clauses = extra.map(&mut split).transpose()?.into_iter().collect::<Vec<_>>();
    if !common.is_empty() {
        clauses.push(format!("({})", common.join(word(frame.conditions.matching))));
    }
    if !frame.filters.is_empty() {
        clauses.push(format!("{visit} IN ({})", visits(scan, scope, bounds, &[])?));
    }
    Ok(Some(clauses.join(" AND ")))
}

/// Vrai si une des conditions de l'analyse se cherche parmi les événements des visites.
pub(super) fn reads_events(scan: &Scan<'_>) -> bool {
    let common = scan.frame.conditions.groups.iter().flat_map(|group| &group.filters);
    common.chain(scan.frame.extra).any(|one| on_event(one) && !scan.on_unit(one))
}

/// Les mêmes, pour une lecture qui n'a pas déjà borné les événements.
pub(super) fn chosen(scan: &mut Scan<'_>, scope: &QueryContext) -> Result<Option<String>, AppError> {
    // PostgreSQL refuse un paramètre qui ne sert pas : seules certaines conditions lisent des événements.
    let range = &scan.frame.range;
    let bounds = if reads_events(scan) { walks::bounds(&mut scan.sql, scope, range) } else { String::new() };
    entries(scan, scope, &bounds)
}

/// Vrai si l'événement `e` remplit une des étapes, sans regarder ce qu'elle demande à la visite.
pub(super) fn fits(scan: &mut Scan<'_>, funnel: &Funnel, goals: &[Option<Goal>]) -> Result<String, AppError> {
    let bare = |one: &Series| {
        let mut one = one.clone();
        one.filters.retain(early);
        one.math = Math::Total;
        one
    };
    let steps: Vec<Series> = funnel.series.iter().map(bare).collect();
    Ok(format!("(({}) <> 0)", mask(scan, &steps.iter().collect::<Vec<_>>(), goals, scan.frame.range.end)?.text))
}

/// Un bit par série, sur l'événement `e`, et ce que vise au moins l'une d'elles. Les conditions sur la visite se
/// vérifient après la jointure : `later` les rend, avec leur bit.
struct Mask {
    text: String,
    targets: Vec<String>,
    later: Vec<(i32, Vec<String>)>,
}

/// `end` : la fin de ce qui se lit.
fn mask(scan: &mut Scan<'_>, series: &[&Series], goals: &[Option<Goal>], end: DateTime<Utc>) -> Result<Mask, AppError> {
    let mut out = Mask { text: String::from("0"), targets: Vec::new(), later: Vec::new() };
    for (rank, one) in series.iter().enumerate() {
        let bit = 1 << rank;
        let goal = goals.get(rank).and_then(Option::as_ref);
        let target = scan.target(one, goal)?;
        let mut clauses = vec![format!("({target})")];
        let mut later = Vec::new();
        if one.math == Math::FirstEver {
            let range = DayRange { end, ..scan.frame.range };
            match firsts::step(&mut scan.sql, scan.scope, scan.frame, range, one, goal)? {
                First::Event(clause) => clauses.push(clause),
                First::Visit(clause) => later.push(clause),
            }
        }
        for condition in &one.filters {
            if early(condition) {
                clauses.push(scan.condition(condition, At::Event)?);
            } else {
                later.push(scan.condition(condition, At::Visit)?);
            }
        }
        out.text.push_str(&format!(" + CASE WHEN {} THEN {bit} ELSE 0 END", clauses.join(" AND ")));
        out.targets.push(format!("({target})"));
        if !later.is_empty() {
            out.later.push((bit, later));
        }
    }
    Ok(out)
}

impl Mask {
    /// Le masque une fois la visite connue.
    fn after(&self, column: &str) -> String {
        let kept = !self.later.iter().fold(0, |all, (bit, _)| all | bit);
        let mut out = if self.later.is_empty() { column.to_string() } else { format!("({column} & ({kept}))") };
        for (bit, clauses) in &self.later {
            out.push_str(&format!(" + CASE WHEN {} THEN {column} & {bit} ELSE 0 END", clauses.join(" AND ")));
        }
        out
    }
}

/// Valeurs d'une répartition dont le calcul compte les entrées avant de choisir, au plus.
const MOST_VALUES: usize = 10_000;

/// Lit un entonnoir. Rend les valeurs montrées de sa répartition, et ce que chacune compte.
pub async fn read(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Reading<'_>,
) -> Result<(Vec<Vec<String>>, Outcome), AppError> {
    let (values, mut calculator) = pass(client, scope, frame, asked).await?;
    if asked.labels.is_some() || frame.by.is_empty() {
        return Ok((values, calculator.finish()));
    }
    let mut best = calculator.best(frame.limit as usize);
    if frame.cuts.is_some() {
        // Des tranches se suivent dans l'ordre des nombres ; ce qui n'en est pas un vient après elles.
        let from = |rank: &usize| values.get(*rank).and_then(|labels| bins::bounds(labels.first()?));
        best.sort_by(|a, b| match (from(a), from(b)) {
            (Some((a, _)), Some((b, _))) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
            (a, b) => b.is_some().cmp(&a.is_some()),
        });
    }
    let chosen: Vec<Vec<String>> = best.iter().filter_map(|rank| values.get(*rank).cloned()).collect();
    if calculator.knows(&best) {
        calculator.keep(&best);
        return Ok((chosen, calculator.finish()));
    }
    // Une valeur que la base classait loin compte plus que d'autres : une seconde lecture, avec les bonnes.
    let more = calculator.finish().more;
    let (_, calculator) = pass(client, scope, frame, &Reading { labels: Some(&chosen), ..*asked }).await?;
    Ok((chosen, Outcome { more, ..calculator.finish() }))
}

/// Une lecture. Rend les valeurs proposées par la base, ou celles qu'on lui a données.
async fn pass(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Reading<'_>,
) -> Result<(Vec<Vec<String>>, Calculator), AppError> {
    let Reading { funnel, goals, labels, now, stop, tracked, trace, seek } = *asked;
    let person = funnel.across == Across::Visitor;
    // La base ne sait pas quel chemin sera retenu : elle propose bien plus de valeurs qu'il n'en faut, et le calcul choisit.
    // Les premières se comptent en entier ; des autres, les seules entrées.
    let every = funnel.attribution == Attribution::Every;
    let most = if every { tracked.min(MOST_VALUES) } else { MOST_VALUES };
    let near = labels.map_or((frame.limit as usize * 2).max(20).min(most), <[_]>::len);
    let far = if labels.is_some() || frame.by.is_empty() { 0 } else { most - near };
    let values = (!frame.by.is_empty()).then_some(near);
    let rules = funnel.rules(scope.exempt);
    let mut calculator =
        Calculator::new(rules, !person, values, frame.buckets.starts.len(), now.timestamp_millis(), scope.exempt)
            .watching(far)
            .seeking(seek)
            .tracing(trace)
            .stopping(stop);
    if frame.buckets.void.len() == frame.buckets.starts.len() {
        return Ok((labels.map(<[_]>::to_vec).unwrap_or_default(), calculator));
    }

    let mut scan = Scan::bare(scope, frame).counting(funnel.group.as_deref())?;
    let (project, start) = (scan.sql.bind(scope.id), scan.sql.bind(frame.range.start));
    let end = scan.sql.bind(frame.range.end);
    let last = scan.sql.bind(asked.end(frame));
    let bounds = format!("e.project_id = {project} AND e.ts >= {start} AND e.ts < {last}");
    let started = departs(&mut scan, scope, &bounds, "s.id", |own| own)?;

    let read = asked.end(frame);
    let steps = mask(&mut scan, &funnel.series.iter().collect::<Vec<_>>(), goals, read)?;
    let excluded = funnel.exclude.iter().map(|one| &one.what).collect::<Vec<_>>();
    let barred = mask(&mut scan, &excluded, goals.get(funnel.series.len()..).unwrap_or_default(), read)?;
    let mut targets = [&steps.targets[..], &barred.targets[..]].concat();
    if funnel.order == Order::Strict {
        targets.push(action_sql("e.name"));
    }

    let split = scan.labels()?;
    let step = scan.step();
    let mut visits = vec![format!("s.project_id = {project}"), format!("s.anchor_at >= {start}")];
    let entry = if person {
        visits.push(format!("s.anchor_at < {last}"));
        let within = std::iter::once(format!("s.anchor_at < {end}")).chain(started);
        format!("CASE WHEN {} THEN {step} END", within.collect::<Vec<_>>().join(" AND "))
    } else {
        visits.push(format!("s.anchor_at < {end}"));
        visits.extend(started);
        step
    };
    let people = scan.people();
    let grouped = scan.in_group().map_or_else(String::new, |clause| format!(" AND {clause}"));
    let hits = format!(
        "SELECT {split}{who} AS who, s.actor_id AS visitor, {visit} AS visit, {event} AS event, {known} AS known, e.ts, e.uuid, {mask} AS mask,
                {barred} AS barred, {entry} AS at
           FROM (SELECT e.session_id, e.ts, e.uuid, {steps} AS mask, {out} AS barred{texts}{unit}
                   FROM events e WHERE {bounds} AND ({targets}){grouped} OFFSET 0) e
           {visit_of}{people}
          WHERE {visits}",
        who = if person { "s.actor_id" } else { "s.id" },
        visit = if stop.is_some() || trace > 0 { "s.id" } else { "0::int8" },
        event = if stop.is_some() { EVENT } else { "0::int8" },
        known = if person { "s.identified" } else { "true" },
        mask = steps.after("e.mask"),
        barred = barred.after("e.barred"),
        steps = steps.text,
        out = barred.text,
        texts = columns(&scan.read),
        unit = scan.group_column(),
        visit_of = scan.visit(),
        targets = targets.join(" OR "),
        visits = visits.join(" AND "),
    );

    let all = (1 << funnel.series.len()) - 1;
    // Une suite commence à sa première étape ; sans ordre, à n'importe laquelle.
    let first = if funnel.order == Order::Any { all } else { 1 };
    let useful = if funnel.order == Order::Strict { "true" } else { "(h.mask <> 0 OR h.barred <> 0)" };
    // Au même instant, dans l'ordre des étapes.
    let place = "CASE WHEN h.mask = 0 THEN 2147483647 ELSE h.mask & -h.mask END";
    let columns = "h.who, h.visitor, h.known, (EXTRACT(EPOCH FROM h.ts) * 1000)::int8 AS ms, h.mask, h.barred, h.at, h.visit, h.event";
    let kept = format!("{useful} AND (h.known OR (h.at IS NOT NULL AND h.mask & {first} <> 0))");
    scan.sql.text = if frame.by.is_empty() {
        format!(
            "WITH hits AS ({hits})
             SELECT {columns}, 0::int4 AS rank, false AS blank, NULL::text[] AS labels
               FROM hits h WHERE {kept} ORDER BY h.who, h.known, h.ts, {place}, h.mask, h.uuid"
        )
    } else {
        // Une de plus que le calcul n'en suit : elle dit qu'il en reste.
        let limit = (near + far + usize::from(every)) as i64;
        let (top, on) = ranked(&mut scan, labels, &score(funnel, all), true, limit);
        let shown = (0..frame.by.len()).map(|rank| format!("t.l{rank}")).collect::<Vec<_>>().join(", ");
        let blank = (0..frame.by.len()).map(|rank| format!("h.l{rank} = ''")).collect::<Vec<_>>().join(" AND ");
        // Les valeurs montrées d'abord, dans leur ordre.
        format!(
            "WITH hits AS ({hits}), top AS ({top})
             SELECT who, visitor, known, ms, mask, barred, at, visit, event, rank, blank, labels FROM (
                 SELECT t.rank::int8 AS who, 0::int8 AS visitor, true AS known, 0::int8 AS ms, 0 AS mask, 0 AS barred,
                        NULL::timestamp AS at, 0::int8 AS visit, 0::int8 AS event, t.rank, false AS blank, ARRAY[{shown}] AS labels,
                        NULL::timestamptz AS ts, 0 AS place, NULL::uuid AS uuid
                   FROM top t
                 UNION ALL
                 SELECT {columns}, COALESCE(t.rank, 0), {blank}, NULL::text[], h.ts, {place}, h.uuid
                   FROM hits h LEFT JOIN top t ON {on} WHERE {kept}) u
              ORDER BY labels IS NULL, who, known, ts, place, mask, uuid"
        )
    };

    let mut values = Vec::new();
    let rows = client.query_raw(&scan.sql.text, scan.sql.refs()).await?;
    pin_mut!(rows);
    let mut lines = 0;
    while let Some(row) = rows.try_next().await? {
        lines += 1;
        if lines % BREATH == 0 {
            tokio::task::yield_now().await;
        }
        if let Some(labels) = row.get::<_, Option<Vec<String>>>(11) {
            values.push(labels);
            continue;
        }
        calculator.push(&Hit {
            who: row.get(0),
            visitor: row.get(1),
            visit: row.get(7),
            event: row.get(8),
            known: row.get(2),
            ts: row.get(3),
            mask: row.get::<_, i32>(4) as u16,
            excluded: row.get::<_, i32>(5) as u8,
            entry: row.get::<_, Option<NaiveDateTime>>(6).and_then(|at| frame.buckets.rank(at)),
            rank: row.get::<_, i32>(9) as usize,
            blank: row.get(10),
        });
    }
    if every && labels.is_none() && values.len() > near + far {
        values.pop();
        calculator.missing();
    }
    Ok((values, calculator))
}

/// Qui compte dans le nombre que vise `asked.seek`.
pub async fn who(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Reading<'_>,
) -> Result<Who, AppError> {
    let (_, Outcome { mut found, .. }) = read(client, scope, frame, asked).await?;
    if found.len() >= MOST_FOUND {
        return Err(crowded());
    }
    found.sort_unstable();
    found.dedup();
    Ok(Who::known(found))
}

pub(super) fn crowded() -> AppError {
    AppError::TooHeavy("Trop de monde derrière ce nombre : choisissez une période plus courte.".into())
}

/// Qui passe par l'étape `asked.stop`, et quand.
pub(super) async fn stops(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Reading<'_>,
) -> Result<Vec<Stop>, AppError> {
    let (_, Outcome { stops, .. }) = read(client, scope, frame, asked).await?;
    if stops.len() > MOST_STOPS {
        return Err(AppError::TooHeavy(
            "Trop de monde à cette étape pour en suivre chacun : choisissez une période plus courte.".into(),
        ));
    }
    Ok(stops)
}

/// Les étapes du même instant, comme PostgreSQL écrit un tableau ; None sans aucune.
pub(super) fn near(stop: &Stop) -> Option<String> {
    let events: Vec<String> = stop.near.iter().map(i64::to_string).collect();
    (!events.is_empty()).then(|| format!("{{{}}}", events.join(",")))
}

/// Où vont ceux qui s'arrêtent à une étape.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FunnelNext)]
pub struct Next {
    /// Combien franchissent cette étape sans franchir la suivante. Sans ordre : combien en ont fait autant que le rang de
    /// celle-ci, et pas une de plus.
    stopped: u64,
    /// Ceux dont la visite finit sans autre page.
    left: u64,
    /// La page qu'ils voient ensuite dans la même visite, de la plus à la moins suivie.
    pages: Vec<NextPage>,
    /// Ceux qui voient une autre page que celles-là.
    others: u64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FunnelNextPage)]
pub struct NextPage {
    path: String,
    count: u64,
}

/// Lit où vont ceux qui s'arrêtent à l'étape `asked.stop`.
pub async fn next(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Reading<'_>,
) -> Result<Next, AppError> {
    // L'étape suivante est au choix de qui demande : une page que presque personne n'a vue s'y trahirait.
    if scope.exempt {
        return Err(exempt::closed("la suite d'une étape dépend de la suivante, et pourrait trahir une page peu vue."));
    }
    let stops = stops(client, scope, frame, asked).await?;
    let stopped = stops.len() as u64;
    let mut sql = Sql::new();
    let (project, start, last) = (sql.bind(scope.id), sql.bind(frame.range.start), sql.bind(asked.end(frame)));
    let mut list = |read: fn(&Stop) -> i64| sql.bind(stops.iter().map(read).collect::<Vec<i64>>());
    let (visits, instants, events) = (list(|one| one.visit), list(|one| one.at.ts), list(|one| one.at.event));
    let near = sql.bind(stops.iter().map(near).collect::<Vec<_>>());
    sql.text = format!(
        "SELECT path, COUNT(*), (SUM(COUNT(*)) OVER ())::int8 FROM (
             SELECT DISTINCT ON (p.visit) e.path
               FROM unnest({visits}::int8[], {instants}::int8[], {events}::int8[], {near}::text[]) AS p(visit, ms, event, near)
               JOIN events e ON e.session_id = p.visit AND (EXTRACT(EPOCH FROM e.ts) * 1000)::int8 >= p.ms
                AND ((EXTRACT(EPOCH FROM e.ts) * 1000)::int8 > p.ms
                     OR ({EVENT} <> p.event AND {EVENT} <> ALL(COALESCE(p.near, '{{}}')::int8[])))
              WHERE e.project_id = {project} AND e.ts >= {start} AND e.ts < {last} AND e.name = '{PAGEVIEW}'
              ORDER BY p.visit, e.ts, e.uuid) seen
          GROUP BY path ORDER BY 2 DESC, path COLLATE \"C\" LIMIT {NEXT_PAGES}"
    );
    let rows = client.query(&sql.text, &sql.refs()).await?;
    let count = |row: &Row, column: usize| row.get::<_, i64>(column).unsigned_abs();
    let went = rows.first().map_or(0, |row| count(row, 2));
    let pages: Vec<NextPage> = rows.iter().map(|row| NextPage { path: row.get(0), count: count(row, 1) }).collect();
    let others = went - pages.iter().map(|one| one.count).sum::<u64>();
    Ok(Next { stopped, left: stopped.saturating_sub(went), pages, others })
}

/// Ce qui classe les valeurs proposées : combien de visites ou de personnes portent chacune là où elle peut compter.
/// Jamais moins que ce qu'elle comptera.
fn score(funnel: &Funnel, every: i32) -> String {
    let by = funnel.breakdown.as_ref().map(|one| &one.by[..]).unwrap_or_default();
    // Ce qui ne change pas d'une étape à l'autre se lit à la première.
    let fixed = by.iter().all(|one| match one.on {
        On::Event | On::Group => false,
        // Une page a toujours une adresse, pas toujours un titre.
        On::Page => funnel.attribution == Attribution::First && one.key != "title",
        On::Session => funnel.across == Across::Visit,
        On::Person | On::Cohort => true,
    });
    let at = funnel.at.as_ref().and_then(|at| funnel.series.iter().position(|one| one.id == *at));
    let steps = match funnel.attribution {
        Attribution::Step => 1 << at.unwrap_or_default(),
        Attribution::First | Attribution::Last if fixed && funnel.order != Order::Any => 1,
        // La même valeur à toutes les étapes l'est à la première.
        Attribution::Every if funnel.order != Order::Any => 1,
        _ => every,
    };
    let entry = if steps == 1 { " AND h.at IS NOT NULL" } else { "" };
    format!("COUNT(DISTINCT h.who) FILTER (WHERE h.known AND h.mask & {steps} <> 0{entry})")
}
