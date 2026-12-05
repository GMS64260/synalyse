//! Analyse produit : entonnoirs enregistrés ou essayés à la volée, et parcours des visiteurs.
//!
//! Les événements des sessions de la période sont lus en flux, session par session,
//! et passés aux moteurs de `crate::analysis` : la mémoire ne dépend pas du volume.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::Row;

use super::stats::{Period, parse_period, project_scope};
use crate::AppState;
use crate::analysis::funnel::{self, FunnelCalculator, Hit, StepDef};
use crate::analysis::paths::PathCalculator;
use crate::audit;
use crate::auth::Principal;
use crate::authz::{self, On, Permission, Resource};
use crate::error::AppError;
use crate::store::Filters;
use crate::store::pg::product::each_event;

fn funnel_json(row: &Row) -> Value {
    json!({
        "id": row.get::<_, i64>(0),
        "name": row.get::<_, String>(1),
        "steps": row.get::<_, Value>(2),
        "created_at": row.get::<_, DateTime<Utc>>(3),
        "updated_at": row.get::<_, DateTime<Utc>>(4),
    })
}

const FUNNEL_COLUMNS: &str = "id, name, steps, created_at, updated_at";

#[derive(Deserialize)]
pub struct FunnelBody {
    name: String,
    steps: Vec<StepDef>,
}

fn clean(body: FunnelBody) -> Result<(String, Vec<StepDef>), AppError> {
    let name: String = body.name.trim().chars().filter(|c| !c.is_control()).take(100).collect();
    if name.is_empty() {
        return Err(AppError::bad("Donnez un nom à l'entonnoir."));
    }
    Ok((name, funnel::sanitize(body.steps).map_err(AppError::BadRequest)?))
}

/// Ce que le journal d'audit garde d'un entonnoir : son nom et ses étapes.
fn definition(funnel: &Value) -> Value {
    json!({ "name": funnel["name"], "steps": funnel["steps"] })
}

fn steps_value(steps: &[StepDef]) -> Value {
    serde_json::to_value(steps).expect("étapes sérialisables")
}

pub async fn list_funnels(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ReadAnalytics, Resource::None).await?;
    let rows = client
        .query(
            &format!(
                "SELECT {FUNNEL_COLUMNS} FROM funnels WHERE project_id = $1 AND deleted_at IS NULL ORDER BY name, id"
            ),
            &[&project_id],
        )
        .await?;
    Ok(Json(json!({ "funnels": rows.iter().map(funnel_json).collect::<Vec<_>>() })))
}

pub async fn create_funnel(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Json(body): Json<FunnelBody>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::ManageDefinitions, Resource::None)
            .await?;
    let (name, steps) = clean(body)?;
    let tx = client.transaction().await?;
    let row = tx
        .query_one(
            &format!("INSERT INTO funnels (project_id, name, steps, created_by) VALUES ($1, $2, $3, $4) RETURNING {FUNNEL_COLUMNS}"),
            &[&project_id, &name, &steps_value(&steps), &access.user_id()],
        )
        .await?;
    let funnel = funnel_json(&row);
    let entry = access.audit("funnel.create").target("funnel", row.get::<_, i64>(0)).after(definition(&funnel));
    audit::record(&*tx, entry).await?;
    tx.commit().await?;
    Ok(Json(funnel))
}

pub async fn update_funnel(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, funnel_id)): Path<(i64, i64)>,
    Json(body): Json<FunnelBody>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access = authz::check(
        &**client,
        &principal,
        On::Project(project_id),
        Permission::ManageDefinitions,
        Resource::Funnel(funnel_id),
    )
    .await?;
    let (name, steps) = clean(body)?;
    let tx = client.transaction().await?;
    let before = tx
        .query_opt(
            &format!(
                "SELECT {FUNNEL_COLUMNS} FROM funnels WHERE id = $1 AND project_id = $2 AND deleted_at IS NULL FOR UPDATE"
            ),
            &[&funnel_id, &project_id],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let row = tx
        .query_opt(
            &format!(
                "UPDATE funnels SET name = $3, steps = $4, updated_at = now()
                  WHERE id = $1 AND project_id = $2 AND deleted_at IS NULL RETURNING {FUNNEL_COLUMNS}"
            ),
            &[&funnel_id, &project_id, &name, &steps_value(&steps)],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let funnel = funnel_json(&row);
    let (before, after) = (definition(&funnel_json(&before)), definition(&funnel));
    // Un enregistrement sans changement n'écrit rien au journal.
    if before != after {
        audit::record(&*tx, access.audit("funnel.update").target("funnel", funnel_id).changes(&before, &after)).await?;
    }
    tx.commit().await?;
    Ok(Json(funnel))
}

pub async fn delete_funnel(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, funnel_id)): Path<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access = authz::check(
        &**client,
        &principal,
        On::Project(project_id),
        Permission::ManageDefinitions,
        Resource::Funnel(funnel_id),
    )
    .await?;
    let tx = client.transaction().await?;
    let row = tx
        .query_opt(
            &format!(
                "UPDATE funnels SET deleted_at = now() WHERE id = $1 AND project_id = $2 AND deleted_at IS NULL
                 RETURNING {FUNNEL_COLUMNS}"
            ),
            &[&funnel_id, &project_id],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let entry = access.audit("funnel.delete").target("funnel", funnel_id).before(definition(&funnel_json(&row)));
    audit::record(&*tx, entry).await?;
    tx.commit().await?;
    Ok(Json(json!({ "deleted": funnel_id })))
}

/// Lit les événements des visites de la période (filtres compris), groupés par visite et
/// triés par date, et les passe un à un à `each`.
async fn each_hit(
    client: &tokio_postgres::Client,
    project_id: i64,
    period: &Period,
    query: &HashMap<String, String>,
    pageviews_only: bool,
    mut each: impl FnMut(&Hit),
) -> Result<(), AppError> {
    let filters = Filters::parse(query)?;
    let scope = project_scope(client, project_id).await?;
    let range = period.range(&scope)?;
    each_event(client, &scope, &range, &filters, pageviews_only, |event| {
        let pageview = event.is_pageview();
        each(&Hit {
            session: event.session,
            ts_ms: event.ts_ms,
            pageview,
            path: event.path,
            name: (!pageview).then_some(event.name),
        })
    })
    .await
}

async fn run_funnel(
    client: &tokio_postgres::Client,
    project_id: i64,
    query: &HashMap<String, String>,
    steps: &[StepDef],
) -> Result<Value, AppError> {
    let period = parse_period(query)?;
    let mut calculator = FunnelCalculator::new(steps).map_err(AppError::BadRequest)?;
    each_hit(client, project_id, &period, query, false, |hit| calculator.push(hit)).await?;
    let mut report = serde_json::to_value(calculator.finish()).expect("rapport sérialisable");
    report["from"] = json!(period.from);
    report["to"] = json!(period.to);
    report["definition"] = steps_value(steps);
    Ok(report)
}

/// `GET funnels/{id}/report` : calcule un entonnoir enregistré sur une période.
pub async fn funnel_report(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, funnel_id)): Path<(i64, i64)>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ReadAnalytics, Resource::None).await?;
    let row = client
        .query_opt(
            "SELECT name, steps FROM funnels WHERE id = $1 AND project_id = $2 AND deleted_at IS NULL",
            &[&funnel_id, &project_id],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let steps: Vec<StepDef> = serde_json::from_value(row.get(1))
        .map_err(|e| AppError::Internal(format!("étapes illisibles de l'entonnoir {funnel_id} : {e}")))?;
    let mut report = run_funnel(&client, project_id, &query, &steps).await?;
    report["id"] = json!(funnel_id);
    report["name"] = json!(row.get::<_, String>(0));
    Ok(Json(report))
}

#[derive(Deserialize)]
pub struct Preview {
    steps: Vec<StepDef>,
}

/// `POST funnels/preview` : calcule des étapes sans les enregistrer, pour essayer avant de garder.
pub async fn preview_funnel(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
    Json(body): Json<Preview>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ReadAnalytics, Resource::None).await?;
    let steps = funnel::sanitize(body.steps).map_err(AppError::BadRequest)?;
    Ok(Json(run_funnel(&client, project_id, &query, &steps).await?))
}

/// `GET paths` : parcours de pages les plus fréquents. Paramètres : `depth` (2 à 8),
/// `max_nodes` (2 à 15), `start` (chemin de la page de départ).
pub async fn paths(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, AppError> {
    let period = parse_period(&query)?;
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ReadAnalytics, Resource::None).await?;
    let number = |key: &str, default: usize| query.get(key).and_then(|v| v.parse().ok()).unwrap_or(default);
    let mut calculator = PathCalculator::new(number("depth", 5), number("max_nodes", 6), query.get("start").cloned());
    each_hit(&client, project_id, &period, &query, true, |hit| calculator.push(hit.session, hit.path)).await?;
    let mut result = serde_json::to_value(calculator.finish()).expect("parcours sérialisables");
    result["from"] = json!(period.from);
    result["to"] = json!(period.to);
    Ok(Json(result))
}
