//! Analyses (`crate::analysis::insight`) : séries dans le temps, assiduité et cycle de vie.
//!
//! - **Une visite et tout ce qu'elle contient comptent au moment où elle commence**, comme dans le reste de
//!   Synalyse : une même question a la même réponse sur tous les écrans. En mode sans bandeau, deux rapports
//!   exacts ne se soustraient donc pas pour isoler une visite qui passe minuit.
//! - **Une série qui porte sur tout le site ou sur les pages vues se lit sur les visites seules** : plusieurs
//!   fois moins de lignes. Les journées archivées, dont il ne reste que des totaux, s'y ajoutent.
//! - **Rien n'est inventé** : un pas dont le détail est effacé, ou d'avant la mesure, n'a pas de valeur ; ce
//!   n'est pas zéro.
//! - Toute valeur venue d'une définition est un paramètre lié, noms de propriétés compris. Les traits d'une
//!   visite passent par la liste blanche de l'audience.
//!
//! Les textes tirés des propriétés se lisent avant la jointure des visites (`OFFSET 0`) : sinon, PostgreSQL
//! emporterait dans ses fichiers temporaires toutes les propriétés de chaque événement.

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use tokio_postgres::GenericClient;

use super::audience::Dimension;
use super::goals::{self, Goal};
use super::{Sql, session_where};
use crate::analysis::insight::{self, Condition, Matching, Math, On, Op, Property, Series, What, Where};
use crate::analysis::interval::Buckets;
use crate::error::AppError;
use crate::exempt;
use crate::store::{DayRange, Filters, PAGE_TITLE, PAGEVIEW, QueryContext, day_start};

/// Ce que lit une analyse : ses jours, ses pas, et ce que ses séries ont en commun.
pub struct Frame<'a> {
    pub range: DayRange,
    pub buckets: Buckets,
    pub filters: &'a Filters,
    pub conditions: &'a Where,
    pub by: &'a [Property],
    /// Valeurs montrées par une répartition ; le reste est réuni.
    pub limit: i64,
    pub kept: Kept,
}

/// Ce que le site a gardé.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kept {
    /// Premier jour mesuré ; None si le site n'a encore rien reçu.
    pub measured_from: Option<NaiveDate>,
    /// Premier jour dont le détail existe encore ; None si aucun jour n'est archivé.
    pub detail_from: Option<NaiveDate>,
}

/// Une courbe et son total sur la période, calculé à part : des visiteurs ne s'additionnent pas.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pub values: Vec<Option<f64>>,
    pub total: Option<f64>,
    /// Des visiteurs de journées archivées y sont additionnés : un majorant.
    pub estimated: bool,
    /// Tous ses jours sont connus : son total est celui de la période.
    pub whole: bool,
}

/// Les courbes d'une série : une par valeur de la répartition, dans l'ordre de `labels`, ou une seule.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawn {
    pub labels: Vec<Vec<String>>,
    pub lines: Vec<Line>,
    /// Tout ce qui n'est pas dans les valeurs montrées ; None s'il n'y a rien.
    pub rest: Option<Line>,
    /// La courbe de cette série quand rien n'a eu lieu.
    pub blank: Line,
    /// Événements dont la propriété à calculer est donnée, mais n'est pas un nombre.
    pub unread: i64,
}

/// Premier jour mesuré et premier jour encore détaillé du site.
pub async fn kept(client: &impl GenericClient, scope: &QueryContext) -> Result<Kept, AppError> {
    let row = client
        .query_one(
            "SELECT LEAST((SELECT MIN(day) FROM audience_archive_days WHERE project_id = $1),
                          (SELECT (MIN(anchor_at) AT TIME ZONE $2::text)::date FROM sessions WHERE project_id = $1)),
                    (SELECT MAX(day) + 1 FROM audience_archive_days WHERE project_id = $1)",
            &[&scope.id, &scope.tz.name()],
        )
        .await?;
    Ok(Kept { measured_from: row.get(0), detail_from: row.get(1) })
}

impl Frame<'_> {
    /// Pas sans réponse possible : d'avant la mesure, ou dont le détail est effacé.
    fn unknown(&self, archives: bool) -> Vec<bool> {
        let steps = &self.buckets;
        steps
            .starts
            .iter()
            .map(|start| {
                let end = steps.interval.next(*start).date();
                self.kept.measured_from.is_none_or(|first| end <= first)
                    || (!archives && self.kept.detail_from.is_some_and(|first| start.date() < first))
            })
            .collect()
    }

    /// Courbe vide : zéro pour un compte, rien pour une moyenne, et rien là où l'on ne sait pas.
    fn blank(&self, math: Math, archives: bool) -> Line {
        let zero = math.counts().then_some(0.0);
        let unknown = self.unknown(archives);
        let whole = !unknown.contains(&true) && self.kept.measured_from.is_some_and(|first| first <= self.range.from);
        let values = unknown.into_iter().map(|unknown| zero.filter(|_| !unknown)).collect();
        Line { values, total: zero, estimated: false, whole }
    }
}

/// Lecture en construction : les visites, avec leurs événements si une expression les demande, et la fiche de
/// leurs personnes.
struct Scan<'a> {
    scope: &'a QueryContext,
    frame: &'a Frame<'a>,
    sql: Sql,
    /// Conditions sur l'événement, vérifiées avant la jointure. None : les visites suffisent.
    events: Option<Vec<String>>,
    /// Conditions vérifiées après la jointure.
    visits: Vec<String>,
    /// Textes lus sur l'événement (`e.x0`…) et sur la personne (`p.x0`…) pour servir après la jointure.
    read: Vec<String>,
    person: Vec<String>,
}

/// Où s'écrit une expression : dans la lecture des événements, ou après la jointure des visites.
#[derive(Clone, Copy, PartialEq)]
enum At {
    Event,
    Visit,
}

/// Nombre porté par un texte, NULL sinon. Quinze chiffres et trente décimales au plus : au-delà, la conversion
/// ou la somme feraient échouer toute la requête, et la clé d'envoi d'un site est publique.
pub fn number_sql(text: &str) -> String {
    format!(
        "(CASE WHEN {text} ~ '^ *[-+]?[0-9]{{1,15}}([.,][0-9]{{0,30}})? *$' THEN replace({text}, ',', '.')::float8 END)"
    )
}

impl<'a> Scan<'a> {
    /// Lecture de ce que vise une série, avec toutes ses conditions. `goal` : son objectif, déjà lu.
    fn new(
        scope: &'a QueryContext,
        frame: &'a Frame<'a>,
        range: &DayRange,
        series: &Series,
        goal: Option<&Goal>,
    ) -> Result<Self, AppError> {
        let mut scan = Scan {
            scope,
            frame,
            sql: Sql::new(),
            events: None,
            visits: Vec::new(),
            read: Vec::new(),
            person: Vec::new(),
        };
        let alone = |on: On| matches!(on, On::Session | On::Person);
        let conditions = frame.conditions.groups.iter().flat_map(|group| &group.filters).chain(&series.filters);
        let on_visits = visit_count(series).is_some()
            && !series.math.on_property()
            && frame.by.iter().all(|one| alone(one.on))
            && conditions.clone().all(|one| alone(one.on));
        let filter = session_where(&mut scan.sql, scope, range, frame.filters);
        scan.visits.push(filter);
        if on_visits {
            if visit_count(series) == Some("s.pageviews") {
                scan.visits.push("s.pageviews > 0".into());
            }
        } else {
            let target = scan.target(series, goal)?;
            let bounds = format!(
                "e.project_id = {} AND e.ts >= {} AND e.ts < {} AND {target}",
                scan.sql.bind(scope.id),
                scan.sql.bind(range.start),
                scan.sql.bind(range.events_end()),
            );
            scan.events = Some(vec![bounds]);
        }
        // Des conditions toutes à remplir se vérifient une par une, chacune au plus tôt.
        for one in &series.filters {
            scan.require(&[(std::slice::from_ref(one), Matching::All)], Matching::All)?;
        }
        let groups: Vec<(&[Condition], Matching)> =
            frame.conditions.groups.iter().map(|group| (&group.filters[..], group.matching)).collect();
        if frame.conditions.matching == Matching::Any && !groups.is_empty() {
            scan.require(&groups, Matching::Any)?;
            return Ok(scan);
        }
        for (filters, matching) in groups {
            if matching == Matching::Any {
                scan.require(&[(filters, matching)], Matching::All)?;
                continue;
            }
            for one in filters {
                scan.require(&[(std::slice::from_ref(one), Matching::All)], Matching::All)?;
            }
        }
        Ok(scan)
    }

    /// Ce que vise la série, sur l'événement `e`.
    fn target(&mut self, series: &Series, goal: Option<&Goal>) -> Result<String, AppError> {
        Ok(match series.what() {
            What::Everything => "true".into(),
            What::Events(names) => format!("e.name = ANY({}::text[])", self.sql.bind(names.to_vec())),
            What::Page(path) => format!("e.name = '{PAGEVIEW}' AND e.path = {}::text", self.sql.bind(path.to_string())),
            What::Goal(id) => {
                let goal = goal.ok_or_else(|| AppError::Internal(format!("objectif {id} non lu")))?;
                let kind = format!("{}::text", self.sql.bind(goal.kind.clone()));
                let value = format!("{}::text", self.sql.bind(goal.value.clone()));
                let legacy = self.sql.bind(goals::legacy_names());
                goals::matches_sql(self.scope, &kind, &value, &format!("{legacy}::text[]"))
            }
        })
    }

    /// Texte d'une propriété, vide quand elle manque.
    fn text(&mut self, on: On, key: &str, at: At) -> Result<String, AppError> {
        let kept = |list: &mut Vec<String>, alias: &str, text: String| {
            let rank = list.iter().position(|known| *known == text).unwrap_or_else(|| {
                list.push(text);
                list.len() - 1
            });
            format!("{alias}.x{rank}")
        };
        Ok(match on {
            On::Event | On::Page => {
                let text = match (on, key) {
                    (On::Page, "path") => "e.path".into(),
                    (On::Page, "host") => "e.host".into(),
                    (On::Page, _) => format!("COALESCE(e.props->>'{PAGE_TITLE}', '')"),
                    _ => format!("COALESCE(e.props->>{}::text, '')", self.sql.bind(key.to_string())),
                };
                if at == At::Event { text } else { kept(&mut self.read, "e", text) }
            }
            On::Session => match Dimension::parse(key) {
                Some(Dimension::Session(_, expression)) => expression.into(),
                _ => return Err(AppError::bad(format!("Trait de visite « {key} » inconnu."))),
            },
            On::Person => {
                let text = format!("q.properties->>{}::text", self.sql.bind(key.to_string()));
                format!("COALESCE({}, '')", kept(&mut self.person, "p", text))
            }
        })
    }

    fn condition(&mut self, condition: &Condition, at: At) -> Result<String, AppError> {
        let text = self.text(condition.on, &condition.key, at)?;
        let values = &condition.values;
        let value = |rank: usize| values.get(rank).cloned().unwrap_or_default();
        let number = |scan: &mut Self, rank: usize| {
            scan.sql.bind(insight::number(&value(rank)).unwrap_or(f64::NAN)) + "::float8"
        };
        let dated = |scan: &mut Self, sign: &str| {
            let day = scan.sql.bind(value(0));
            format!(
                "({text} ~ '^[0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}}' AND left({text}, 10) COLLATE \"C\" {sign} {day}::text)"
            )
        };
        let pattern = |scan: &mut Self| scan.sql.bind(insight::pattern(&value(0)).unwrap_or_default());
        Ok(match condition.op {
            Op::Is => format!("{text} = ANY({}::text[])", self.sql.bind(values.clone())),
            Op::IsNot => format!("{text} <> ALL({}::text[])", self.sql.bind(values.clone())),
            Op::Contains => format!("strpos(lower({text}), lower({}::text)) > 0", self.sql.bind(value(0))),
            Op::NotContains => format!("strpos(lower({text}), lower({}::text)) = 0", self.sql.bind(value(0))),
            Op::StartsWith => format!("starts_with(lower({text}), lower({}::text))", self.sql.bind(value(0))),
            Op::EndsWith => {
                let end = format!("lower({}::text)", self.sql.bind(value(0)));
                format!("right(lower({text}), length({end})) = {end}")
            }
            Op::Matches => format!("{text} ~* {}::text", pattern(self)),
            Op::NotMatches => format!("{text} !~* {}::text", pattern(self)),
            Op::Gt | Op::Gte | Op::Lt | Op::Lte => {
                let sign = match condition.op {
                    Op::Gt => ">",
                    Op::Gte => ">=",
                    Op::Lt => "<",
                    _ => "<=",
                };
                format!("COALESCE({} {sign} {}, false)", number_sql(&text), number(self, 0))
            }
            Op::Between => {
                let (low, high) = (number(self, 0), number(self, 1));
                format!("COALESCE({} BETWEEN {low} AND {high}, false)", number_sql(&text))
            }
            Op::Before => dated(self, "<"),
            Op::After => dated(self, ">"),
            Op::Set => format!("{text} <> ''"),
            Op::NotSet => format!("{text} = ''"),
        })
    }

    /// Ajoute une exigence, là où tout ce qu'elle lit est déjà connu : des groupes de conditions, réunis par
    /// `outer`.
    fn require(&mut self, groups: &[(&[Condition], Matching)], outer: Matching) -> Result<(), AppError> {
        let early = groups.iter().flat_map(|(filters, _)| *filters).all(|one| matches!(one.on, On::Event | On::Page));
        let at = if early { At::Event } else { At::Visit };
        let word = |matching: Matching| if matching == Matching::Any { " OR " } else { " AND " };
        let mut parts = Vec::with_capacity(groups.len());
        for (filters, matching) in groups {
            let inner: Vec<String> = filters.iter().map(|one| self.condition(one, at)).collect::<Result<_, _>>()?;
            parts.push(format!("({})", inner.join(word(*matching))));
        }
        let clause = format!("({})", parts.join(word(outer)));
        match &mut self.events {
            Some(events) if early => events.push(clause),
            _ => self.visits.push(clause),
        }
        Ok(())
    }

    /// Début du pas d'une visite, à l'heure du site.
    fn step(&mut self) -> String {
        let tz = self.sql.bind(self.scope.tz.name().to_string());
        format!("date_trunc('{}', s.anchor_at AT TIME ZONE {tz}::text)", self.frame.buckets.interval.name())
    }

    /// Valeurs de la répartition : `… AS l0, … AS l1, `.
    fn labels(&mut self) -> Result<String, AppError> {
        let mut out = String::new();
        for (rank, one) in self.frame.by.iter().enumerate() {
            let text = self.text(one.on, &one.key, At::Visit)?;
            out.push_str(&format!("{text} AS l{rank}, "));
        }
        Ok(out)
    }

    /// `FROM … WHERE …`, une fois toutes les expressions écrites.
    fn source(&mut self) -> String {
        let columns = |list: &[String]| {
            list.iter().enumerate().map(|(rank, text)| format!(", {text} AS x{rank}")).collect::<String>()
        };
        let mut out = match &self.events {
            Some(events) => format!(
                "(SELECT e.session_id{} FROM events e WHERE {} OFFSET 0) e JOIN sessions s ON s.id = e.session_id",
                columns(&self.read),
                events.join(" AND ")
            ),
            None => "sessions s".into(),
        };
        if !self.person.is_empty() {
            let project = self.sql.bind(self.scope.id);
            out.push_str(&format!(
                " LEFT JOIN (SELECT q.id{} FROM persons q WHERE q.project_id = {project} OFFSET 0) p ON p.id = s.actor_id",
                columns(&self.person)
            ));
        }
        format!("{out} WHERE {}", self.visits.join(" AND "))
    }
}

/// Colonne d'une visite qui compte déjà ce que vise la série : tous ses événements, ou ses pages vues.
fn visit_count(series: &Series) -> Option<&'static str> {
    match series.what() {
        What::Everything => Some("s.events"),
        What::Events([name]) if name == PAGEVIEW => Some("s.pageviews"),
        _ => None,
    }
}

/// Vrai si les journées archivées savent répondre à cette série : un total du site, sans rien qui le découpe.
fn from_archives(frame: &Frame<'_>, series: &Series) -> bool {
    let counted = match series.what() {
        What::Everything => matches!(series.math, Math::Total | Math::Visitors | Math::Sessions),
        _ => visit_count(series).is_some() && series.math == Math::Total,
    };
    counted
        && frame.by.is_empty()
        && frame.filters.is_empty()
        && frame.conditions.is_empty()
        && series.filters.is_empty()
}

/// Ce que le mode sans bandeau ferme, et qui n'a donc jamais à être calculé.
pub fn open(scope: &QueryContext, query: &insight::Query) -> Result<(), AppError> {
    if !scope.exempt {
        return Ok(());
    }
    let refused = |why: &str| Err(exempt::closed(why));
    if query.kind() != "trends" {
        return refused("l'assiduité et le cycle de vie suivent des personnes d'un jour à l'autre.");
    }
    if query.conditions().next().is_some() || !query.split().0.is_empty() {
        return refused("les conditions et les répartitions sont fermées, un croisement pourrait isoler un visiteur.");
    }
    if query.series().iter().any(|one| !matches!(one.math, Math::Total | Math::Visitors | Math::Sessions)) {
        return refused("une série y compte un nombre de fois, des visiteurs ou des visites.");
    }
    Ok(())
}

/// Un nombre tel qu'il se montre. En mode sans bandeau, seuls restent exacts les totaux du site que l'audience
/// montre aussi (visites, visiteurs, pages vues) ; tout autre est à la dizaine, et nul sous cinq visiteurs.
fn shown(scope: &QueryContext, series: &Series, value: f64, crowd: i64) -> f64 {
    let exact = match series.what() {
        What::Everything => series.math != Math::Total,
        _ => visit_count(series).is_some() && series.math == Math::Total,
    };
    match (scope.exempt, exact) {
        (false, _) | (true, true) => value,
        _ if scope.hides(crowd) => 0.0,
        _ => scope.rounded(value.round() as i64) as f64,
    }
}

/// Expressions d'un calcul : ce que garde chaque groupe de lignes, sa valeur, et ce qui classe les valeurs
/// d'une répartition.
struct Shape {
    /// Colonnes qui distinguent les lignes gardées, en plus de la valeur ventilée et du pas.
    apart: Vec<&'static str>,
    /// Colonnes calculées par groupe de lignes, ou une ligne par événement si `grouped` est faux.
    kept: String,
    grouped: bool,
    value: String,
    /// Un compte se classe par sa valeur ; une moyenne ou un extrême, par le nombre d'événements : une valeur
    /// vue une seule fois ne passe pas devant toutes les autres.
    score: String,
}

fn shape(scan: &mut Scan<'_>, series: &Series) -> Result<Shape, AppError> {
    let counted = visit_count(series).filter(|_| scan.events.is_none());
    if series.math.on_property() {
        let property = series.property.as_ref().ok_or_else(|| AppError::bad("Choisissez la propriété à calculer."))?;
        let text = scan.text(property.on, &property.key, At::Visit)?;
        let centile = |n: &str| format!("percentile_cont({n}) WITHIN GROUP (ORDER BY h.v)");
        let value = match series.math {
            Math::Sum => "SUM(h.v)".into(),
            Math::Avg => "AVG(h.v)".into(),
            Math::Min => "MIN(h.v)".into(),
            Math::Max => "MAX(h.v)".into(),
            Math::Median => centile("0.5"),
            Math::P75 => centile("0.75"),
            Math::P90 => centile("0.9"),
            Math::P95 => centile("0.95"),
            _ => centile("0.99"),
        };
        return Ok(Shape {
            apart: Vec::new(),
            kept: format!("{} AS v, {text} <> '' AS given", number_sql(&text)),
            grouped: false,
            score: if series.math == Math::Sum { value.clone() } else { "COUNT(h.v)".into() },
            value,
        });
    }
    // Une visite n'est qu'une ligne de `sessions`, mais plusieurs événements.
    let by_visit = series.math == Math::Sessions && counted.is_none();
    let by_person = matches!(series.math, Math::Visitors | Math::PerVisitor) || scan.scope.exempt;
    let apart = [by_person.then_some("s.actor_id AS who"), by_visit.then_some("s.id AS visit")];
    let kept = match counted {
        Some(column) if series.math != Math::Sessions => format!("SUM({column}) AS n"),
        _ => "COUNT(*) AS n".into(),
    };
    let (value, score) = match series.math {
        Math::Visitors => ("COUNT(DISTINCT h.who)", "COUNT(DISTINCT h.who)"),
        Math::Sessions if by_visit => ("COUNT(DISTINCT h.visit)", "COUNT(DISTINCT h.visit)"),
        Math::PerVisitor => ("SUM(h.n)::float8 / NULLIF(COUNT(DISTINCT h.who), 0)", "SUM(h.n)"),
        _ => ("SUM(h.n)", "SUM(h.n)"),
    };
    Ok(Shape {
        apart: apart.into_iter().flatten().collect(),
        kept,
        grouped: true,
        value: value.into(),
        score: score.into(),
    })
}

/// Les valeurs montrées d'une répartition, en SQL : celles qu'on donne, ou les premières de `hits` d'après
/// `score`. Rend aussi la jointure qui range une ligne `h` sous l'une d'elles.
fn ranked(scan: &mut Scan<'_>, labels: Option<&[Vec<String>]>, score: &str) -> (String, String) {
    let count = scan.frame.by.len();
    let names = (0..count).map(|rank| format!("l{rank}")).collect::<Vec<_>>().join(", ");
    let top = match labels {
        Some(labels) => {
            let columns: Vec<String> = (0..count)
                .map(|rank| {
                    let column: Vec<String> =
                        labels.iter().map(|one| one.get(rank).cloned().unwrap_or_default()).collect();
                    format!("{}::text[]", scan.sql.bind(column))
                })
                .collect();
            format!(
                "SELECT {names}, rank::int4 AS rank FROM unnest({}) WITH ORDINALITY AS given({names}, rank)",
                columns.join(", ")
            )
        }
        None => {
            let order = (0..count).map(|rank| format!("l{rank} COLLATE \"C\"")).collect::<Vec<_>>().join(", ");
            let limit = scan.sql.bind(scan.frame.limit);
            format!(
                "SELECT {names}, (ROW_NUMBER() OVER (ORDER BY score DESC NULLS LAST, {order}))::int4 AS rank
                   FROM (SELECT {names}, {score} AS score FROM hits h GROUP BY {names}) scored
                  ORDER BY rank LIMIT {limit}"
            )
        }
    };
    let on = (0..count).map(|rank| format!("t.l{rank} = h.l{rank}")).collect::<Vec<_>>().join(" AND ");
    (top, on)
}

/// Une valeur lue, et le nombre de ses visiteurs en mode sans bandeau.
struct Cell {
    /// Rang de la valeur ventilée ; None : le reste.
    rank: Option<i32>,
    /// Début du pas ; None : la période entière.
    at: Option<NaiveDateTime>,
    value: Option<f64>,
    crowd: i64,
}

/// Lignes lues, avant d'être rangées.
#[derive(Default)]
struct Read {
    cells: Vec<Cell>,
    labels: Vec<Vec<String>>,
    unread: i64,
}

async fn read(client: &impl GenericClient, sql: &Sql) -> Result<Read, AppError> {
    let mut out = Read::default();
    for row in client.query(&sql.text, &sql.refs()).await? {
        if let Some(labels) = row.get::<_, Option<Vec<String>>>(5) {
            out.labels.push(labels);
            continue;
        }
        let at: Option<NaiveDateTime> = row.get(1);
        if at.is_none() {
            out.unread += row.get::<_, i64>(4);
        }
        out.cells.push(Cell { rank: row.get(0), at, value: row.get(2), crowd: row.get(3) });
    }
    Ok(out)
}

/// Une série de l'analyse sur les jours de `frame`. `labels` : les valeurs de la répartition déjà choisies par
/// une série d'avant, ou par la période que celle-ci compare ; sans elles, la série choisit les siennes.
pub async fn lines(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
    labels: Option<&[Vec<String>]>,
) -> Result<Drawn, AppError> {
    if let Some(days) = series.math.window() {
        return rolling(client, scope, frame, series, goal, labels, days).await;
    }
    let mut scan = Scan::new(scope, frame, &frame.range, series, goal)?;
    let archives = from_archives(frame, series);
    let shape = shape(&mut scan, series)?;
    let (split, step) = (scan.labels()?, scan.step());
    let apart = shape.apart.iter().map(|column| format!(", {column}")).collect::<String>();
    // Les lignes d'un même groupe se réunissent dès la lecture : il en reste une par personne ou par visite et
    // par pas, au lieu d'une par événement.
    let keys = (1..=frame.by.len() + 1 + shape.apart.len()).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
    let grouped = if shape.grouped { format!("GROUP BY {keys}") } else { String::new() };
    let source = scan.source();
    let hits = format!("SELECT {split}{step} AS at{apart}, {} FROM {source} {grouped}", shape.kept);
    let crowd = if scope.exempt { "COUNT(DISTINCT h.who)" } else { "0::int8" };
    let unread = if shape.grouped { "0::int8" } else { "COUNT(*) FILTER (WHERE h.given AND h.v IS NULL)" };
    let cells = format!("h.at, ({})::float8, {crowd}, {unread}, NULL::text[]", shape.value);
    scan.sql.text = if frame.by.is_empty() {
        format!("WITH hits AS ({hits}) SELECT 1::int4, {cells} FROM hits h GROUP BY GROUPING SETS ((h.at), ())")
    } else {
        let (top, on) = ranked(&mut scan, labels, &shape.score);
        let names = (0..frame.by.len()).map(|rank| format!("t.l{rank}")).collect::<Vec<_>>().join(", ");
        format!(
            "WITH hits AS ({hits}), top AS ({top})
             SELECT t.rank, {cells} FROM hits h LEFT JOIN top t ON {on} GROUP BY GROUPING SETS ((t.rank, h.at), (t.rank))
             UNION ALL
             (SELECT t.rank, NULL::timestamp, NULL::float8, 0::int8, 0::int8, ARRAY[{names}] FROM top t ORDER BY t.rank)"
        )
    };
    let read = read(client, &scan.sql).await?;
    let labels = if frame.by.is_empty() { vec![Vec::new()] } else { read.labels };
    let blank = frame.blank(series.math, archives);
    let mut lines = vec![blank.clone(); labels.len()];
    let mut rest = None;
    let mut crowds: BTreeMap<Option<usize>, i64> = BTreeMap::new();
    let unknown = frame.unknown(archives);
    for Cell { rank, at, value, crowd } in read.cells {
        let line = match rank {
            Some(rank) => lines.get_mut(rank as usize - 1),
            None => Some(rest.get_or_insert_with(|| blank.clone())),
        };
        let (Some(line), Some(value)) = (line, value) else { continue };
        let (step, cell) = match at {
            None => (None, &mut line.total),
            Some(at) => match frame.buckets.rank(at).filter(|step| !unknown[*step]) {
                Some(step) => (Some(step), &mut line.values[step]),
                None => continue,
            },
        };
        // Avec des journées archivées, l'arrondi attend leur ajout.
        *cell = Some(if archives { value } else { shown(scope, series, value, crowd) });
        crowds.insert(step, crowd);
    }
    if archives {
        add_archives(client, scope, frame, series, &mut lines[0], crowds).await?;
    }
    Ok(Drawn { labels, lines, rest, blank, unread: read.unread })
}

/// Ajoute les journées archivées à une série du site entier.
async fn add_archives(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    line: &mut Line,
    mut crowds: BTreeMap<Option<usize>, i64>,
) -> Result<(), AppError> {
    let column = match (series.math, visit_count(series)) {
        (Math::Visitors, _) => "visitors",
        (Math::Sessions, _) => "sessions",
        (_, Some("s.pageviews")) => "pageviews",
        _ => "events",
    };
    let days = client
        .query(
            &format!(
                "SELECT day, {column}, visitors FROM audience_archive_days
                  WHERE project_id = $1 AND day BETWEEN $2 AND $3"
            ),
            &[&scope.id, &frame.range.from, &frame.range.to],
        )
        .await?;
    // Une même personne peut compter dans deux journées archivées, ou dans une et dans le détail.
    line.estimated = series.math == Math::Visitors
        && (days.len() > 1 || (days.len() == 1 && line.total.is_some_and(|detailed| detailed > 0.0)));
    for day in &days {
        let (day, value, visitors): (NaiveDate, i64, i64) = (day.get(0), day.get(1), day.get(2));
        let start = frame.buckets.interval.start(day.and_time(NaiveTime::MIN));
        let step = frame.buckets.rank(start);
        for (at, cell) in [(None, Some(&mut line.total)), (step, step.map(|rank| &mut line.values[rank]))] {
            if let Some(cell) = cell {
                *cell = Some(cell.unwrap_or_default() + value as f64);
                *crowds.entry(at).or_default() += visitors;
            }
        }
    }
    let crowd = |at: Option<usize>| crowds.get(&at).copied().unwrap_or_default();
    line.total = line.total.map(|value| shown(scope, series, value, crowd(None)));
    for (rank, cell) in line.values.iter_mut().enumerate() {
        *cell = cell.map(|value| shown(scope, series, value, crowd(Some(rank))));
    }
    Ok(())
}

/// Personnes reconnues actives dans les `days` jours qui finissent chaque jour. Chaque venue ouvre un
/// intervalle, que la venue suivante ferme si elle arrive avant sa fin : la courbe est la somme des entrées et
/// des sorties, en une lecture, quelle que soit la largeur de la fenêtre. Une semaine ou un mois vaut son
/// dernier jour ; la période aussi.
async fn rolling(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
    labels: Option<&[Vec<String>]>,
    days: i64,
) -> Result<Drawn, AppError> {
    // Qui est venu juste avant la période y est encore actif.
    let early = frame.range.from - Duration::days(days - 1);
    let start = day_start(early, scope.tz).ok_or_else(|| AppError::bad("Date invalide."))?;
    let mut scan = Scan::new(scope, frame, &DayRange { from: early, start, ..frame.range }, series, goal)?;
    scan.visits.push("s.identified".into());
    let split = scan.labels()?;
    let tz = scan.sql.bind(scope.tz.name().to_string());
    let source = scan.source();
    let (from, to) = (scan.sql.bind(frame.range.from), scan.sql.bind(frame.range.to));
    let hits = format!(
        "SELECT DISTINCT {split}(s.anchor_at AT TIME ZONE {tz}::text)::date AS day, s.actor_id AS who FROM {source}"
    );
    let (top, join, names) = if frame.by.is_empty() {
        ("SELECT 1::int4 AS rank".to_string(), "true".to_string(), String::new())
    } else {
        let score = format!("COUNT(DISTINCT h.who) FILTER (WHERE h.day >= {from}::date)");
        let (top, on) = ranked(&mut scan, labels, &score);
        let names = (0..frame.by.len()).map(|rank| format!("t.l{rank}")).collect::<Vec<_>>().join(", ");
        (top, on, names)
    };
    let labelled = if names.is_empty() {
        String::new()
    } else {
        format!(
            " UNION ALL (SELECT t.rank, NULL::timestamp, NULL::float8, 0::int8, 0::int8, ARRAY[{names}]
                           FROM top t ORDER BY t.rank)"
        )
    };
    scan.sql.text = format!(
        "WITH hits AS ({hits}), top AS ({top}),
              seen AS (SELECT DISTINCT t.rank, h.who, h.day FROM hits h LEFT JOIN top t ON {join}),
              spans AS (SELECT rank, day, LEAST(day + {days}, LEAD(day) OVER (PARTITION BY rank, who ORDER BY day)) AS past
                          FROM seen),
              moves AS (SELECT rank, GREATEST(day, {from}::date) AS day, 1 AS d FROM spans WHERE past > {from}::date
                        UNION ALL
                        SELECT rank, past, -1 FROM spans WHERE past > {from}::date AND past <= {to}::date)
         SELECT rank, day::timestamp, (SUM(SUM(d)) OVER (PARTITION BY rank ORDER BY day))::float8, 0::int8, 0::int8,
                NULL::text[]
           FROM moves GROUP BY rank, day{labelled}"
    );
    let read = read(client, &scan.sql).await?;
    let labels = if frame.by.is_empty() { vec![Vec::new()] } else { read.labels };
    let mut moves: BTreeMap<Option<i32>, BTreeMap<NaiveDate, f64>> = BTreeMap::new();
    for Cell { rank, at, value, .. } in read.cells {
        if let (Some(at), Some(value)) = (at, value) {
            moves.entry(rank).or_default().insert(at.date(), value);
        }
    }
    let empty = BTreeMap::new();
    let line = |rank: Option<i32>| frame.actives(moves.get(&rank).unwrap_or(&empty), days);
    let lines = (1..=labels.len() as i32).map(|rank| line(Some(rank))).collect();
    let rest = line(None);
    let rest = rest.values.iter().any(|value| value.is_some_and(|n| n > 0.0)).then_some(rest);
    Ok(Drawn { labels, lines, rest, blank: frame.blank(series.math, false), unread: 0 })
}

impl Frame<'_> {
    /// Courbe des actifs, d'après leur nombre les jours où il change.
    fn actives(&self, changes: &BTreeMap<NaiveDate, f64>, days: i64) -> Line {
        let on = |day: NaiveDate| changes.range(..=day).next_back().map_or(0.0, |(_, count)| *count);
        let unknown = self.unknown(false);
        let values = self.buckets.starts.iter().zip(unknown).map(|(start, unknown)| {
            let last = (self.buckets.interval.next(*start).date() - Duration::days(1)).min(self.range.to);
            // Une fenêtre qui déborde sur des jours effacés compterait trop peu de monde.
            let whole = self.kept.detail_from.is_none_or(|first| last - Duration::days(days - 1) >= first);
            (!unknown && whole).then(|| on(last))
        });
        let values: Vec<Option<f64>> = values.collect();
        let whole = values.iter().all(Option::is_some);
        Line { total: values.last().copied().flatten(), values, estimated: false, whole }
    }
}

/// Assiduité : combien de personnes reconnues sont venues pendant 1, 2, 3… pas de la période. Le total est celui
/// des personnes.
pub async fn stickiness(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
) -> Result<Line, AppError> {
    let mut scan = Scan::new(scope, frame, &frame.range, series, goal)?;
    scan.visits.push("s.identified".into());
    let (step, source) = (scan.step(), scan.source());
    scan.sql.text = format!(
        "SELECT steps, COUNT(*) FROM (SELECT COUNT(DISTINCT {step}) AS steps FROM {source} GROUP BY s.actor_id) people
          GROUP BY steps"
    );
    let mut values = vec![0.0; frame.buckets.starts.len()];
    for row in client.query(&scan.sql.text, &scan.sql.refs()).await? {
        let (steps, people): (i64, i64) = (row.get(0), row.get(1));
        if let Some(value) = values.get_mut(steps as usize - 1) {
            *value = people as f64;
        }
    }
    let total = values.iter().sum();
    Ok(Line { values: values.into_iter().map(Some).collect(), total: Some(total), ..Line::default() })
}

/// Cycle de vie, pas par pas.
#[derive(Debug, Clone, PartialEq)]
pub struct Stages {
    /// Vues pour la première fois.
    pub new: Line,
    /// Déjà là au pas d'avant.
    pub returning: Line,
    /// Revenues après une absence.
    pub back: Line,
    /// Là au pas d'avant, plus à celui-ci. Sans valeur au pas en cours : elles peuvent encore revenir.
    pub gone: Line,
}

/// Cycle de vie des personnes reconnues. `frame` commence au début d'un pas ; la lecture remonte un pas plus tôt,
/// sans quoi personne ne serait fidèle au premier.
pub async fn lifecycle(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
) -> Result<Stages, AppError> {
    let interval = frame.buckets.interval;
    let first = interval.start_day(frame.range.from);
    let early = interval.start_day(first - Duration::days(1));
    let start = day_start(early, scope.tz).ok_or_else(|| AppError::bad("Date invalide."))?;
    let mut scan = Scan::new(scope, frame, &DayRange { from: early, start, ..frame.range }, series, goal)?;
    scan.visits.push("s.identified".into());
    let (step, source) = (scan.step(), scan.source());
    let (project, first, last) =
        (scan.sql.bind(scope.id), scan.sql.bind(first), scan.sql.bind(interval.start_day(frame.range.to)));
    let unit = interval.name();
    let next = format!("(at + interval '1 {unit}')::date");
    // `first_day` vient des seuls événements reconnus : une visite commencée anonyme à 23 h 50 et reconnue après
    // minuit est active la veille de ce jour. D'où `>=` : personne n'est actif avant son premier jour autrement.
    scan.sql.text = format!(
        "WITH active AS (SELECT DISTINCT s.actor_id AS who, ({step})::date AS at FROM {source}),
              seen AS (SELECT a.at, date_trunc('{unit}', b.first_day::timestamp)::date AS born,
                              LAG(a.at) OVER w AS earlier, LEAD(a.at) OVER w AS later
                         FROM active a LEFT JOIN persons b ON b.project_id = {project} AND b.id = a.who
                       WINDOW w AS (PARTITION BY a.who ORDER BY a.at))
         SELECT at::timestamp, stage, COUNT(*) FROM (
             SELECT at, CASE WHEN earlier = (at - interval '1 {unit}')::date THEN 'returning'
                             WHEN earlier IS NULL AND born >= at THEN 'new' ELSE 'back' END AS stage
               FROM seen WHERE at >= {first}::date
             UNION ALL
             SELECT {next}, 'gone' FROM seen
              WHERE later IS DISTINCT FROM {next} AND {next} BETWEEN {first}::date AND {last}::date
         ) stages GROUP BY 1, 2"
    );
    // Le premier pas a besoin du précédent, qui doit être entier.
    let unknown: Vec<bool> = frame
        .buckets
        .starts
        .iter()
        .zip(frame.unknown(false))
        .map(|(start, unknown)| {
            let before = interval.start_day(start.date() - Duration::days(1));
            unknown || frame.kept.detail_from.is_some_and(|first| before < first)
        })
        .collect();
    let blank: Vec<Option<f64>> = unknown.iter().map(|unknown| (!unknown).then_some(0.0)).collect();
    let mut lines: BTreeMap<&str, Vec<Option<f64>>> =
        ["new", "returning", "back", "gone"].into_iter().map(|stage| (stage, blank.clone())).collect();
    for row in client.query(&scan.sql.text, &scan.sql.refs()).await? {
        let (at, stage, people): (NaiveDateTime, String, i64) = (row.get(0), row.get(1), row.get(2));
        if let (Some(values), Some(rank)) = (lines.get_mut(stage.as_str()), frame.buckets.rank(at))
            && !unknown[rank]
        {
            values[rank] = Some(people as f64);
        }
    }
    if let Some(values) = lines.get_mut("gone")
        && let Some(last) = values.last_mut()
        && frame.buckets.running
    {
        *last = None;
    }
    let mut line = |stage: &str| {
        let values = lines.remove(stage).unwrap_or_default();
        Line { total: Some(values.iter().flatten().sum()), values, ..Line::default() }
    };
    Ok(Stages { new: line("new"), returning: line("returning"), back: line("back"), gone: line("gone") })
}

#[cfg(test)]
mod tests {
    use chrono_tz::Europe::Paris;
    use serde_json::json;

    use super::*;
    use crate::analysis::interval::Interval;
    use crate::store::ProjectScope;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn frame<'a>(from: &str, to: &str, interval: Interval, filters: &'a Filters, conditions: &'a Where) -> Frame<'a> {
        let (from, to) = (day(from), day(to));
        Frame {
            range: DayRange::new(from, to, Paris).unwrap(),
            buckets: Buckets::new(interval, from, to, Paris, "2027-06-01T10:00:00Z".parse().unwrap()),
            filters,
            conditions,
            by: &[],
            limit: 10,
            kept: Kept { measured_from: Some(day("2020-01-01")), detail_from: None },
        }
    }

    fn series(value: serde_json::Value) -> Series {
        serde_json::from_value(value).unwrap()
    }

    fn context(exempt: bool) -> QueryContext {
        QueryContext::new(ProjectScope { id: 1, tz: Paris }, exempt)
    }

    /// Texte de la lecture d'une série, avec ces conditions communes.
    fn source(series_value: serde_json::Value, conditions: serde_json::Value) -> String {
        let (filters, conditions) = (Filters::default(), serde_json::from_value::<Where>(conditions).unwrap());
        let frame = frame("2026-12-01", "2026-12-07", Interval::Day, &filters, &conditions);
        let scope = context(false);
        let mut scan = Scan::new(&scope, &frame, &frame.range, &series(series_value), None).unwrap();
        scan.source()
    }

    #[test]
    fn a_whole_site_series_reads_visits_only() {
        let none = json!({});
        assert!(source(json!({}), none.clone()).starts_with("sessions s WHERE"));
        assert!(source(json!({"events": ["$pageview"]}), none.clone()).contains("s.pageviews > 0"));
        let device = json!({"filters": [{"on": "session", "key": "device", "op": "is", "values": ["2"]}]});
        assert!(source(device, none.clone()).starts_with("sessions s WHERE"));
        for events in [
            json!({"events": ["Commande"]}),
            json!({"events": ["$pageview", "Commande"]}),
            json!({"page": "/a"}),
            json!({"filters": [{"on": "event", "key": "plan", "op": "set"}]}),
        ] {
            assert!(source(events.clone(), none.clone()).starts_with("(SELECT e.session_id"), "{events}");
        }
    }

    /// Une condition se vérifie au plus tôt ; celle qui réunit un événement et sa visite, après la jointure.
    #[test]
    fn conditions_run_as_early_as_they_can() {
        let event = json!({"on": "event", "key": "plan", "op": "is", "values": ["pro"]});
        let visit = json!({"on": "session", "key": "device", "op": "is", "values": ["2"]});
        let sale = json!({"events": ["Commande"]});
        let all = source(sale.clone(), json!({"groups": [{"filters": [event, visit]}]}));
        let (inner, outer) = all.split_once("OFFSET 0").unwrap();
        assert!(inner.contains("e.props->>") && !inner.contains("e.x0") && outer.contains("s.device"), "{all}");
        let any = source(sale, json!({"groups": [{"match": "any", "filters": [event, visit]}]}));
        let (inner, outer) = any.split_once("OFFSET 0").unwrap();
        assert!(inner.contains("AS x0") && outer.contains("e.x0 = ANY") && outer.contains(" OR "), "{any}");
        assert!(!outer.contains("e.props"), "les propriétés ne passent pas la jointure : {any}");
    }

    #[test]
    fn nothing_from_a_definition_is_written_in_the_text() {
        let hostile = "x'); DROP TABLE events; --";
        let text = source(
            json!({"events": [hostile], "filters": [{"on": "event", "key": hostile, "op": "contains", "values": [hostile]},
                                                    {"on": "person", "key": hostile, "op": "matches", "values": ["a.b"]}]}),
            json!({"groups": [{"filters": [{"on": "page", "key": "title", "op": "ends_with", "values": [hostile]}]}]}),
        );
        assert!(!text.contains("DROP"), "{text}");
    }

    #[test]
    fn unknown_steps_have_no_value() {
        let (filters, conditions) = (Filters::default(), Where::default());
        let mut frame = frame("2026-11-29", "2026-12-04", Interval::Day, &filters, &conditions);
        frame.kept = Kept { measured_from: Some(day("2026-12-01")), detail_from: Some(day("2026-12-03")) };
        let zero = Some(0.0);
        assert_eq!(frame.blank(Math::Total, true).values, [None, None, zero, zero, zero, zero], "avant la mesure");
        assert_eq!(frame.blank(Math::Total, false).values, [None, None, None, None, zero, zero], "détail effacé");
        assert_eq!(frame.blank(Math::Avg, false).values, [None; 6], "une moyenne n'existe pas sans événement");
        frame.kept = Kept::default();
        assert_eq!(frame.blank(Math::Total, true).values, [None; 6], "site qui n'a encore rien reçu");
    }

    /// Un jour sans mouvement garde le nombre de la veille ; une semaine vaut son dernier jour.
    #[test]
    fn actives_are_carried_forward() {
        let (filters, conditions) = (Filters::default(), Where::default());
        let changes: BTreeMap<NaiveDate, f64> =
            [("2026-12-10", 2.0), ("2026-12-11", 2.0), ("2026-12-16", 3.0)].map(|(at, n)| (day(at), n)).into();
        let mut days = frame("2026-12-10", "2026-12-16", Interval::Day, &filters, &conditions);
        let line = days.actives(&changes, 7);
        assert_eq!(line.values, [2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 3.0].map(Some));
        assert_eq!(line.total, Some(3.0));
        let weeks = frame("2026-12-10", "2026-12-16", Interval::Week, &filters, &conditions);
        assert_eq!(weeks.actives(&changes, 7).values, [2.0, 3.0].map(Some), "dimanche 13, puis mercredi 16");
        days.kept.detail_from = Some(day("2026-12-05"));
        assert_eq!(days.actives(&changes, 7).values[0], None, "la fenêtre commence le 4, effacé");
        assert_eq!(days.actives(&changes, 7).values[1], Some(2.0));
    }

    #[test]
    fn only_site_totals_stay_exact_without_a_banner() {
        let scope = context(true);
        let show = |value: serde_json::Value, count: f64, crowd| shown(&scope, &series(value), count, crowd);
        assert_eq!(show(json!({"math": "sessions"}), 3.0, 3), 3.0);
        assert_eq!(show(json!({"math": "visitors"}), 3.0, 3), 3.0);
        assert_eq!(show(json!({"events": ["$pageview"]}), 7.0, 3), 7.0);
        // Tous les événements moins les pages vues diraient le seul événement du jour.
        assert_eq!(show(json!({}), 7.0, 3), 0.0);
        assert_eq!(show(json!({"events": ["$pageview"], "math": "sessions"}), 7.0, 6), 10.0);
        for one in [json!({"events": ["Envoi"]}), json!({"page": "/contact"}), json!({"goal": 1})] {
            assert_eq!((show(one.clone(), 14.0, 5), show(one, 14.0, 4)), (10.0, 0.0));
        }
        assert_eq!(shown(&context(false), &series(json!({"page": "/a"})), 3.0, 0), 3.0);
    }

    #[test]
    fn what_a_site_without_a_banner_answers() {
        let check = |value: serde_json::Value, exempt| {
            let query: insight::Query = serde_json::from_value(value).unwrap();
            open(&context(exempt), &query.checked().unwrap()).is_ok()
        };
        let with = |extra: serde_json::Value| {
            let mut query = json!({"kind": "trends", "series": [{"page": "/a"}, {"math": "sessions"}]});
            query.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            query
        };
        assert!(check(with(json!({"formulas": [{"expr": "A/B*100"}], "compare": "previous"})), true));
        for closed in [
            with(json!({"breakdown": {"by": [{"on": "session", "key": "device"}]}})),
            with(json!({"where": {"groups": [{"filters": [{"on": "page", "key": "path", "op": "set"}]}]}})),
            with(json!({"series": [{"math": "per_visitor"}]})),
            with(json!({"series": [{"math": "active_7d"}]})),
            json!({"kind": "stickiness", "series": [{}]}),
            json!({"kind": "lifecycle", "series": {}}),
        ] {
            assert!(!check(closed.clone(), true) && check(closed.clone(), false), "{closed}");
        }
    }
}
