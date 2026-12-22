//! Mesure d'audience : résumé par période, répartitions, temps réel, et aperçu de tous les sites
//! d'une organisation.
//!
//! Toutes les statistiques partent des visites. Un filtre (canal, appareil, page vue…)
//! restreint les visites prises en compte, et donc tous les chiffres. Les requêtes vivent
//! dans `crate::store::pg::audience`. Un site mesuré sans bandeau n'a ni filtre, ni détail par heure,
//! et ses répartitions sont arrondies (`crate::exempt`).

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Days, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use deadpool_postgres::{Client, Transaction};
use serde::Serialize;
use serde_json::{Value, json};
use tokio_postgres::{GenericClient, IsolationLevel};
use utoipa::ToSchema;

use super::cursor::{self, Cursor, List};
use super::doc;
use super::projects::{OPEN_PROJECTS, opens_all};
use crate::AppState;
use crate::auth::Principal;
use crate::authz::{self, On, Permission, Resource};
use crate::error::{AppError, ErrorBody};
use crate::exempt;
use crate::store::pg::audience::{self, Audience, Dimension, Rank, Totals};
use crate::store::{DayRange, Filters, ProjectScope, QueryContext, day_start};

const MAX_RANGE_DAYS: i64 = 800;
/// Journées de site au plus par page de l'aperçu, soit 1 Mio de réponse environ : une longue période
/// rend moins de sites par page, la suite par le curseur. La mémoire d'une réponse ne dépend ainsi ni
/// du nombre de sites ni de la période.
const OVERVIEW_DAYS: i64 = 10_000;

/// Période demandée, en jours locaux du projet, bornes comprises.
#[derive(Debug, Clone, Copy)]
pub(super) struct Period {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl Period {
    /// Bornes de la période dans le fuseau courant du projet.
    pub fn range(&self, scope: &ProjectScope) -> Result<DayRange, AppError> {
        DayRange::new(self.from, self.to, scope.tz).ok_or_else(|| AppError::bad("Date invalide."))
    }
}

pub(super) fn parse_period(query: &HashMap<String, String>) -> Result<Period, AppError> {
    let day = |key: &str| -> Result<NaiveDate, AppError> {
        query
            .get(key)
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| AppError::bad(format!("Paramètre « {key} » attendu au format AAAA-MM-JJ.")))
    };
    period_from_days(day("from")?, day("to")?)
}

pub(super) fn period_from_days(from: NaiveDate, to: NaiveDate) -> Result<Period, AppError> {
    if to < from || (to - from).num_days() > MAX_RANGE_DAYS {
        return Err(AppError::bad("Période invalide."));
    }
    // Une borne au bord du calendrier n'a pas de lendemain : refusée comme avant.
    if from.pred_opt().is_none() || to.succ_opt().and_then(|d| d.succ_opt()).is_none() {
        return Err(AppError::bad("Date invalide."));
    }
    Ok(Period { from, to })
}

/// Contexte des requêtes d'analyse d'un projet : son fuseau courant et son mode de mesure.
pub(super) async fn project_scope(client: &impl GenericClient, project_id: i64) -> Result<QueryContext, AppError> {
    let row = client.query_one("SELECT timezone, exempt_mode FROM projects WHERE id = $1", &[&project_id]).await?;
    Ok(query_context(project_id, row.get(0), row.get(1)))
}

fn query_context(project_id: i64, timezone: &str, exempt_mode: bool) -> QueryContext {
    QueryContext::new(ProjectScope { id: project_id, tz: timezone.parse().unwrap_or(chrono_tz::UTC) }, exempt_mode)
}

/// Transaction des lectures d'un rapport : un instantané en lecture seule, sans boucle imbriquée.
///
/// Les rapports joignent les événements et les visites de la période (répartition par page ou
/// par événement, filtre par page vue, entonnoirs, parcours, objectifs). Aucun index ne mène d'une
/// visite à ses événements, ni d'un événement à sa visite (migration 0015) : une boucle imbriquée
/// relit toute la période d'un côté pour chaque ligne de l'autre. PostgreSQL ne la choisit que
/// s'il croit l'un des côtés presque vide, ce qui arrive entre deux ANALYZE automatiques pour les
/// lignes écrites depuis le dernier : un projet neuf, une rafale du jour. Mesuré à l'étape 5a-4c :
/// 25 s dans une petite base, 77 s dans une base d'un million d'événements, pour la répartition
/// par page du jour après le banc de référence, au lieu d'une fraction de seconde. Une jointure par
/// hachage reste linéaire quoi que disent les statistiques. Une jointure qu'une boucle imbriquée
/// seule peut calculer (sur une expression, comme celle des objectifs) reste permise :
/// `enable_nestloop = off` la rend seulement chère pour le planificateur. Jusqu'à PostgreSQL 17,
/// ce surcoût (10¹⁰) dépasse tous les seuils du JIT, qui compilerait la requête à chaque appel :
/// le JIT est donc coupé aussi, comme au palier S. Il noie aussi les petits écarts de coût : les
/// autres jointures d'une telle requête peuvent passer par un tri et une fusion au lieu d'un
/// hachage, sans redevenir quadratiques.
pub(super) async fn report_transaction(client: &mut Client) -> Result<Transaction<'_>, AppError> {
    let tx = client.build_transaction().isolation_level(IsolationLevel::RepeatableRead).read_only(true).start().await?;
    tx.batch_execute("SET LOCAL enable_nestloop = off; SET LOCAL jit = off").await?;
    Ok(tx)
}

fn point(totals: &Totals) -> Value {
    json!({"sessions": totals.sessions, "visitors": totals.visitors, "pageviews": totals.pageviews,
        "events": totals.events})
}

/// Série par jour, une journée sans visite omise. Quand le fuseau du site a changé, une journée peut
/// n'être archivée qu'en partie jusqu'au passage suivant de la conservation : ses deux lignes, qui se
/// suivent, n'en font qu'une.
fn day_points<'a>(days: impl Iterator<Item = (NaiveDate, &'a Totals)>) -> Vec<DayPoint> {
    let mut points: Vec<DayPoint> = Vec::with_capacity(days.size_hint().0);
    for (day, totals) in days {
        match points.last_mut() {
            Some(point) if point.day == day => {
                point.sessions += totals.sessions;
                point.visitors += totals.visitors;
                point.pageviews += totals.pageviews;
                point.events += totals.events;
            }
            _ => points.push(DayPoint {
                day,
                sessions: totals.sessions,
                visitors: totals.visitors,
                pageviews: totals.pageviews,
                events: totals.events,
            }),
        }
    }
    points
}

/// Chiffres d'une période : comptes, taux de rebond et durée moyenne d'une visite.
fn figures(scope: &QueryContext, totals: &Totals) -> Value {
    let mut out = point(totals);
    out["bounce_rate"] = json!(per_session(scope, totals.bounces as f64, totals));
    out["avg_session_seconds"] = json!(per_session(scope, totals.seconds, totals));
    out
}

/// Moyenne par visite ; zéro sans visite. En mode sans bandeau, rien sous cinq visiteurs : la moyenne
/// d'une seule visite en serait la durée.
fn per_session(scope: &QueryContext, sum: f64, totals: &Totals) -> Option<f64> {
    if scope.hides(totals.visitors) {
        return None;
    }
    Some(if totals.sessions > 0 { sum / totals.sessions as f64 } else { 0.0 })
}

/// `GET stats/summary` : totaux de la période et série par jour (ou par heure avec `interval=hour`
/// sur une seule journée).
#[utoipa::path(
    get,
    path = "/projects/{project_id}/stats/summary",
    operation_id = "stats_summary",
    tag = "audience",
    summary = "Résumé d'audience",
    description = "Totaux de la période et série par jour, ou par heure (`interval=hour`, une seule \
                   journée). Sans filtre, les journées archivées comptent par leurs agrégats.",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        doc::PeriodParams,
        ("interval" = Option<String>, Query, description = "`hour` : série par heure d'une seule journée."),
        doc::FilterParams,
    ),
    responses(
        (status = 200, description = "Totaux et série.", body = doc::Summary),
        (status = 400, description = "Période ou filtre invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn summary(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, AppError> {
    let period = parse_period(&query)?;
    let hourly = query.get("interval").is_some_and(|i| i == "hour");
    if hourly && period.from != period.to {
        return Err(AppError::bad("Le détail par heure porte sur une seule journée."));
    }
    let mut client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ReadAnalytics, Resource::None).await?;
    let tx = report_transaction(&mut client).await?;
    let scope = project_scope(&*tx, project_id).await?;
    let filters = scope.filters(&query)?;
    if hourly && scope.exempt {
        return Err(exempt::closed("le détail par heure est fermé."));
    }
    let range = period.range(&scope)?;

    // Une journée archivée n'a que ses totaux : ni filtre, ni détail par heure.
    let include_archives = !hourly && filters.is_empty();
    let (totals, points, archives, estimated) = if include_archives {
        let read = audience::whole(&*tx, &scope, &range).await?;
        let points = json!(day_points(read.days.iter().map(|d| (d.day, &d.totals))));
        (read.totals, points, read.archived_days, read.estimated)
    } else {
        let totals = audience::totals(&*tx, &scope, &range, &filters).await?;
        let archives = audience::archived_days(&*tx, project_id, &range).await?;
        let points = if hourly {
            let hours = audience::hourly(&*tx, &scope, &range, &filters).await?;
            let with_hour = |(hour, totals): &(i32, Totals)| {
                let mut p = point(totals);
                p["hour"] = json!(hour);
                p
            };
            Value::Array(hours.iter().map(with_hour).collect())
        } else {
            let days = audience::daily(&*tx, &scope, &range, &filters).await?;
            json!(day_points(days.iter().map(|(day, totals)| (*day, totals))))
        };
        (totals, points, archives, false)
    };
    tx.commit().await?;

    let mut body = figures(&scope, &totals);
    body["from"] = json!(period.from);
    body["to"] = json!(period.to);
    body["archived_days"] = json!(archives);
    body["archive_excluded"] = json!(archives > 0 && !include_archives);
    body["visitors_estimated"] = json!(estimated);
    body[if hourly { "by_hour" } else { "by_day" }] = points;
    Ok(Json(body))
}

// L'aperçu s'écrit depuis ces types, et non par `json!` : un arbre de valeurs prendrait vingt fois la
// place des chiffres.

/// Audience de tous les sites d'une organisation sur une même période.
#[derive(Serialize, ToSchema)]
pub struct Overview {
    from: NaiveDate,
    to: NaiveDate,
    /// Période précédente de même durée.
    previous_from: NaiveDate,
    previous_to: NaiveDate,
    sites: Vec<SiteOverview>,
    /// Curseur de la page suivante ; null à la dernière.
    next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct SiteOverview {
    project_id: i64,
    name: String,
    domains: Vec<String>,
    timezone: String,
    /// La période n'est pas finie dans le fuseau du site : `previous` ne compte alors que les visites
    /// commencées avant le même jour et la même heure de la période précédente. Une telle visite compte
    /// entière, avec ses pages et sa durée d'après cette heure : seuls `sessions` et `visitors` se
    /// comparent strictement. Une journée archivée ne se coupe pas, elle compte entière ; cela n'arrive
    /// que si la période a plus de jours que la conservation des visites détaillées du site. Pour un
    /// site mesuré sans bandeau, `previous` compte toujours la période précédente entière : la couper
    /// à l'heure présente dirait à quelle heure ses visites ont eu lieu.
    partial: bool,
    /// Le site est mesuré sans bandeau de consentement.
    exempt_mode: bool,
    current: PeriodFigures,
    previous: PeriodFigures,
    /// Journées de la période qui ont au moins une visite.
    by_day: Vec<DayPoint>,
    /// Visiteurs actifs dans les cinq dernières minutes ; à la dizaine la plus proche pour un site
    /// mesuré sans bandeau.
    last_5_minutes: i64,
    /// Fin de la dernière visite gardée en détail ; null si le site n'en a aucune. À l'heure près, par
    /// défaut, pour un site mesuré sans bandeau.
    last_visit_at: Option<DateTime<Utc>>,
}

/// Chiffres d'une période.
#[derive(Serialize, ToSchema)]
pub struct PeriodFigures {
    visitors: i64,
    sessions: i64,
    pageviews: i64,
    /// Tous les événements, pages vues comprises.
    events: i64,
    /// Null sous cinq visiteurs pour un site mesuré sans bandeau.
    bounce_rate: Option<f64>,
    /// Null sous cinq visiteurs pour un site mesuré sans bandeau.
    avg_session_seconds: Option<f64>,
    /// Visiteurs additionnés sur plusieurs journées archivées : un majorant.
    visitors_estimated: bool,
}

#[derive(Serialize, ToSchema)]
pub struct DayPoint {
    day: NaiveDate,
    sessions: i64,
    visitors: i64,
    pageviews: i64,
    events: i64,
}

impl PeriodFigures {
    fn new(scope: &QueryContext, read: &Audience) -> Self {
        let totals = &read.totals;
        Self {
            visitors: totals.visitors,
            sessions: totals.sessions,
            pageviews: totals.pageviews,
            events: totals.events,
            bounce_rate: per_session(scope, totals.bounces as f64, totals),
            avg_session_seconds: per_session(scope, totals.seconds, totals),
            visitors_estimated: read.estimated,
        }
    }
}

/// Période de même durée, juste avant.
fn previous_period(period: &Period) -> Result<Period, AppError> {
    let days = Days::new((period.to - period.from).num_days().unsigned_abs() + 1);
    match (period.from.checked_sub_days(days), period.from.pred_opt()) {
        (Some(from), Some(to)) => period_from_days(from, to),
        _ => Err(AppError::bad("Date invalide.")),
    }
}

/// Période précédente, arrêtée au même jour et à la même heure du site si la période demandée est en
/// cours : une matinée se compare à une matinée, pas à une journée entière. La coupure porte sur le
/// début des visites : celles commencées avant comptent entières. Une journée archivée ne se coupe
/// pas : si la coupure y tombe, elle compte entière. Le mode sans bandeau n'admet pas cette coupure :
/// relue au fil du jour, elle donnerait l'heure de chaque visite de la veille.
fn comparable(range: &DayRange, previous: DayRange, tz: Tz, now: DateTime<Utc>) -> Option<DayRange> {
    if now >= range.end {
        return Some(previous);
    }
    let local = now.with_timezone(&tz).naive_local();
    let day = local.date().checked_sub_signed(range.from - previous.from)?;
    let end = match tz.from_local_datetime(&day.and_time(local.time())).latest() {
        Some(same_time) => same_time.with_timezone(&Utc),
        // Heure sautée ce jour-là par le passage à l'heure d'été : même durée depuis minuit.
        None => day_start(day, tz)? + (now - day_start(local.date(), tz)?),
    };
    Some(DayRange { to: day, end, ..previous })
}

/// `GET orgs/{org_id}/overview` : tous les sites de l'organisation sur une même période.
#[utoipa::path(
    get,
    path = "/orgs/{org_id}/overview",
    operation_id = "stats_overview",
    tag = "audience",
    summary = "Tous les sites d'une organisation",
    description = "Audience de chaque projet ouvert à l'appelant, du plus récemment créé au plus ancien : \
                   la période, la période précédente de même durée, la série par jour, les visiteurs \
                   actifs et la dernière visite. Les chiffres d'un site sont ceux de son résumé \
                   (`stats/summary`) ; les jours, ceux de son fuseau. Une personne vue sur deux sites \
                   compte dans chacun : les visiteurs ne s'additionnent pas d'un site à l'autre.",
    params(
        ("org_id" = i64, Path, description = "Identifiant de l'organisation"),
        doc::PeriodParams,
        ("limit" = Option<i64>, Query, description = "Sites par page, de 1 à 100 (50 par défaut) ; moins \
                   si la période est longue : une page compte 10 000 journées de site au plus."),
        ("cursor" = Option<String>, Query, description = "`next_cursor` de la page précédente."),
    ),
    responses(
        (status = 200, description = "Un élément par site.", body = Overview),
        (status = 400, description = "Période ou curseur invalide (`bad_request`).", body = ErrorBody),
    ),
    security(
        ("session" = []),
        ("jeton_organisation" = ["read"]),
        ("jeton_organisation" = ["read_personal"]),
        ("jeton_organisation" = ["admin"]),
    )
)]
pub async fn overview(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Overview>, AppError> {
    let period = parse_period(&query)?;
    let before = previous_period(&period)?;
    let limit = cursor::limit(query.get("limit").and_then(|l| l.parse().ok()), 50, 100).min(sites_per_page(&period));
    let after = match Cursor::decode(List::Sites, query.get("cursor").map(String::as_str))? {
        Some(cursor) => Some((cursor.at, cursor.int_id()?)),
        None => None,
    };
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Org(org_id), Permission::ReadOrganization, Resource::None).await?;
    let tx = report_transaction(&mut client).await?;
    // Une ligne de plus que la page : elle dit s'il en reste une autre.
    let mut rows = tx
        .query(
            &format!(
                "SELECT id, name, domains, timezone, exempt_mode, created_at FROM {OPEN_PROJECTS}
                    AND ($4::timestamptz IS NULL OR (created_at, id) < ($4, $5))
                  ORDER BY created_at DESC, id DESC LIMIT $6"
            ),
            &[
                &org_id,
                &opens_all(&access),
                &access.user_id(),
                &after.map(|(at, _)| at),
                &after.map(|(_, id)| id),
                &(limit + 1),
            ],
        )
        .await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let next_cursor = rows.last().filter(|_| more).map(|r| Cursor::encode(List::Sites, r.get(5), r.get::<_, i64>(0)));
    let now = Utc::now();
    let mut sites = Vec::with_capacity(rows.len());
    for row in rows {
        let (id, timezone): (i64, String) = (row.get(0), row.get(3));
        let scope = query_context(id, &timezone, row.get(4));
        let range = period.range(&scope)?;
        let mut previous = before.range(&scope)?;
        if !scope.exempt {
            previous = comparable(&range, previous, scope.tz, now).ok_or_else(|| AppError::bad("Date invalide."))?;
        }
        let current = audience::whole(&*tx, &scope, &range).await?;
        let previous = audience::whole(&*tx, &scope, &previous).await?;
        let (last_5_minutes, _) = audience::realtime(&*tx, &scope).await?;
        sites.push(SiteOverview {
            project_id: id,
            name: row.get(1),
            domains: row.get(2),
            timezone,
            partial: now < range.end,
            exempt_mode: scope.exempt,
            current: PeriodFigures::new(&scope, &current),
            previous: PeriodFigures::new(&scope, &previous),
            by_day: day_points(current.days.iter().map(|d| (d.day, &d.totals))),
            last_5_minutes,
            last_visit_at: audience::last_visit(&*tx, &scope).await?,
        });
    }
    tx.commit().await?;
    Ok(Json(Overview {
        from: period.from,
        to: period.to,
        previous_from: before.from,
        previous_to: before.to,
        sites,
        next_cursor,
    }))
}

/// Sites au plus par page de l'aperçu, pour une période donnée ([`OVERVIEW_DAYS`]).
fn sites_per_page(period: &Period) -> i64 {
    (OVERVIEW_DAYS / ((period.to - period.from).num_days() + 1)).max(1)
}

/// `GET stats/breakdown?dim=…` : répartition des visites selon une dimension.
/// `page` et `event` comptent des événements ; les autres dimensions comptent des visites.
#[utoipa::path(
    get,
    path = "/projects/{project_id}/stats/breakdown",
    operation_id = "stats_breakdown",
    tag = "audience",
    summary = "Répartition d'audience",
    description = "Répartition des visites selon une dimension, par visiteurs décroissants. `page` et \
                   `event` comptent des événements ; les autres dimensions, des visites. Pour un site \
                   mesuré sans bandeau (`rounded`), les nombres sont arrondis à la dizaine la plus \
                   proche, les lignes de moins de cinq visiteurs sont réunies dans `others`, et les \
                   dimensions `channel` et `utm_…` sont fermées (403).",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        doc::PeriodParams,
        ("dim" = String, Query, description = "Dimension : `channel`, `referrer`, `utm_source`, `utm_medium`, \
                                               `utm_campaign`, `device`, `browser`, `os`, `lang`, `entry`, \
                                               `exit`, `page` ou `event`."),
        ("limit" = Option<i64>, Query, description = "Lignes rendues, de 1 à 500 (10 par défaut)."),
        doc::FilterParams,
    ),
    responses(
        (status = 200, description = "Lignes de la répartition.", body = doc::Breakdown),
        (status = 400, description = "Période, dimension ou filtre invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn breakdown(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, AppError> {
    let period = parse_period(&query)?;
    let name = query.get("dim").map(String::as_str).unwrap_or("");
    let dim = Dimension::parse(name)
        .filter(|d| *d != Dimension::CustomEvent)
        .ok_or_else(|| AppError::bad("Dimension inconnue."))?;
    let limit: i64 = query.get("limit").and_then(|l| l.parse().ok()).unwrap_or(10).clamp(1, 500);
    let mut client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ReadAnalytics, Resource::None).await?;
    let tx = report_transaction(&mut client).await?;
    let scope = project_scope(&*tx, project_id).await?;
    let filters = scope.filters(&query)?;
    let range = period.range(&scope)?;
    let read = audience::breakdown(&*tx, &scope, &range, &filters, dim, limit, Rank::Visitors).await?;
    tx.commit().await?;
    let volume = if dim == Dimension::Page { "pageviews" } else { "count" };
    let rows: Vec<Value> = read
        .rows
        .iter()
        .map(|r| {
            let mut row = json!({"label": r.label, "visitors": r.visitors, "sessions": r.sessions});
            if dim.is_session() {
                row["pageviews"] = json!(r.pageviews);
                row["bounce_rate"] = json!(r.bounce_rate());
            } else {
                row[volume] = json!(r.hits);
            }
            row
        })
        .collect();
    // Une visite compte dans une seule ligne d'une dimension de visite, dans plusieurs pages ou
    // événements : le reste se donne dans l'unité qui s'additionne.
    let others = read.others.map(|others| {
        if dim.is_session() {
            json!({"labels": others.labels, "sessions": others.sessions})
        } else {
            json!({"labels": others.labels, volume: others.hits})
        }
    });
    Ok(Json(json!({"dim": name, "rounded": scope.exempt, "rows": rows, "others": others})))
}

/// Classement utilisé par les rapports compatibles Matomo, trié par visites ou par déclenchements.
pub(super) async fn audience_rank(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    dim: Dimension,
    limit: i64,
) -> Result<Vec<(String, i64)>, AppError> {
    let read = audience::breakdown(client, scope, range, &Filters::default(), dim, limit, Rank::Volume).await?;
    Ok(read.rows.into_iter().map(|r| (r.label, if dim.is_session() { r.sessions } else { r.hits })).collect())
}

/// `GET stats/realtime` : visiteurs actifs sur les cinq et trente dernières minutes.
#[utoipa::path(
    get,
    path = "/projects/{project_id}/stats/realtime",
    operation_id = "stats_realtime",
    tag = "audience",
    summary = "Visiteurs actifs",
    description = "Visiteurs dont la visite a été active dans les cinq et trente dernières minutes, à la \
                   dizaine la plus proche pour un site mesuré sans bandeau (`rounded`).",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    responses((status = 200, description = "Visiteurs actifs sur cinq et trente minutes.", body = doc::Realtime)),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn realtime(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ReadAnalytics, Resource::None).await?;
    let scope = project_scope(&**client, project_id).await?;
    let (five, thirty) = audience::realtime(&**client, &scope).await?;
    Ok(Json(json!({ "last_5_minutes": five, "last_30_minutes": thirty, "rounded": scope.exempt })))
}

#[cfg(test)]
mod tests {
    use chrono_tz::Europe::Paris;

    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    /// Bornes de la période précédente comparée, pour une période et un instant donnés.
    fn compared(from: &str, to: &str, now: &str) -> (NaiveDate, NaiveDate, DateTime<Utc>, DateTime<Utc>) {
        let period = period_from_days(day(from), day(to)).unwrap();
        let before = previous_period(&period).unwrap();
        let range = |p: &Period| DayRange::new(p.from, p.to, Paris).unwrap();
        let out = comparable(&range(&period), range(&before), Paris, at(now)).unwrap();
        (out.from, out.to, out.start, out.end)
    }

    #[test]
    fn a_finished_period_compares_to_the_whole_previous_one() {
        assert_eq!(
            compared("2026-11-08", "2026-11-14", "2026-12-01T10:00:00Z"),
            (day("2026-11-01"), day("2026-11-07"), at("2026-10-31T23:00:00Z"), at("2026-11-07T23:00:00Z"))
        );
        // Terminée à l'instant même où commence le lendemain, heure du site.
        assert_eq!(compared("2026-11-14", "2026-11-14", "2026-11-14T23:00:00Z").3, at("2026-11-13T23:00:00Z"));
    }

    #[test]
    fn a_running_period_compares_to_the_same_day_and_time() {
        // Sept jours jusqu'à aujourd'hui, 11 h à Paris : la semaine d'avant s'arrête à 11 h aussi.
        assert_eq!(
            compared("2026-12-15", "2026-12-21", "2026-12-21T10:00:00Z"),
            (day("2026-12-08"), day("2026-12-14"), at("2026-12-07T23:00:00Z"), at("2026-12-14T10:00:00Z"))
        );
        // Mois en cours, le 10 à midi : les neuf jours et demi correspondants, pas trente et un.
        let (_, to, _, end) = compared("2026-12-01", "2026-12-31", "2026-12-10T11:00:00Z");
        assert_eq!((to, end), (day("2026-11-09"), at("2026-11-09T11:00:00Z")));
    }

    #[test]
    fn the_same_time_is_the_local_one_across_a_clock_change() {
        // Passage à l'heure d'hiver le 25 octobre 2026 : 9 h à Paris avant comme après.
        assert_eq!(compared("2026-10-26", "2026-10-26", "2026-10-26T08:00:00Z").3, at("2026-10-25T08:00:00Z"));
        assert_eq!(compared("2026-10-24", "2026-10-30", "2026-10-30T08:00:00Z").3, at("2026-10-23T07:00:00Z"));
        // Dernière minute d'une journée de 25 h.
        assert_eq!(compared("2026-10-25", "2026-10-25", "2026-10-25T22:59:00Z").3, at("2026-10-24T21:59:00Z"));
        // 2 h 30 n'existe pas le 29 mars 2026 : deux heures et demie après minuit.
        assert_eq!(compared("2026-03-30", "2026-03-30", "2026-03-30T00:30:00Z").3, at("2026-03-29T01:30:00Z"));
    }

    /// Une journée en partie archivée (deux lignes) ne fait qu'un point.
    #[test]
    fn a_day_is_one_point() {
        let totals = |sessions, pageviews| Totals {
            sessions,
            visitors: sessions,
            pageviews,
            events: pageviews,
            ..Totals::default()
        };
        let days = [
            (day("2026-12-01"), totals(1, 2)),
            (day("2026-12-02"), totals(3, 4)),
            (day("2026-12-02"), totals(5, 6)),
            (day("2026-12-04"), totals(7, 8)),
        ];
        let points = day_points(days.iter().map(|(day, totals)| (*day, totals)));
        let read: Vec<_> = points.iter().map(|p| (p.day, p.sessions, p.visitors, p.pageviews, p.events)).collect();
        assert_eq!(
            read,
            [(day("2026-12-01"), 1, 1, 2, 2), (day("2026-12-02"), 8, 8, 10, 10), (day("2026-12-04"), 7, 7, 8, 8)]
        );
    }

    /// Une page de l'aperçu compte 10 000 journées de site au plus, et un site au moins.
    #[test]
    fn a_long_period_lists_fewer_sites() {
        let sites = |from: &str, to: &str| sites_per_page(&period_from_days(day(from), day(to)).unwrap());
        assert_eq!(sites("2026-09-13", "2026-12-21"), 100, "cent jours : rien ne change");
        assert_eq!(sites("2024-10-12", "2026-12-21"), 12, "la plus longue période");
    }

    #[test]
    fn a_period_to_come_compares_to_nothing() {
        let (_, _, start, end) = compared("2026-12-15", "2026-12-21", "2026-12-10T10:00:00Z");
        assert!(end <= start);
    }

    #[test]
    fn dates_at_the_edge_of_the_calendar_are_refused() {
        let first = NaiveDate::MIN.succ_opt().unwrap();
        assert!(previous_period(&Period { from: first, to: first }).is_err());
    }
}
