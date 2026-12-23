//! Mesure d'audience : totaux, séries, ventilations et temps réel, lus sur les visites
//! détaillées et, sans filtre, complétés par les journées archivées.

use std::collections::BTreeMap;

use chrono::{DateTime, DurationRound, NaiveDate, Utc};
use tokio_postgres::GenericClient;

use super::{Sql, session_day, session_where};
use crate::analysis::interval::Interval;
use crate::error::AppError;
use crate::exempt::{self, MIN_COUNT};
use crate::store::{DayRange, Filters, PAGEVIEW, QueryContext, custom_sql};

/// Mêmes définitions pour les visites détaillées et les journées archivées.
pub(crate) const METRICS: &str = "COUNT(*) AS sessions, COUNT(DISTINCT s.actor_id) AS visitors,
    COALESCE(SUM(s.pageviews), 0) AS pageviews, COALESCE(SUM(s.events), 0) AS events,
    COUNT(*) FILTER (WHERE s.pageviews <= 1) AS bounces,
    COALESCE(SUM(EXTRACT(EPOCH FROM (s.last_at - s.started_at))), 0)::float8 AS seconds,
    COALESCE(SUM(s.actions), 0) AS actions";

/// Totaux d'un ensemble de visites (ou d'une journée archivée).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Totals {
    pub sessions: i64,
    pub visitors: i64,
    pub pageviews: i64,
    /// Tous les événements, pages vues comprises.
    pub events: i64,
    /// Actions au sens de `store::is_action` ; pour une journée archivée avant 0009, les événements.
    pub actions: i64,
    pub bounces: i64,
    pub seconds: f64,
}

impl Totals {
    fn from_row(row: &tokio_postgres::Row, first: usize) -> Self {
        Self {
            sessions: row.get(first),
            visitors: row.get(first + 1),
            pageviews: row.get(first + 2),
            events: row.get(first + 3),
            bounces: row.get(first + 4),
            seconds: row.get(first + 5),
            actions: row.get(first + 6),
        }
    }

    /// Ajoute une journée. Les visiteurs s'additionnent : un majorant sur plusieurs journées.
    fn add(&mut self, day: &Totals) {
        self.sessions += day.sessions;
        self.visitors += day.visitors;
        self.pageviews += day.pageviews;
        self.events += day.events;
        self.actions += day.actions;
        self.bounces += day.bounces;
        self.seconds += day.seconds;
    }

    /// Les totaux tels qu'ils se montrent. Sans bandeau, visites, visiteurs et pages vues restent exacts ; les
    /// autres événements sont ceux que leur liste montre, `listed`. Un compte à part, même arrondi, dirait par
    /// différence ce que la liste tait. Les conversions d'un objectif Matomo n'y sont pas distinguées des actions.
    fn shown(mut self, scope: &QueryContext, listed: i64) -> Self {
        if scope.exempt {
            self.events = self.pageviews + listed;
            self.actions = self.events;
        }
        self
    }
}

/// Les événements autres que les pages vues, tels que leur liste (`Dimension::Event`) les montre à un site mesuré
/// sans bandeau : chaque nom à la dizaine, aucun de moins de cinq visiteurs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listed {
    /// Dans la liste de la période entière.
    pub whole: i64,
    /// Dans celle de chaque pas, par son premier jour.
    pub steps: BTreeMap<NaiveDate, i64>,
}

/// Lit [`Listed`], détail et archives réunis comme le fait [`breakdown`].
pub async fn listed(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    interval: Interval,
) -> Result<Listed, AppError> {
    let mut sql = Sql::new();
    let filter = session_where(&mut sql, scope, range, &Filters::default());
    let day = session_day(&sql.bind(scope.tz.name().to_string()));
    let (label, predicate) = Dimension::Event.event_sql().expect("dimension d'événement");
    let (lower, upper) = (sql.bind(range.start), sql.bind(range.events_end()));
    let (project, from, to) = (sql.bind(scope.id), sql.bind(range.from), sql.bind(range.to));
    let step = |day: &str| format!("date_trunc('{}', {day}::timestamp)::date", interval.name());
    sql.text = format!(
        "WITH hits AS (
            SELECT {} AS step, {label} AS label, s.actor_id AS who, COUNT(*) AS hits
              FROM events e JOIN sessions s ON s.project_id = e.project_id AND s.id = e.session_id
             WHERE {filter} AND s.events > s.pageviews AND e.ts >= {lower} AND e.ts < {upper} AND ({predicate})
             GROUP BY 1, 2, 3
         ), parts AS (
            SELECT step, label, COUNT(DISTINCT who) AS visitors, SUM(hits) AS hits FROM hits
             GROUP BY GROUPING SETS ((step, label), (label))
            UNION ALL
            SELECT step, label, SUM(visitors), SUM(hits)
              FROM (SELECT {} AS step, a.label, a.visitors, a.hits FROM audience_archive_breakdowns a
                     WHERE a.project_id = {project} AND a.day BETWEEN {from} AND {to} AND a.dimension = 'event') a
             GROUP BY GROUPING SETS ((step, label), (label))
         )
         SELECT step, SUM(hits)::bigint
           FROM (SELECT step, ((SUM(hits)::bigint + {MIN_COUNT}) / 10) * 10 AS hits FROM parts
                  GROUP BY step, label HAVING SUM(visitors) >= {MIN_COUNT}) shown
          GROUP BY step",
        step(&day),
        step("a.day")
    );
    let mut listed = Listed::default();
    for row in client.query(&sql.text, &sql.refs()).await? {
        match row.get(0) {
            Some(step) => _ = listed.steps.insert(step, row.get(1)),
            None => listed.whole = row.get(1),
        }
    }
    Ok(listed)
}

/// Totaux des visites détaillées de la période, filtres compris. Un site sans bandeau n'a pas de filtre : il lit
/// [`whole`].
pub async fn totals(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    filters: &Filters,
) -> Result<Totals, AppError> {
    Ok(counted(client, scope, range, filters).await?.shown(scope, 0))
}

/// Les mêmes, avant tout arrondi.
async fn counted(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    filters: &Filters,
) -> Result<Totals, AppError> {
    let mut sql = Sql::new();
    let filter = session_where(&mut sql, scope, range, filters);
    sql.text = format!("SELECT {METRICS} FROM sessions s WHERE {filter}");
    Ok(Totals::from_row(&client.query_one(&sql.text, &sql.refs()).await?, 0))
}

/// Série par jour local des visites détaillées.
pub async fn daily(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    filters: &Filters,
) -> Result<Vec<(NaiveDate, Totals)>, AppError> {
    let mut sql = Sql::new();
    let filter = session_where(&mut sql, scope, range, filters);
    let day = session_day(&sql.bind(scope.tz.name().to_string()));
    sql.text =
        format!("SELECT {day} AS bucket, {METRICS} FROM sessions s WHERE {filter} GROUP BY bucket ORDER BY bucket");
    let rows = client.query(&sql.text, &sql.refs()).await?;
    Ok(rows.iter().map(|r| (r.get(0), Totals::from_row(r, 1).shown(scope, 0))).collect())
}

/// Série par heure locale (0 à 23) d'une journée.
pub async fn hourly(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    filters: &Filters,
) -> Result<Vec<(i32, Totals)>, AppError> {
    let mut sql = Sql::new();
    let filter = session_where(&mut sql, scope, range, filters);
    let tz = sql.bind(scope.tz.name().to_string());
    sql.text = format!(
        "SELECT EXTRACT(HOUR FROM s.anchor_at AT TIME ZONE {tz})::int AS bucket, {METRICS}
           FROM sessions s WHERE {filter} GROUP BY bucket ORDER BY bucket"
    );
    let rows = client.query(&sql.text, &sql.refs()).await?;
    Ok(rows.iter().map(|r| (r.get(0), Totals::from_row(r, 1).shown(scope, 0))).collect())
}

/// Journée lue soit sur les visites détaillées, soit sur les agrégats archivés.
#[derive(Debug, Clone, Copy)]
pub struct AudienceDay {
    pub day: NaiveDate,
    pub totals: Totals,
    pub archived: bool,
}

/// Chaque journée de la période, sans filtre : détail et archives réunis.
pub async fn audience_days(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
) -> Result<Vec<AudienceDay>, AppError> {
    let mut days = counted_days(client, scope, range).await?;
    show(client, scope, range, &mut days).await?;
    Ok(days)
}

/// Arrondit chaque journée, et rend les autres événements que montre la liste de la période entière.
async fn show(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    days: &mut [AudienceDay],
) -> Result<i64, AppError> {
    let acted = scope.exempt && days.iter().any(|day| day.totals.events > day.totals.pageviews);
    let listed = if acted { listed(client, scope, range, Interval::Day).await? } else { Listed::default() };
    for day in days {
        day.totals = day.totals.shown(scope, listed.steps.get(&day.day).copied().unwrap_or_default());
    }
    Ok(listed.whole)
}

/// Les mêmes, avant tout arrondi.
async fn counted_days(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
) -> Result<Vec<AudienceDay>, AppError> {
    let mut sql = Sql::new();
    let filter = session_where(&mut sql, scope, range, &Filters::default());
    let day = session_day(&sql.bind(scope.tz.name().to_string()));
    let (project, from, to) = (sql.bind(scope.id), sql.bind(range.from), sql.bind(range.to));
    sql.text = format!(
        "SELECT day, sessions, visitors, pageviews, events, bounces, seconds, actions, archived FROM (
            SELECT {day} AS day, {METRICS}, false AS archived FROM sessions s WHERE {filter} GROUP BY 1
            UNION ALL
            SELECT a.day, a.sessions, a.visitors, a.pageviews, a.events, a.bounces, a.seconds,
                   COALESCE(a.actions, a.events), true
              FROM audience_archive_days a WHERE a.project_id = {project} AND a.day BETWEEN {from} AND {to}
         ) days ORDER BY day"
    );
    Ok(client
        .query(&sql.text, &sql.refs())
        .await?
        .iter()
        .map(|r| AudienceDay { day: r.get(0), totals: Totals::from_row(r, 1), archived: r.get(8) })
        .collect())
}

/// Audience d'une période entière, sans filtre.
#[derive(Debug, Clone)]
pub struct Audience {
    /// Visites détaillées et journées archivées réunies.
    pub totals: Totals,
    /// Journées comptées par leurs agrégats.
    pub archived_days: i64,
    /// Des visiteurs ont été additionnés d'une journée à l'autre : leur nombre est un majorant.
    pub estimated: bool,
    /// Journées de la période qui ont au moins une visite.
    pub days: Vec<AudienceDay>,
}

/// Lit l'audience d'une période entière. Le résumé d'un site et l'aperçu d'une organisation passent
/// par ici, donc rendent les mêmes chiffres.
pub async fn whole(client: &impl GenericClient, scope: &QueryContext, range: &DayRange) -> Result<Audience, AppError> {
    let mut sum = counted(client, scope, range, &Filters::default()).await?;
    let detailed = sum.sessions;
    let mut days = counted_days(client, scope, range).await?;
    let mut archived_days = 0;
    for day in days.iter().filter(|day| day.archived) {
        sum.add(&day.totals);
        archived_days += 1;
    }
    let listed = show(client, scope, range, &mut days).await?;
    let estimated = archived_days > 1 || (archived_days == 1 && detailed > 0);
    Ok(Audience { totals: sum.shown(scope, listed), archived_days, estimated, days })
}

/// Nombre de journées archivées dans la période.
pub async fn archived_days(client: &impl GenericClient, project: i64, range: &DayRange) -> Result<i64, AppError> {
    Ok(client
        .query_one(
            "SELECT COUNT(*) FROM audience_archive_days WHERE project_id = $1 AND day BETWEEN $2 AND $3",
            &[&project, &range.from, &range.to],
        )
        .await?
        .get(0))
}

/// Ventilation possible : une dimension de visite, ou une dimension d'événement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dimension {
    /// Dimension lue sur la visite : nom public, expression SQL.
    Session(&'static str, &'static str),
    /// Pages vues par chemin.
    Page,
    /// Tous les événements autres que les pages vues, par nom.
    Event,
    /// Événements personnalisés seulement (ni page vue, ni événement système).
    CustomEvent,
}

const SESSION_DIMS: &[(&str, &str)] = &[
    ("channel", "s.channel::text"),
    ("referrer", "COALESCE(s.referrer_host, '')"),
    ("utm_source", "COALESCE(s.utm_source, '')"),
    ("utm_medium", "COALESCE(s.utm_medium, '')"),
    ("utm_campaign", "COALESCE(s.utm_campaign, '')"),
    ("device", "s.device::text"),
    ("browser", "s.browser"),
    ("os", "s.os"),
    ("lang", "COALESCE(s.lang, '')"),
    ("country", "COALESCE(s.country, '')"),
    // Comme `store::REGION` et `store::CITY`.
    ("region", "COALESCE(s.region || ', ' || s.country, '')"),
    ("city", "COALESCE(s.city || ', ' || s.country, '')"),
    ("entry", "s.entry_path"),
    ("exit", "s.exit_path"),
];

impl Dimension {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "page" => Some(Self::Page),
            "event" => Some(Self::Event),
            "custom_event" => Some(Self::CustomEvent),
            _ => SESSION_DIMS.iter().find(|(n, _)| *n == name).map(|(n, e)| Self::Session(n, e)),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Session(name, _) => name,
            Self::Page => "page",
            Self::Event => "event",
            Self::CustomEvent => "custom_event",
        }
    }

    pub fn is_session(self) -> bool {
        matches!(self, Self::Session(..))
    }

    /// Ce que le mode sans bandeau ferme : canal et campagne, qui mesurent l'acquisition, et le lieu, qu'il ne garde
    /// pas. Le site de provenance n'en est pas : il reste, par son seul hôte.
    fn is_closed(self) -> bool {
        matches!(
            self,
            Self::Session("channel" | "utm_source" | "utm_medium" | "utm_campaign" | "country" | "region" | "city", _)
        )
    }

    /// Dimensions de visite d'un site, avec leur expression SQL (agrégats d'archivage) : celles que son
    /// mode montre.
    pub(crate) fn session_dims(exempt: bool) -> impl Iterator<Item = (&'static str, &'static str)> {
        SESSION_DIMS.iter().copied().filter(move |(name, expr)| !exempt || !Self::Session(name, expr).is_closed())
    }

    /// Libellé et prédicat d'une dimension d'événement, sur `e`.
    pub(crate) fn event_sql(self) -> Option<(&'static str, String)> {
        match self {
            Self::Page => Some(("e.path", format!("e.name = '{PAGEVIEW}'"))),
            Self::Event => Some(("e.name", format!("e.name <> '{PAGEVIEW}'"))),
            Self::CustomEvent => Some(("e.name", custom_sql("e.name"))),
            Self::Session(..) => None,
        }
    }
}

/// Ligne de ventilation. Pour une dimension de visite, `hits` vaut zéro ; pour une dimension
/// d'événement, `pageviews` et `bounces` valent zéro.
#[derive(Debug, Clone, PartialEq)]
pub struct BreakdownRow {
    pub label: String,
    pub visitors: i64,
    pub sessions: i64,
    pub pageviews: i64,
    pub bounces: i64,
    pub hits: i64,
}

impl BreakdownRow {
    /// Part des visites d'une seule page ; sur des nombres arrondis, elle ne dit rien de plus qu'eux.
    pub fn bounce_rate(&self) -> f64 {
        if self.sessions > 0 { self.bounces as f64 / self.sessions as f64 } else { 0.0 }
    }
}

/// Les lignes qu'une ventilation arrondie tait, celles de moins de cinq visiteurs. Les visiteurs n'y sont
/// pas : une personne compte dans plusieurs lignes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Others {
    pub labels: i64,
    pub sessions: i64,
    pub hits: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Breakdown {
    pub rows: Vec<BreakdownRow>,
    /// En mode sans bandeau seulement.
    pub others: Option<Others>,
}

/// Ordre des lignes : par visiteurs pour l'interface, par visites ou par déclenchements pour
/// les rapports compatibles Matomo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rank {
    Visitors,
    Volume,
}

/// Ventilation des visites ou des événements de la période. En mode sans bandeau, chaque nombre est
/// arrondi à la dizaine, les lignes de moins de cinq visiteurs sont réunies (`Others`), et les canaux, les
/// campagnes et les lieux sont refusés.
pub async fn breakdown(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    filters: &Filters,
    dim: Dimension,
    limit: i64,
    rank: Rank,
) -> Result<Breakdown, AppError> {
    if scope.exempt && dim.is_closed() {
        return Err(exempt::closed("les canaux, les campagnes et les lieux ne sont pas montrés."));
    }
    let mut sql = Sql::new();
    let filter = session_where(&mut sql, scope, range, filters);
    let raw = match dim {
        Dimension::Session(_, expr) => format!(
            "SELECT {expr} AS label, COUNT(DISTINCT s.actor_id) AS visitors, COUNT(*) AS sessions,
                    COALESCE(SUM(s.pageviews), 0) AS pageviews, COUNT(*) FILTER (WHERE s.pageviews <= 1) AS bounces,
                    0::bigint AS hits FROM sessions s WHERE {filter} GROUP BY label"
        ),
        _ => {
            let (label, predicate) = dim.event_sql().expect("dimension d'événement");
            let lower = sql.bind(range.start);
            let upper = sql.bind(range.events_end());
            // Le visiteur est celui de la visite : une visite rattachée à une personne en cours de route
            // compte pour une seule personne, comme ses événements.
            format!(
                "SELECT {label} AS label, COUNT(DISTINCT s.actor_id) AS visitors,
                        COUNT(DISTINCT e.session_id) AS sessions, 0::bigint AS pageviews, 0::bigint AS bounces,
                        COUNT(*) AS hits
                   FROM events e JOIN sessions s ON s.project_id = e.project_id AND s.id = e.session_id
                  WHERE {filter} AND e.ts >= {lower} AND e.ts < {upper} AND ({predicate}) GROUP BY label"
            )
        }
    };
    let sort = match (rank, dim.is_session()) {
        (Rank::Volume, true) => "sessions DESC, label",
        (Rank::Volume, false) => "hits DESC, label",
        (Rank::Visitors, true) => "visitors DESC, sessions DESC, label",
        (Rank::Visitors, false) => "visitors DESC, hits DESC, label",
    };
    let limit = sql.bind(limit);
    let grouped = if !filters.is_empty() {
        raw
    } else {
        let (project, from, to, name) =
            (sql.bind(scope.id), sql.bind(range.from), sql.bind(range.to), sql.bind(dim.name().to_string()));
        format!(
            "SELECT label, SUM(visitors)::bigint AS visitors, SUM(sessions)::bigint AS sessions,
                    SUM(pageviews)::bigint AS pageviews, SUM(bounces)::bigint AS bounces, SUM(hits)::bigint AS hits
               FROM ({raw} UNION ALL
                     SELECT label, visitors, sessions, pageviews, bounces, hits FROM audience_archive_breakdowns
                      WHERE project_id = {project} AND day BETWEEN {from} AND {to} AND dimension = {name}) parts
              GROUP BY label"
        )
    };
    let row = |r: &tokio_postgres::Row| BreakdownRow {
        label: r.get(0),
        visitors: r.get(1),
        sessions: r.get(2),
        pageviews: r.get(3),
        bounces: r.get(4),
        hits: r.get(5),
    };
    if !scope.exempt {
        sql.text = format!("{grouped} ORDER BY {sort} LIMIT {limit}");
        let rows = client.query(&sql.text, &sql.refs()).await?.iter().map(row).collect();
        return Ok(Breakdown { rows, others: None });
    }
    // Les lignes à taire passent en dernier, et chacune porte leur total. Les autres se suivent d'après les
    // nombres arrondis, avant la limite : l'ordre exact, ou celle que la limite garde, dirait laquelle de deux
    // lignes égales est la plus grande.
    let silent = format!("visitors < {MIN_COUNT}");
    let keys = match rank {
        Rank::Visitors => ["visitors", "sessions", "hits"],
        Rank::Volume => ["hits", "sessions", "visitors"],
    };
    let sort = keys.map(|key| format!("({key} + {MIN_COUNT}) / 10 DESC")).join(", ");
    sql.text = format!(
        "SELECT label, visitors, sessions, pageviews, bounces, hits,
                COUNT(*) FILTER (WHERE {silent}) OVER (),
                COALESCE(SUM(sessions) FILTER (WHERE {silent}) OVER (), 0)::bigint,
                COALESCE(SUM(hits) FILTER (WHERE {silent}) OVER (), 0)::bigint
           FROM ({grouped}) listed ORDER BY {silent}, {sort}, label COLLATE \"C\" LIMIT {limit}"
    );
    let read = client.query(&sql.text, &sql.refs()).await?;
    let others =
        read.first().map_or_else(Others::default, |r| Others { labels: r.get(6), sessions: r.get(7), hits: r.get(8) });
    Ok(coarse(read.iter().map(row).collect(), others))
}

/// Ventilation du mode sans bandeau, d'après ses lignes exactes et le total de celles à taire. Une ligne
/// que la limite coupe n'est pas dans ce total : d'une limite à la suivante, son arrondi basculerait et
/// trahirait les lignes tues.
fn coarse(exact: Vec<BreakdownRow>, others: Others) -> Breakdown {
    let rows = exact
        .into_iter()
        .filter(|row| row.visitors >= MIN_COUNT)
        .map(|row| BreakdownRow {
            visitors: exempt::rounded(row.visitors),
            sessions: exempt::rounded(row.sessions),
            pageviews: exempt::rounded(row.pageviews),
            bounces: exempt::rounded(row.bounces),
            hits: exempt::rounded(row.hits),
            label: row.label,
        })
        .collect();
    let others = Others {
        labels: exempt::rounded(others.labels),
        sessions: exempt::rounded(others.sessions),
        hits: exempt::rounded(others.hits),
    };
    Breakdown { rows, others: Some(others) }
}

/// Fin de la visite la plus récente gardée en détail : le dernier signe de vie du site. Une visite
/// dure au plus 24 h : la dernière à finir a commencé au plus un jour avant la dernière à commencer.
/// En mode sans bandeau, l'heure seule : elle suffit à voir qu'une mesure s'est tue.
pub async fn last_visit(client: &impl GenericClient, scope: &QueryContext) -> Result<Option<DateTime<Utc>>, AppError> {
    let last: Option<DateTime<Utc>> = client
        .query_one(
            "SELECT MAX(last_at) FROM sessions
              WHERE project_id = $1
                AND anchor_at >= (SELECT MAX(anchor_at) FROM sessions WHERE project_id = $1) - interval '25 hours'",
            &[&scope.id],
        )
        .await?
        .get(0);
    Ok(if scope.exempt { last.and_then(|at| at.duration_trunc(chrono::Duration::hours(1)).ok()) } else { last })
}

/// Visiteurs actifs sur les cinq et trente dernières minutes, à la dizaine en mode sans bandeau.
pub async fn realtime(client: &impl GenericClient, scope: &QueryContext) -> Result<(i64, i64), AppError> {
    let row = client
        .query_one(
            "SELECT COUNT(DISTINCT actor_id) FILTER (WHERE last_at >= now() - interval '5 minutes'),
                    COUNT(DISTINCT actor_id)
               FROM sessions
              WHERE project_id = $1 AND anchor_at >= now() - interval '25 hours'
                AND last_at >= now() - interval '30 minutes'",
            &[&scope.id],
        )
        .await?;
    Ok((scope.rounded(row.get(0)), scope.rounded(row.get(1))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(label: &str, visitors: i64, sessions: i64, hits: i64) -> BreakdownRow {
        BreakdownRow { label: label.into(), visitors, sessions, pageviews: 0, bounces: sessions / 4, hits }
    }

    #[test]
    fn only_acquisition_and_places_are_closed() {
        for (name, _) in SESSION_DIMS {
            let closed = name.starts_with("utm_") || ["channel", "country", "region", "city"].contains(name);
            assert_eq!(Dimension::parse(name).unwrap().is_closed(), closed, "{name}");
        }
        assert!(!Dimension::Page.is_closed() && !Dimension::Event.is_closed());
    }

    /// Une ligne de la répartition doit se retrouver par son filtre.
    #[test]
    fn a_filter_reads_what_a_breakdown_shows() {
        for (name, dim) in crate::store::TextDim::ALL {
            let shown = SESSION_DIMS.iter().find(|(known, _)| *known == name).map(|(_, read)| *read).unwrap();
            let read = dim.expression();
            let read = read.strip_prefix('(').and_then(|text| text.strip_suffix(')')).unwrap_or(read);
            assert!([read.to_string(), format!("COALESCE({read}, '')")].contains(&shown.to_string()), "{name}");
        }
    }

    /// Mode sans bandeau : le total ne compte que les événements que leur liste montre.
    #[test]
    fn a_rare_action_never_shows_in_the_totals() {
        let scope = |exempt| QueryContext::new(crate::store::ProjectScope { id: 1, tz: chrono_tz::UTC }, exempt);
        let day = Totals { visitors: 40, pageviews: 74, events: 119, actions: 120, ..Totals::default() };
        let shown = |listed| {
            let totals = day.shown(&scope(true), listed);
            (totals.visitors, totals.pageviews, totals.events, totals.actions)
        };
        assert_eq!([shown(0), shown(40)], [(40, 74, 74, 74), (40, 74, 114, 114)]);
        assert_eq!(day.shown(&scope(false), 0), day);
    }

    /// Mode sans bandeau : tout est à la dizaine, et les petites lignes sont réunies.
    #[test]
    fn coarse_lines_never_show_a_small_count() {
        let others = |labels, sessions, hits| Others { labels, sessions, hits };
        let exact = vec![row("/z", 41, 52, 90), row("/b", 14, 16, 33), row("/a", 12, 14, 31), row("/peu", 4, 9, 80)];
        let read = coarse(exact, others(4, 18, 96));
        let shown: Vec<_> = read.rows.iter().map(|r| (r.label.as_str(), r.visitors, r.sessions, r.hits)).collect();
        assert_eq!(shown, [("/z", 40, 50, 90), ("/b", 10, 20, 30), ("/a", 10, 10, 30)]);
        assert_eq!(read.rows.iter().map(BreakdownRow::bounce_rate).collect::<Vec<_>>(), [0.2, 0.0, 0.0], "10 sur 50");
        assert_eq!(read.others, Some(others(0, 20, 100)), "quatre libellés tus");
        assert_eq!(coarse(vec![row("/a", 12, 12, 0)], others(11, 13, 0)).others, Some(others(10, 10, 0)));
        assert_eq!(coarse(Vec::new(), others(0, 0, 0)).rows, []);
    }
}
