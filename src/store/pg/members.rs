//! Personnes d'une cohorte (`crate::analysis::cohort`) : celles que ses règles choisissent, et leur rangement.
//!
//! Ce que chaque règle cherche se lit une fois, à part (`r0`, `r1`…), avec les mêmes lectures que les analyses. Chaque
//! fiche du site se compare ensuite à ces ensembles : « ne l'a jamais fait » retient aussi qui n'est jamais venu.

use std::collections::BTreeSet;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use tokio_postgres::{GenericClient, Row};

use super::behind::Who;
use super::goals::{self, Goal};
use super::trends::{self, At, Frame, Kept, Scan};
use super::{Sql, firsts};
use crate::analysis::cohort::{Rule, Rules, Than, last};
use crate::analysis::insight::{Matching, Series, What, Where};
use crate::analysis::interval::{Buckets, Interval};
use crate::analysis::period::Span;
use crate::error::AppError;
use crate::meta::cohorts;
use crate::store::{DayRange, Filters, QueryContext, day_start};

/// Lecture des règles d'une cohorte, au jour de `now`.
struct Reading<'a> {
    scope: &'a QueryContext,
    today: NaiveDate,
    /// Premier jour dont le détail est gardé.
    since: NaiveDate,
    goals: &'a [Goal],
}

/// Les personnes que ces règles choisissent.
pub async fn chosen(
    client: &impl GenericClient,
    scope: &QueryContext,
    rules: &Rules,
    now: DateTime<Utc>,
) -> Result<Who, AppError> {
    let cited: Vec<i64> = rules.cohorts().into_iter().collect();
    cohorts::known(&cohorts::contents(client, scope.id, &cited).await?)?;
    let kept = trends::kept(client, scope).await?;
    let mut found = Vec::new();
    for id in rules.goals() {
        let goal = goals::find(client, scope.id, id).await?;
        found.push(goal.ok_or_else(|| AppError::bad("Un objectif que comptent ces règles n'existe plus."))?);
    }
    let today = now.with_timezone(&scope.tz).date_naive();
    let since = kept.detail_from.max(kept.measured_from).map_or(today, |first| first.min(today));
    write(&Reading { scope, today, since, goals: &found }, kept, rules)
}

/// Ce que réunit une période qui n'a pas commencé.
const NOBODY: &str = "SELECT NULL::int8 AS who WHERE false";

/// Une règle : ce qu'elle demande à chaque fiche, `p`.
enum Test {
    /// Être dans l'ensemble lu à ce rang.
    Found(usize),
    /// Être dans la cohorte jointe à ce rang.
    Member(usize),
    Trait(String),
}

fn write(reading: &Reading<'_>, kept: Kept, rules: &Rules) -> Result<Who, AppError> {
    let scope = reading.scope;
    let (range, buckets) = (
        reading.range(Span { from: reading.today, to: reading.today })?,
        Buckets::new(Interval::Day, reading.today, reading.today, scope.tz, Utc::now()),
    );
    let (filters, conditions) = (Filters::default(), Where::default());
    let frame = Frame {
        range,
        buckets,
        filters: &filters,
        extra: &[],
        conditions: &conditions,
        by: &[],
        limit: 0,
        cuts: None,
        kept,
        kinds: &[],
    };
    let mut scan = Scan::bare(scope, &frame);
    let (mut with, mut cohorts) = (Vec::new(), Vec::new());
    // Les ensembles d'abord ; les propriétés de la fiche se lisent toutes ensemble, à la fin.
    for rule in rules.rules() {
        match rule {
            Rule::Person(_) => {}
            Rule::Cohort(one) => cohorts.push(one.cohort),
            _ => {
                let (next, text) = reading.rule(scan, rule)?;
                with.push(format!("r{} AS MATERIALIZED ({text})", with.len()));
                scan = next.next();
            }
        }
    }
    let (mut sets, mut joined) = (0, 0);
    let rank = |of: &mut usize| {
        *of += 1;
        *of - 1
    };
    let mut groups = Vec::with_capacity(rules.groups.len());
    let word = |matching: Matching| if matching == Matching::Any { " OR " } else { " AND " };
    for group in &rules.groups {
        let mut parts = Vec::with_capacity(group.rules.len());
        for rule in &group.rules {
            let test = match rule {
                Rule::Person(one) => Test::Trait(scan.condition(&one.filter, At::Visit)?),
                Rule::Cohort(_) => Test::Member(rank(&mut joined)),
                _ => Test::Found(rank(&mut sets)),
            };
            let none = if rule.negated() { "IS NULL" } else { "IS NOT NULL" };
            parts.push(match test {
                Test::Found(rank) => format!("r{rank}.who {none}"),
                Test::Member(rank) => format!("c{rank}.person_id {none}"),
                Test::Trait(text) => format!("({text})"),
            });
        }
        groups.push(format!("({})", parts.join(word(group.matching))));
    }
    let holds = groups.join(word(rules.matching));
    let project = scan.sql.bind(scope.id);
    let mut text = format!(
        "SELECT p.id AS who FROM (SELECT q.id{} FROM persons q WHERE q.project_id = {project} AND q.deleted_at IS NULL OFFSET 0) p",
        trends::columns(&scan.person)
    );
    for rank in 0..sets {
        text.push_str(&format!(" LEFT JOIN r{rank} ON r{rank}.who = p.id"));
    }
    for (rank, cohort) in cohorts.into_iter().enumerate() {
        let cohort = scan.sql.bind(cohort);
        text.push_str(&format!(
            " LEFT JOIN cohort_people c{rank} ON c{rank}.cohort_id = {cohort} AND c{rank}.person_id = p.id"
        ));
    }
    text.push_str(&format!(" WHERE {holds}"));
    Ok(Who { sql: scan.sql, with: with.join(", "), text })
}

impl Reading<'_> {
    fn range(&self, span: Span) -> Result<DayRange, AppError> {
        DayRange::new(span.from, span.to, self.scope.tz).ok_or_else(|| AppError::bad("Date invalide."))
    }

    fn start(&self, day: NaiveDate) -> Result<DateTime<Utc>, AppError> {
        day_start(day, self.scope.tz).ok_or_else(|| AppError::bad("Date invalide."))
    }

    fn goal(&self, what: &Series) -> Option<&Goal> {
        self.goals.iter().find(|goal| Some(goal.id) == what.goal)
    }

    /// Ce que vise `what` pendant `span`, par des personnes reconnues : `FROM … WHERE …`. Une visite et tout ce qu'elle
    /// contient comptent au moment où elle commence, comme dans les analyses.
    fn deeds<'a>(&self, scan: Scan<'a>, what: &Series, span: Span) -> Result<(Scan<'a>, String), AppError> {
        let mut scan = scan.own(&self.range(span)?, what, self.goal(what), &[])?;
        let source = scan.source();
        Ok((scan, format!("{source} AND s.identified")))
    }

    /// La même chose, avec l'instant de chaque geste.
    fn instants<'a>(&self, scan: Scan<'a>, what: &Series, span: Span) -> Result<(Scan<'a>, String, String), AppError> {
        let mut scan = scan.own(&self.range(span)?, what, self.goal(what), &[])?;
        let at = scan.instant();
        let source = scan.source();
        Ok((scan, at, format!("{source} AND s.identified")))
    }

    /// Les personnes, une fois chacune, qui font ce que dit cette règle ; `not` se lit ailleurs.
    fn rule<'a>(&self, scan: Scan<'a>, rule: &Rule) -> Result<(Scan<'a>, String), AppError> {
        // Sans événement choisi, ce sont des visites qui se comptent.
        let count = |what: &Series| if what.what() == What::Everything { "COUNT(DISTINCT s.id)" } else { "COUNT(*)" };
        let all = Span { from: self.since, to: self.today };
        Ok(match rule {
            Rule::Person(_) | Rule::Cohort(_) => return Err(AppError::Internal("règle sans lecture".into())),
            Rule::Did(one) => {
                let Some(span) = one.when.span(self.today, self.since) else { return Ok((scan, NOBODY.into())) };
                let (mut scan, source) = self.deeds(scan, &one.what, span)?;
                let having = match one.times {
                    None => String::new(),
                    Some(times) => {
                        let sign = match times.op {
                            Than::AtLeast => ">=",
                            // Retournée par `Rule::negated`.
                            Than::AtMost => ">",
                            Than::Exactly => "=",
                        };
                        format!(" HAVING {} {sign} {}", count(&one.what), scan.sql.bind(i64::from(times.n)))
                    }
                };
                let text = format!("SELECT s.actor_id AS who FROM {source} GROUP BY s.actor_id{having}");
                (scan, text)
            }
            Rule::First(one) => {
                let Some(span) = one.when.span(self.today, self.since) else { return Ok((scan, NOBODY.into())) };
                let start = self.start(span.from)?;
                if firsts::whole(&one.what) {
                    // Écrite sur la fiche : elle reste connue une fois son détail effacé.
                    let mut scan = scan;
                    let (project, start, end) =
                        (scan.sql.bind(self.scope.id), scan.sql.bind(start), scan.sql.bind(self.range(span)?.end));
                    let text = format!(
                        "SELECT f.id AS who FROM persons f WHERE f.project_id = {project} AND f.first_day IS NOT NULL
                            AND f.first_seen >= {start} AND f.first_seen < {end}"
                    );
                    return Ok((scan, text));
                }
                let (mut scan, source) = self.deeds(scan, &one.what, Span { from: all.from.min(span.from), ..span })?;
                let start = scan.sql.bind(start);
                let text = format!(
                    "SELECT s.actor_id AS who FROM {source} GROUP BY s.actor_id HAVING MIN(s.anchor_at) >= {start}"
                );
                (scan, text)
            }
            Rule::Stopped(one) => {
                let quiet = last(self.today, one.days).from;
                let from = one.before.map_or(all.from, |before| quiet - Duration::days(i64::from(before)));
                let (mut scan, source) = self.deeds(scan, &one.what, Span { from: from.min(self.today), ..all })?;
                let quiet = scan.sql.bind(self.start(quiet)?);
                let text = format!(
                    "SELECT s.actor_id AS who FROM {source} GROUP BY s.actor_id HAVING MAX(s.anchor_at) < {quiet}"
                );
                (scan, text)
            }
            Rule::Resumed(one) => {
                let back = self.start(last(self.today, one.days).from)?;
                let (mut scan, source) = self.deeds(scan, &one.what, all)?;
                let (back, gap) = (scan.sql.bind(back), scan.sql.bind(one.gap as i32));
                let text = format!(
                    "SELECT DISTINCT who FROM (SELECT s.actor_id AS who, s.anchor_at AS at,
                                                      LAG(s.anchor_at) OVER (PARTITION BY s.actor_id ORDER BY s.anchor_at) AS before
                                                 FROM {source}) t
                      WHERE at >= {back} AND before < at - make_interval(days => {gap})"
                );
                (scan, text)
            }
            Rule::Regular(one) => {
                let days = one.unit.days();
                let (mut scan, source) = self.deeds(scan, &one.what, last(self.today, one.of * days))?;
                let (tz, today) = (scan.sql.bind(self.scope.tz.name().to_string()), scan.sql.bind(self.today));
                let (least, times) = (scan.sql.bind(i64::from(one.least)), i64::from(one.times.unwrap_or(1)));
                let times = scan.sql.bind(times);
                let text = format!(
                    "SELECT who FROM (SELECT s.actor_id AS who, ({today}::date - (s.anchor_at AT TIME ZONE {tz}::text)::date) / {days} AS ago
                                        FROM {source} GROUP BY 1, 2 HAVING {} >= {times}) t
                      GROUP BY who HAVING COUNT(*) >= {least}",
                    count(&one.what)
                );
                (scan, text)
            }
            Rule::Then(one) => {
                let Some(span) = one.when.span(self.today, self.since) else { return Ok((scan, NOBODY.into())) };
                let (scan, at, source) = self.instants(scan, &one.what, span)?;
                let first = format!("SELECT s.actor_id AS who, {at} AS at, false AS late FROM {source}");
                let (mut scan, at, source) = self.instants(scan.next(), &one.next, span)?;
                let within = scan.sql.bind(one.within.millis() as f64 / 1000.0);
                // Le dernier « d'abord » avant chaque « ensuite » : s'il est trop loin, les autres le sont aussi. Au même
                // instant, l'un ne suit pas l'autre.
                let text = format!(
                    "SELECT DISTINCT who
                       FROM (SELECT who, at, late, MAX(at) FILTER (WHERE NOT late)
                                        OVER (PARTITION BY who ORDER BY at, late DESC ROWS UNBOUNDED PRECEDING) AS before
                               FROM ({first} UNION ALL SELECT s.actor_id, {at}, true FROM {source}) deeds) t
                      WHERE late AND before >= at - make_interval(secs => {within})"
                );
                (scan, text)
            }
        })
    }
}

/// Personnes rangées dans une cohorte.
pub fn of(cohort: i64) -> Who {
    let mut sql = Sql::new();
    let text = format!("SELECT c.person_id AS who FROM cohort_people c WHERE c.cohort_id = {}", sql.bind(cohort));
    Who { sql, with: String::new(), text }
}

/// Combien de personnes a une cohorte.
pub async fn count(client: &impl GenericClient, cohort: i64) -> Result<i64, AppError> {
    let text = "SELECT COUNT(*) FROM cohort_people WHERE cohort_id = $1";
    Ok(client.query_one(text, &[&cohort]).await?.get(0))
}

/// Personnes rangées en une fois. Ranger une personne retient sa fiche : qui la réunit ou l'efface attend ce paquet, pas
/// toute la cohorte.
const PACK: i64 = 5_000;

/// Écrit ce qui doit changer pour qu'une cohorte ait ces personnes ; `only` : elles seules, les autres en sortent. Aucune
/// fiche n'est retenue ; [`settle`] range ensuite.
pub async fn note(client: &impl GenericClient, cohort: i64, who: Who, only: bool) -> Result<(), AppError> {
    let Who { mut sql, with, text } = who;
    let cohort = sql.bind(cohort);
    let with = if with.is_empty() { with } else { format!("{with}, ") };
    let leave = if only {
        format!(
            " UNION ALL
             SELECT {cohort}::int8, c.person_id, false FROM cohort_people c
              WHERE c.cohort_id = {cohort} AND NOT EXISTS (SELECT 1 FROM found f WHERE f.who = c.person_id)"
        )
    } else {
        String::new()
    };
    sql.text = format!(
        "WITH {with}found AS MATERIALIZED (SELECT DISTINCT who FROM ({text}) counted)
         INSERT INTO cohort_moves (cohort_id, person_id, enters)
         SELECT {cohort}::int8, f.who, true FROM found f
          WHERE NOT EXISTS (SELECT 1 FROM cohort_people c WHERE c.cohort_id = {cohort} AND c.person_id = f.who){leave}"
    );
    client.execute(&sql.text, &sql.refs()).await?;
    Ok(())
}

/// Ce qu'un paquet a rangé.
pub struct Settled {
    pub came: i64,
    pub left: i64,
    /// D'autres attendent.
    pub more: bool,
}

/// Range un paquet de ce que [`note`] a écrit. Une personne effacée depuis n'entre pas ; réunie à une autre, elle lui laisse
/// sa place.
pub async fn settle(client: &impl GenericClient, project: i64, cohort: i64) -> Result<Settled, AppError> {
    let rows = client
        .query(
            "DELETE FROM cohort_moves m
              USING (SELECT person_id FROM cohort_moves WHERE cohort_id = $1 ORDER BY person_id LIMIT $2) pack
              WHERE m.cohort_id = $1 AND m.person_id = pack.person_id RETURNING m.person_id, m.enters",
            &[&cohort, &PACK],
        )
        .await?;
    let more = rows.len() as i64 == PACK;
    let (enter, leave): (Vec<_>, Vec<_>) = rows.iter().partition(|row| row.get::<_, bool>(1));
    let ids = |rows: Vec<&Row>| rows.iter().map(|row| row.get(0)).collect::<Vec<i64>>();
    let mut enter = ids(enter);
    let mut came = 0;
    // Retenir une fiche attend la réunion en cours, qui l'emporte peut-être : on suit alors celle qui reste.
    for _ in 0..3 {
        if enter.is_empty() {
            break;
        }
        let held: Vec<i64> = client
            .query(
                "SELECT id FROM persons WHERE project_id = $1 AND id = ANY($2) AND deleted_at IS NULL
                  ORDER BY id FOR KEY SHARE",
                &[&project, &enter],
            )
            .await?
            .iter()
            .map(|row| row.get(0))
            .collect();
        came += client
            .execute(
                "INSERT INTO cohort_people (cohort_id, project_id, person_id) SELECT $1, $2, unnest($3::int8[])
                 ON CONFLICT DO NOTHING",
                &[&cohort, &project, &held],
            )
            .await? as i64;
        let held: BTreeSet<i64> = held.into_iter().collect();
        enter.retain(|id| !held.contains(id));
        enter = client
            .query(
                "SELECT DISTINCT new_person_id FROM person_overrides
                  WHERE project_id = $1 AND old_person_id = ANY($2) AND session_id = 0",
                &[&project, &enter],
            )
            .await?
            .iter()
            .map(|row| row.get(0))
            .collect();
    }
    let left = client
        .execute("DELETE FROM cohort_people WHERE cohort_id = $1 AND person_id = ANY($2)", &[&cohort, &ids(leave)])
        .await? as i64;
    Ok(Settled { came, left, more })
}

/// Oublie ce qui attendait d'être rangé.
pub async fn forget(client: &impl GenericClient, cohort: i64) -> Result<(), AppError> {
    client.execute("DELETE FROM cohort_moves WHERE cohort_id = $1", &[&cohort]).await?;
    Ok(())
}
