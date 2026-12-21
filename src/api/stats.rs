//! Mesure d'audience : résumé par période, répartitions et temps réel.
//!
//! Toutes les statistiques partent des visites. Un filtre (canal, appareil, page vue…)
//! restreint les visites prises en compte, et donc tous les chiffres. Les requêtes vivent
//! dans `crate::store::pg::audience`.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::NaiveDate;
use deadpool_postgres::{Client, Transaction};
use serde_json::{Value, json};
use tokio_postgres::{GenericClient, IsolationLevel};

use super::doc;
use crate::AppState;
use crate::auth::Principal;
use crate::authz::{self, On, Permission, Resource};
use crate::error::{AppError, ErrorBody};
use crate::store::pg::audience::{self, Dimension, Rank, Totals};
use crate::store::{DayRange, Filters, ProjectScope, QueryContext};

const MAX_RANGE_DAYS: i64 = 800;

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

/// Contexte des requêtes d'analyse d'un projet : son fuseau courant et le drapeau réservé du
/// mode exempté.
pub(super) async fn project_scope(client: &impl GenericClient, project_id: i64) -> Result<QueryContext, AppError> {
    let row = client.query_one("SELECT timezone, exempt_mode FROM projects WHERE id = $1", &[&project_id]).await?;
    let timezone: String = row.get(0);
    let scope = ProjectScope { id: project_id, tz: timezone.parse().unwrap_or(chrono_tz::UTC) };
    Ok(QueryContext::new(scope, row.get(1)))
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
    let filters = Filters::parse(&query)?;
    let tx = report_transaction(&mut client).await?;
    let scope = project_scope(&*tx, project_id).await?;
    let range = period.range(&scope)?;

    let mut total = audience::totals(&*tx, &scope, &range, &filters).await?;
    let raw_sessions = total.sessions;
    let include_archives = !hourly && filters.is_empty();
    let mut archives = 0;
    let mut points = Vec::new();
    if include_archives {
        for day in audience::audience_days(&*tx, &scope, &range).await? {
            if day.archived {
                let t = &day.totals;
                total.sessions += t.sessions;
                total.visitors += t.visitors;
                total.pageviews += t.pageviews;
                total.events += t.events;
                total.bounces += t.bounces;
                total.seconds += t.seconds;
                archives += 1;
            }
            let mut p = point(&day.totals);
            p["day"] = json!(day.day);
            points.push(p);
        }
    } else {
        archives = audience::archived_days(&*tx, project_id, &range).await?;
        if hourly {
            for (hour, totals) in audience::hourly(&*tx, &scope, &range, &filters).await? {
                let mut p = point(&totals);
                p["hour"] = json!(hour);
                points.push(p);
            }
        } else {
            for (day, totals) in audience::daily(&*tx, &scope, &range, &filters).await? {
                let mut p = point(&totals);
                p["day"] = json!(day);
                points.push(p);
            }
        }
    }
    tx.commit().await?;

    let sessions = total.sessions;
    let mut body = json!({
        "from": period.from,
        "to": period.to,
        "visitors": total.visitors,
        "sessions": sessions,
        "pageviews": total.pageviews,
        "events": total.events,
        "archived_days": archives,
        "archive_excluded": archives > 0 && !include_archives,
        "visitors_estimated": include_archives && (archives > 1 || (archives == 1 && raw_sessions > 0)),
        "bounce_rate": if sessions > 0 { total.bounces as f64 / sessions as f64 } else { 0.0 },
        "avg_session_seconds": if sessions > 0 { total.seconds / sessions as f64 } else { 0.0 },
    });
    body[if hourly { "by_hour" } else { "by_day" }] = Value::Array(points);
    Ok(Json(body))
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
                   `event` comptent des événements ; les autres dimensions, des visites.",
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
    let filters = Filters::parse(&query)?;
    let tx = report_transaction(&mut client).await?;
    let scope = project_scope(&*tx, project_id).await?;
    let range = period.range(&scope)?;
    let rows = audience::breakdown(&*tx, &scope, &range, &filters, dim, limit, Rank::Visitors).await?;
    tx.commit().await?;
    let rows: Vec<Value> = rows
        .iter()
        .map(|r| {
            let mut row = json!({"label": r.label, "visitors": r.visitors, "sessions": r.sessions});
            if dim.is_session() {
                row["pageviews"] = json!(r.pageviews);
                row["bounce_rate"] = json!(if r.sessions > 0 { r.bounces as f64 / r.sessions as f64 } else { 0.0 });
            } else {
                row[if dim == Dimension::Page { "pageviews" } else { "count" }] = json!(r.hits);
            }
            row
        })
        .collect();
    Ok(Json(json!({"dim": name, "rows": rows})))
}

/// Classement utilisé par les rapports compatibles Matomo, trié par visites ou par déclenchements.
pub(super) async fn audience_rank(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    dim: Dimension,
    limit: i64,
) -> Result<Vec<(String, i64)>, AppError> {
    let rows = audience::breakdown(client, scope, range, &Filters::default(), dim, limit, Rank::Volume).await?;
    Ok(rows.into_iter().map(|r| (r.label, if dim.is_session() { r.sessions } else { r.hits })).collect())
}

/// `GET stats/realtime` : visiteurs actifs sur les cinq et trente dernières minutes.
#[utoipa::path(
    get,
    path = "/projects/{project_id}/stats/realtime",
    operation_id = "stats_realtime",
    tag = "audience",
    summary = "Visiteurs actifs",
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
    let (five, thirty) = audience::realtime(&**client, project_id).await?;
    Ok(Json(json!({ "last_5_minutes": five, "last_30_minutes": thirty })))
}
