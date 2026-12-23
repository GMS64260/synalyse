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
use tokio_postgres::{GenericClient, Row};
use utoipa::ToSchema;

use super::doc;
use super::stats::{parse_period, project_scope, report_transaction};
use crate::AppState;
use crate::analysis::funnel::{self, FunnelCalculator, Hit, MatchOp, StepDef};
use crate::analysis::paths::{NODES, Stage};
use crate::analysis::walk::{PathsResult, Rules};
use crate::audit;
use crate::auth::Principal;
use crate::authz::{self, On, Permission, Resource};
use crate::error::{AppError, ErrorBody};
use crate::exempt;
use crate::store::QueryContext;
use crate::store::pg::product::{each_event, visits};
use crate::store::pg::walks;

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

/// Entonnoir à enregistrer.
#[derive(Deserialize, ToSchema)]
pub struct FunnelBody {
    /// Nom (100 caractères au plus).
    name: String,
    /// Étapes, dans l'ordre (de 2 à 12).
    steps: Vec<StepDef>,
}

fn clean(body: FunnelBody) -> Result<(String, Vec<StepDef>), AppError> {
    let name: String = body.name.trim().chars().filter(|c| !c.is_control()).take(100).collect();
    if name.is_empty() {
        return Err(AppError::bad("Donnez un nom à l'entonnoir."));
    }
    Ok((name, funnel::sanitize(body.steps).map_err(AppError::BadRequest)?))
}

/// En mode sans bandeau, une étape est une page ou une action précise. Un motif réunit des pages au choix
/// de qui le saisit : en ajouter une à un ensemble connu ferait basculer l'arrondi, et trahirait une
/// visite isolée.
fn precise(scope: &QueryContext, steps: &[StepDef]) -> Result<(), AppError> {
    if scope.exempt && steps.iter().any(|step| step.op != MatchOp::Equals) {
        return Err(exempt::closed("une étape d'entonnoir y est une page ou un événement précis, pas un motif."));
    }
    Ok(())
}

/// Ce que le journal d'audit garde d'un entonnoir : son nom et ses étapes.
fn definition(funnel: &Value) -> Value {
    json!({ "name": funnel["name"], "steps": funnel["steps"] })
}

fn steps_value(steps: &[StepDef]) -> Value {
    serde_json::to_value(steps).expect("étapes sérialisables")
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/funnels",
    operation_id = "product_list_funnels",
    tag = "analyse produit",
    summary = "Lister les entonnoirs",
    description = "Ceux de ces routes seulement. L'interface montre ceux des analyses (`GET insights?kind=funnel`), qui \
                   ont un délai, un ordre, des exclusions et une répartition.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    responses((status = 200, description = "Entonnoirs enregistrés, par nom.", body = doc::FunnelList)),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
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

#[utoipa::path(
    post,
    path = "/projects/{project_id}/funnels",
    operation_id = "product_create_funnel",
    tag = "analyse produit",
    summary = "Enregistrer un entonnoir",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    request_body = FunnelBody,
    responses(
        (status = 200, description = "L'entonnoir enregistré.", body = doc::Funnel),
        (status = 400, description = "Nom vide ou étapes invalides (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn create_funnel(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    super::JsonBody(body): super::JsonBody<FunnelBody>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::ManageDefinitions, Resource::None)
            .await?;
    let (name, steps) = clean(body)?;
    let tx = client.transaction().await?;
    precise(&project_scope(&*tx, project_id).await?, &steps)?;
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

#[utoipa::path(
    put,
    path = "/projects/{project_id}/funnels/{funnel_id}",
    operation_id = "product_update_funnel",
    tag = "analyse produit",
    summary = "Modifier un entonnoir",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("funnel_id" = i64, Path, description = "Identifiant de l'entonnoir")),
    request_body = FunnelBody,
    responses(
        (status = 200, description = "L'entonnoir modifié.", body = doc::Funnel),
        (status = 400, description = "Nom vide ou étapes invalides (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn update_funnel(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, funnel_id)): Path<(i64, i64)>,
    super::JsonBody(body): super::JsonBody<FunnelBody>,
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
    precise(&project_scope(&*tx, project_id).await?, &steps)?;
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

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/funnels/{funnel_id}",
    operation_id = "product_delete_funnel",
    tag = "analyse produit",
    summary = "Supprimer un entonnoir",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("funnel_id" = i64, Path, description = "Identifiant de l'entonnoir")),
    responses((status = 200, description = "Entonnoir supprimé.", body = doc::Deleted)),
    security(("session" = []), ("jeton" = ["admin"]))
)]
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

async fn run_funnel(
    client: &impl GenericClient,
    project_id: i64,
    query: &HashMap<String, String>,
    steps: &[StepDef],
) -> Result<Value, AppError> {
    let period = parse_period(query)?;
    let scope = project_scope(client, project_id).await?;
    let filters = scope.filters(query)?;
    precise(&scope, steps)?;
    let range = period.range(&scope)?;
    let mut calculator = FunnelCalculator::new(steps, scope.exempt).map_err(AppError::BadRequest)?;
    each_event(client, &scope, &range, &filters, |event| {
        let pageview = event.is_pageview();
        calculator.push(&Hit {
            session: event.session,
            visitor: event.visitor,
            ts_ms: event.ts_ms,
            pageview,
            path: event.path,
            name: (!pageview).then_some(event.name),
        })
    })
    .await?;
    let mut report = serde_json::to_value(calculator.finish()).expect("rapport sérialisable");
    report["rounded"] = json!(scope.exempt);
    report["from"] = json!(period.from);
    report["to"] = json!(period.to);
    report["definition"] = steps_value(steps);
    Ok(report)
}

/// `GET funnels/{id}/report` : calcule un entonnoir enregistré sur une période.
#[utoipa::path(
    get,
    path = "/projects/{project_id}/funnels/{funnel_id}/report",
    operation_id = "product_funnel_report",
    tag = "analyse produit",
    summary = "Rapport d'un entonnoir",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("funnel_id" = i64, Path, description = "Identifiant de l'entonnoir"), doc::PeriodParams, doc::FilterParams),
    responses(
        (status = 200, description = "Passages d'étape en étape sur la période.", body = doc::FunnelReport),
        (status = 400, description = "Période ou filtre invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn funnel_report(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, funnel_id)): Path<(i64, i64)>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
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
    let tx = report_transaction(&mut client).await?;
    let mut report = run_funnel(&*tx, project_id, &query, &steps).await?;
    tx.commit().await?;
    report["id"] = json!(funnel_id);
    report["name"] = json!(row.get::<_, String>(0));
    Ok(Json(report))
}

/// Étapes à essayer sans les enregistrer.
#[derive(Deserialize, ToSchema)]
#[schema(as = FunnelPreview)]
pub struct Preview {
    steps: Vec<StepDef>,
}

/// `POST funnels/preview` : calcule des étapes sans les enregistrer, pour essayer avant de garder.
#[utoipa::path(
    post,
    path = "/projects/{project_id}/funnels/preview",
    operation_id = "product_preview_funnel",
    tag = "analyse produit",
    summary = "Essayer un entonnoir",
    description = "Calcule des étapes sur la période sans les enregistrer. Lecture seule : la portée \
                   `read` suffit.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), doc::PeriodParams, doc::FilterParams),
    request_body = Preview,
    responses(
        (status = 200, description = "Passages d'étape en étape sur la période.", body = doc::FunnelReport),
        (status = 400, description = "Période, filtre ou étapes invalides (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn preview_funnel(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
    super::JsonBody(body): super::JsonBody<Preview>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ReadAnalytics, Resource::None).await?;
    let steps = funnel::sanitize(body.steps).map_err(AppError::BadRequest)?;
    let tx = report_transaction(&mut client).await?;
    let report = run_funnel(&*tx, project_id, &query, &steps).await?;
    tx.commit().await?;
    Ok(Json(report))
}

/// `GET paths` : parcours de pages les plus fréquents. Paramètres : `depth` (2 à 8),
/// `max_nodes` (2 à 15), `start` (chemin de la page de départ).
#[utoipa::path(
    get,
    path = "/projects/{project_id}/paths",
    operation_id = "product_paths",
    tag = "analyse produit",
    summary = "Parcours de pages",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        doc::PeriodParams,
        ("depth" = Option<i64>, Query, description = "Pages suivies par parcours, de 2 à 8 (5 par défaut)."),
        ("max_nodes" = Option<i64>, Query, description = "Pages distinctes par étape, de 2 à 15 (6 par défaut). \
            Sans effet sur un site mesuré sans bandeau : toujours 6."),
        ("start" = Option<String>, Query, description = "Chemin de la page de départ."),
        doc::FilterParams,
    ),
    responses(
        (status = 200, description = "Pages et passages de l'une à l'autre, étape par étape.", body = doc::PathsReport),
        (status = 400, description = "Période ou filtre invalide (`bad_request`).", body = ErrorBody),
        (status = 503, description = "Trop de pages différentes (`too_heavy`), ou serveur occupé (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn paths(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, AppError> {
    let period = parse_period(&query)?;
    let mut client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ReadAnalytics, Resource::None).await?;
    let tx = report_transaction(&mut client).await?;
    let scope = project_scope(&*tx, project_id).await?;
    let filters = scope.filters(&query)?;
    let range = period.range(&scope)?;
    let number = |key: &str, default: usize, most: usize| {
        query.get(key).and_then(|v| v.parse().ok()).unwrap_or(default).clamp(2, most)
    };
    // Sans bandeau, le nombre de pages nommées ne se choisit pas : en nommer une de plus dirait qui passait
    // par elle parmi les « autres pages ».
    let nodes = NODES as usize;
    let rules = Rules {
        depth: number("depth", 5, 8),
        nodes: if scope.exempt { nodes } else { number("max_nodes", nodes, 15) },
        start: query.get("start").filter(|start| !start.is_empty()).cloned().map(Stage::Page),
        literal: true,
        exempt: scope.exempt,
        ..Rules::default()
    };
    let walk = walks::pages(&*tx, &scope, &range, &filters, rules).await?;
    let sessions = visits(&*tx, &scope, &range, &filters).await?;
    tx.commit().await?;
    let result = PathsResult::new(walk, sessions.unsigned_abs());
    let mut result = serde_json::to_value(result).expect("parcours sérialisables");
    result["rounded"] = json!(scope.exempt);
    result["from"] = json!(period.from);
    result["to"] = json!(period.to);
    Ok(Json(result))
}
