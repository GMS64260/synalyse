//! Premières fois : ce qu'une personne reconnue fait pour la première fois de toujours, dans ce que le site garde encore.
//! Celle de tout le site, sans condition, est écrite sur la fiche de chacun.

use super::Sql;
use super::goals::Goal;
use super::journeys::chosen;
use super::trends::{Frame, Scan, alone};
use crate::analysis::insight::{Series, What};
use crate::error::AppError;
use crate::store::{DayRange, QueryContext, day_start};

/// Vrai si la première fois est la première visite.
pub(super) fn whole(series: &Series) -> bool {
    series.what() == What::Everything && series.filters.is_empty()
}

/// Les jours à lire pour savoir que rien n'a eu lieu avant : tout ce que le site garde, jusqu'à la fin de `range`.
pub(super) fn since(scope: &QueryContext, frame: &Frame<'_>, range: DayRange) -> Result<DayRange, AppError> {
    let first = frame.kept.detail_from.max(frame.kept.measured_from);
    let from = first.map_or(range.from, |first| first.min(range.from));
    let start = day_start(from, scope.tz).ok_or_else(|| AppError::bad("Date invalide."))?;
    Ok(DayRange { from, start, ..range })
}

/// Vrai si la visite `visit` est la première de la personne dont `person` est la fiche. Celle-ci garde l'instant de son
/// premier événement reconnu, même une fois ce détail effacé : une visite commencée ensuite n'est plus la première. Celle
/// qui le contient a pu commencer avant lui, anonyme, et même la veille.
pub(super) fn earliest(person: &str, visit: &str) -> String {
    format!("{person}.first_seen >= {visit}.started_at")
}

/// Une ligne par personne dont la première fois a lieu pendant la période et remplit les conditions de l'analyse, avec
/// les colonnes qu'attend `trends::lines` : la valeur de chaque critère, le pas, et qui.
pub(super) fn hits<'a>(
    scope: &'a QueryContext,
    frame: &'a Frame<'a>,
    series: &Series,
    goal: Option<&Goal>,
) -> Result<(Scan<'a>, String), AppError> {
    let whole = whole(series);
    let range = if whole { frame.range } else { since(scope, frame, frame.range)? };
    let mut scan = Scan::bare(scope, frame).before_conditions(&range, series, goal)?;
    let (ts, step, labels) = (scan.instant(), scan.step(), scan.labels()?);
    // Les conditions de l'analyse portent sur une première visite tout entière, comme dans un entonnoir ou une rétention.
    let visit = series.what() == What::Everything && series.filters.iter().all(|one| alone(one.on));
    let visits = if visit { chosen(&mut scan, scope)? } else { None };
    let holds = match visits {
        Some(visits) => format!("s.id IN ({visits})"),
        None if whole => String::from("true"),
        None => scan.holds()?,
    };
    // De deux gestes du même instant, toujours le même.
    let ties: String = scan.ties()?.iter().map(|text| format!(", ({text}) COLLATE \"C\"")).collect();
    let source = scan.source();
    let born = if whole {
        let project = scan.sql.bind(scope.id);
        let first = earliest("b", "s");
        format!(
            " AND EXISTS (SELECT 1 FROM persons b WHERE b.project_id = {project} AND b.id = s.actor_id AND {first})"
        )
    } else {
        String::new()
    };
    let shown: String = (0..frame.by.len()).map(|rank| format!("h.l{rank}, ")).collect();
    let text = format!(
        "SELECT {shown}h.at, h.who
           FROM (SELECT DISTINCT ON (s.actor_id) {labels}{step} AS at, s.actor_id AS who, ({holds}) AS holds
                   FROM {source} AND s.identified{born} ORDER BY s.actor_id, {ts}, s.id, holds DESC{ties}) h
          WHERE h.holds"
    );
    Ok((scan, text))
}

/// Ce que doit remplir une étape d'entonnoir faite pour la première fois.
pub(super) enum First {
    /// Sur l'événement `e`.
    Event(String),
    /// Sur la visite `s` : c'est la première de la personne, ou la première qui remplit les conditions de l'étape.
    Visit(String),
}

/// Condition d'une première fois, dont les paramètres suivent ceux de `sql`. `range` : tout ce que lit l'entonnoir.
pub(super) fn step(
    sql: &mut Sql,
    scope: &QueryContext,
    frame: &Frame<'_>,
    range: DayRange,
    series: &Series,
    goal: Option<&Goal>,
) -> Result<First, AppError> {
    if whole(series) {
        let (project, start, end) = (sql.bind(scope.id), sql.bind(range.start), sql.bind(range.end));
        let born = earliest("b", "f");
        return Ok(First::Visit(format!(
            "s.id IN (SELECT DISTINCT ON (f.actor_id) f.id FROM sessions f
                        JOIN persons b ON b.project_id = {project} AND b.id = f.actor_id AND {born}
                       WHERE f.project_id = {project} AND f.identified AND f.anchor_at >= {start} AND f.anchor_at < {end}
                       ORDER BY f.actor_id, f.anchor_at, f.id)"
        )));
    }
    let range = since(scope, frame, range)?;
    let conditions = Default::default();
    let buckets = frame.buckets.clone();
    let bare = Frame { by: &[], cuts: None, conditions: &conditions, extra: &[], buckets, ..*frame };
    let mut scan = Scan::bare(scope, &bare);
    std::mem::swap(&mut scan.sql, sql);
    let mut scan = scan.before_conditions(&range, series, goal)?;
    let first = if scan.on_visits() {
        let source = scan.source();
        First::Visit(format!(
            "s.id IN (SELECT DISTINCT ON (s.actor_id) s.id FROM {source} AND s.identified
                       ORDER BY s.actor_id, s.anchor_at, s.id)"
        ))
    } else {
        let ts = scan.instant();
        scan.read.push("e.uuid".into());
        let uuid = format!("e.x{}", scan.read.len() - 1);
        let source = scan.source();
        // Tous ceux du premier instant : le calcul les répartit au mieux entre les étapes.
        First::Event(format!(
            "e.uuid IN (SELECT f.uuid FROM (SELECT {uuid} AS uuid, RANK() OVER (PARTITION BY s.actor_id ORDER BY {ts}) AS rank
                                              FROM {source} AND s.identified) f WHERE f.rank = 1)"
        ))
    };
    std::mem::swap(&mut scan.sql, sql);
    Ok(first)
}
