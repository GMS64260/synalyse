//! Ce qui distingue ceux qui vont au bout d'un entonnoir (`crate::analysis::contrast`) : le calcul des étapes dit qui est
//! entré, quand, et qui a fini ; la base compte ensuite ce que chacun a vu, fait, ou porte.

use tokio_postgres::GenericClient;

use super::Sql;
use super::audience::Dimension;
use super::journeys::{self, Reading};
use super::trends::{Frame, Scan};
use crate::analysis::contrast::{Among, Contrast, FEWEST, Line, On};
use crate::analysis::insight::SESSION_KEYS;
use crate::analysis::journey::{Outcome, Trace};
use crate::analysis::steps::{Across, Window};
use crate::error::AppError;
use crate::exempt;
use crate::store::{PAGEVIEW, QueryContext, action_sql};

/// Entrées suivies une à une : au plus une vingtaine de Mio.
const MAX_ENTRIES: usize = 300_000;
/// Pages, événements ou valeurs comparés, les plus courants d'abord.
const MOST_COMPARED: i64 = 2000;
/// Au-delà, une valeur n'est plus un trait, mais un texte.
const MAX_CHARS: i32 = 200;

/// Compare ceux qui vont au bout aux autres. `frame` n'a pas de répartition ; `event` : celui de [`Among::Event`].
pub async fn read(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Reading<'_>,
    (among, event): (Among, &str),
) -> Result<Contrast, AppError> {
    if scope.exempt {
        return Err(exempt::closed("comparer ceux qui vont au bout aux autres croise ce qu'a fait chacun."));
    }
    if asked.funnel.group.is_some() {
        return Err(AppError::bad("Cette comparaison porte sur des visites ou des personnes, pas sur des groupes."));
    }
    let asked = Reading { trace: MAX_ENTRIES + 1, ..*asked };
    let (_, Outcome { traces, whole, .. }) = journeys::read(client, scope, frame, &asked).await?;
    if traces.len() > MAX_ENTRIES {
        return Err(AppError::TooHeavy(
            "Trop d'entrées dans cet entonnoir pour les comparer une à une : choisissez une période plus courte."
                .into(),
        ));
    }
    let recent = asked.funnel.window.map(|_| whole.reached[0].saturating_sub(traces.len() as u64));
    let done = traces.iter().filter(|one| one.until.is_some()).count() as u64;
    let lost = traces.len() as u64 - done;
    if done.min(lost) < FEWEST {
        return Ok(Contrast { recent, ..Contrast::new(done, lost, Vec::new()) });
    }
    let sql = lines(scope, frame, &asked, &traces, (among, event))?;
    let rows = client.query(&sql.text, &sql.refs()).await?;
    let found = rows.iter().map(|row| {
        let (first, key): (bool, Option<String>) = (row.get(0), row.get(1));
        let on = match among {
            Among::Actions if first => On::Page,
            Among::Actions => On::Event,
            Among::Visit => On::Session,
            Among::Person => On::Person,
            Among::Event => On::Property,
        };
        let count = |column: usize| row.get::<_, i64>(column).unsigned_abs();
        Line { on, key, value: row.get(2), done: count(3), lost: count(4) }
    });
    Ok(Contrast { recent, ..Contrast::new(done, lost, found.collect()) })
}

/// Combien ont chaque trait, de part et d'autre.
fn lines(
    scope: &QueryContext,
    frame: &Frame<'_>,
    asked: &Reading<'_>,
    traces: &[Trace],
    (among, event): (Among, &str),
) -> Result<Sql, AppError> {
    let person = asked.funnel.across == Across::Visitor;
    let mut scan = Scan::bare(scope, frame);
    let project = scan.sql.bind(scope.id);
    let mut list = |read: fn(&Trace) -> i64| scan.sql.bind(traces.iter().map(read).collect::<Vec<i64>>());
    let (who, visit) = (list(|one| one.who), list(|one| one.visit));
    let done = scan.sql.bind(traces.iter().map(|one| one.until.is_some()).collect::<Vec<bool>>());
    // Le début de chacun ne sert qu'à lire ce qu'il a fait en chemin.
    let (rows, from) = match among {
        Among::Actions | Among::Event => {
            let window = asked.funnel.window.map(Window::millis);
            let last = |one: &Trace| one.until.or(window.map(|window| one.from + window + 1)).unwrap_or(i64::MAX);
            let begun = scan.sql.bind(traces.iter().map(|one| one.from).collect::<Vec<i64>>());
            let ended = scan.sql.bind(traces.iter().map(last).collect::<Vec<i64>>());
            let (start, end) = (scan.sql.bind(frame.range.start), scan.sql.bind(asked.end(frame)));
            // Une étape de l'entonnoir distingue par définition ceux qui la franchissent.
            let step = journeys::fits(&mut scan, asked.funnel, asked.goals)?;
            let (value, wanted) = if among == Among::Event {
                let event = scan.sql.bind(event.to_string());
                (properties("e.props"), format!("e.name = {event}::text"))
            } else {
                let value = format!(
                    "(VALUES (e.name = '{PAGEVIEW}', NULL::text, CASE WHEN e.name = '{PAGEVIEW}' THEN e.path ELSE e.name END)) v(first, key, value)"
                );
                (value, action_sql("e.name"))
            };
            let events = if person {
                format!(
                    "JOIN sessions s ON s.project_id = {project} AND s.actor_id = u.who AND s.identified
                      AND s.anchor_at >= {start} AND s.anchor_at < {end}
                     JOIN events e ON e.session_id = s.id"
                )
            } else {
                "JOIN events e ON e.session_id = u.who".to_string()
            };
            let from = format!(
                "{events} AND e.project_id = {project} AND e.ts >= {start} AND e.ts < {end} AND {wanted} AND NOT {step}
                      AND (EXTRACT(EPOCH FROM e.ts) * 1000)::int8 >= u.begun AND (EXTRACT(EPOCH FROM e.ts) * 1000)::int8 < u.ended
                    CROSS JOIN LATERAL {value}"
            );
            let rows = format!(
                "unnest({who}::int8[], {visit}::int8[], {done}::bool[], {begun}::int8[], {ended}::int8[]) AS u(who, visit, done, begun, ended)"
            );
            (rows, from)
        }
        Among::Visit => {
            // La page de sortie est celle où l'on s'arrête : elle dit l'issue, pas ce qui y mène.
            let values =
                SESSION_KEYS.iter().filter(|key| **key != "exit").filter_map(|key| match Dimension::parse(key) {
                    Some(Dimension::Session(_, expression)) => Some(format!("(false, '{key}', {expression})")),
                    _ => None,
                });
            let values = values.collect::<Vec<_>>().join(", ");
            let from = format!(
                "JOIN sessions s ON s.id = u.visit AND s.project_id = {project}
                 CROSS JOIN LATERAL (VALUES {values}) v(first, key, value)"
            );
            (format!("unnest({who}::int8[], {visit}::int8[], {done}::bool[]) AS u(who, visit, done)"), from)
        }
        Among::Person => {
            let from = format!(
                "JOIN sessions s ON s.id = u.visit AND s.project_id = {project} AND s.identified
                 JOIN persons b ON b.project_id = {project} AND b.id = s.actor_id AND b.deleted_at IS NULL
                 CROSS JOIN LATERAL {}",
                properties("b.properties")
            );
            (format!("unnest({who}::int8[], {visit}::int8[], {done}::bool[]) AS u(who, visit, done)"), from)
        }
    };
    let fewest = scan.sql.bind(FEWEST as i64);
    scan.sql.text = format!(
        "WITH seen AS (SELECT DISTINCT u.who, u.done, v.first, v.key, v.value FROM {rows} {from}
                        WHERE v.value <> '' AND length(v.value) <= {MAX_CHARS})
         SELECT first, key, value, COUNT(*) FILTER (WHERE done), COUNT(*) FILTER (WHERE NOT done) FROM seen
          GROUP BY first, key, value HAVING COUNT(*) >= {fewest}::int8
          ORDER BY COUNT(*) DESC, first, key COLLATE \"C\", value COLLATE \"C\" LIMIT {MOST_COMPARED}"
    );
    Ok(scan.sql)
}

/// Propriétés d'un objet, celles que le site a écrites : ni liste ni objet, ni ce que Synalyse y range.
fn properties(object: &str) -> String {
    format!(
        "(SELECT false, one.key, one.value #>> '{{}}'
            FROM jsonb_each(CASE WHEN jsonb_typeof({object}) = 'object' THEN {object} ELSE '{{}}' END) one
           WHERE left(one.key, 1) <> '$' AND jsonb_typeof(one.value) IN ('string', 'number', 'boolean')) v(first, key, value)"
    )
}
