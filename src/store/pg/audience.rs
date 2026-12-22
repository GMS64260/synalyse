//! Mesure d'audience : totaux, séries, ventilations et temps réel, lus sur les visites
//! détaillées et, sans filtre, complétés par les journées archivées.

use chrono::{DateTime, DurationRound, NaiveDate, Utc};
use tokio_postgres::GenericClient;

use super::{Sql, session_day, session_where};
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
}

/// Totaux des visites détaillées de la période, filtres compris.
pub async fn totals(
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
    Ok(client.query(&sql.text, &sql.refs()).await?.iter().map(|r| (r.get(0), Totals::from_row(r, 1))).collect())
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
    Ok(client.query(&sql.text, &sql.refs()).await?.iter().map(|r| (r.get(0), Totals::from_row(r, 1))).collect())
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
    let mut sum = totals(client, scope, range, &Filters::default()).await?;
    let detailed = sum.sessions;
    let days = audience_days(client, scope, range).await?;
    let mut archived_days = 0;
    for day in days.iter().filter(|day| day.archived) {
        sum.add(&day.totals);
        archived_days += 1;
    }
    let estimated = archived_days > 1 || (archived_days == 1 && detailed > 0);
    Ok(Audience { totals: sum, archived_days, estimated, days })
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

    /// Canal ou campagne : la mesure de l'acquisition, que le mode sans bandeau ferme. Le site de
    /// provenance n'en est pas : il reste, par son seul hôte.
    fn is_acquisition(self) -> bool {
        matches!(self, Self::Session("channel" | "utm_source" | "utm_medium" | "utm_campaign", _))
    }

    /// Dimensions de visite d'un site, avec leur expression SQL (agrégats d'archivage) : celles que son
    /// mode montre.
    pub(crate) fn session_dims(exempt: bool) -> impl Iterator<Item = (&'static str, &'static str)> {
        SESSION_DIMS.iter().copied().filter(move |(name, expr)| !exempt || !Self::Session(name, expr).is_acquisition())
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

/// Ce qu'une ventilation arrondie ne détaille pas : les lignes de moins de cinq visiteurs et celles
/// qui dépassent la limite demandée. Les visiteurs n'y sont pas : une personne compte dans plusieurs
/// lignes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
/// arrondi à la dizaine, les lignes de moins de cinq visiteurs sont réunies (`Others`), et une
/// dimension d'acquisition est refusée.
pub async fn breakdown(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    filters: &Filters,
    dim: Dimension,
    limit: i64,
    rank: Rank,
) -> Result<Breakdown, AppError> {
    if scope.exempt && dim.is_acquisition() {
        return Err(exempt::closed("les canaux et les campagnes ne sont pas montrés."));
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
    // Les lignes à taire passent en dernier : la première rendue porte toujours les totaux. Les autres se
    // suivent d'après les nombres arrondis, avant la limite : l'ordre exact, ou celle que la limite garde,
    // dirait laquelle de deux lignes égales est la plus grande.
    let keys = match rank {
        Rank::Visitors => ["visitors", "sessions", "hits"],
        Rank::Volume => ["hits", "sessions", "visitors"],
    };
    let sort = keys.map(|key| format!("({key} + {MIN_COUNT}) / 10 DESC")).join(", ");
    sql.text = format!(
        "SELECT label, visitors, sessions, pageviews, bounces, hits, COUNT(*) OVER () AS labels,
                (SUM(sessions) OVER ())::bigint AS all_sessions, (SUM(hits) OVER ())::bigint AS all_hits
           FROM ({grouped}) listed ORDER BY visitors < {MIN_COUNT}, {sort}, label COLLATE \"C\" LIMIT {limit}"
    );
    let read = client.query(&sql.text, &sql.refs()).await?;
    let all = read.first().map_or((0, 0, 0), |r| (r.get(6), r.get(7), r.get(8)));
    Ok(coarse(read.iter().map(row).collect(), all))
}

/// Ventilation du mode sans bandeau, d'après ses lignes exactes et leurs totaux (libellés, visites,
/// déclenchements).
fn coarse(exact: Vec<BreakdownRow>, all: (i64, i64, i64)) -> Breakdown {
    let mut left = Others { labels: all.0, sessions: all.1, hits: all.2 };
    let mut rows = Vec::with_capacity(exact.len());
    for row in exact.into_iter().filter(|row| row.visitors >= MIN_COUNT) {
        left.labels -= 1;
        left.sessions -= row.sessions;
        left.hits -= row.hits;
        rows.push(BreakdownRow {
            visitors: exempt::rounded(row.visitors),
            sessions: exempt::rounded(row.sessions),
            pageviews: exempt::rounded(row.pageviews),
            bounces: exempt::rounded(row.bounces),
            hits: exempt::rounded(row.hits),
            label: row.label,
        });
    }
    // Le nombre de lignes tues aussi : exact, il dirait parfois combien de visites elles comptent.
    let others = Others {
        labels: exempt::rounded(left.labels),
        sessions: exempt::rounded(left.sessions),
        hits: exempt::rounded(left.hits),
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
    fn only_acquisition_dimensions_are_closed() {
        for (name, _) in SESSION_DIMS {
            let closed = name.starts_with("utm_") || *name == "channel";
            assert_eq!(Dimension::parse(name).unwrap().is_acquisition(), closed, "{name}");
        }
        assert!(!Dimension::Page.is_acquisition() && !Dimension::Event.is_acquisition());
    }

    /// Mode sans bandeau : tout est à la dizaine, et les petites lignes sont réunies avec ce qui dépasse
    /// la limite.
    #[test]
    fn coarse_lines_never_show_a_small_count() {
        // Sept libellés en tout : les cinq lignes lues, plus deux au-delà de la limite.
        let exact = vec![row("/z", 41, 52, 90), row("/b", 14, 16, 33), row("/a", 12, 14, 31), row("/peu", 4, 9, 80)];
        let read = coarse(exact, (7, 100, 250));
        let shown: Vec<_> = read.rows.iter().map(|r| (r.label.as_str(), r.visitors, r.sessions, r.hits)).collect();
        assert_eq!(shown, [("/z", 40, 50, 90), ("/b", 10, 20, 30), ("/a", 10, 10, 30)]);
        assert_eq!(read.rows.iter().map(BreakdownRow::bounce_rate).collect::<Vec<_>>(), [0.2, 0.0, 0.0], "10 sur 50");
        // 100 − 52 − 16 − 14 = 18 visites et 250 − 90 − 33 − 31 = 96 déclenchements.
        assert_eq!(read.others, Some(Others { labels: 0, sessions: 20, hits: 100 }), "quatre libellés réunis");
        let cut = coarse(vec![row("/a", 41, 52, 90)], (12, 100, 250));
        assert_eq!(cut.others.map(|others| others.labels), Some(10), "onze");
        let whole = coarse(vec![row("/a", 12, 12, 0), row("/b", 13, 13, 0)], (2, 25, 0));
        assert_eq!(whole.others, Some(Others { labels: 0, sessions: 0, hits: 0 }));
        assert_eq!(coarse(Vec::new(), (0, 0, 0)).rows, []);
    }
}
