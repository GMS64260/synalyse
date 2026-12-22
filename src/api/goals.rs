//! Objectifs fondés sur une page, un événement ou un identifiant d’objectif Matomo.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::Row;
use utoipa::ToSchema;

use super::doc;
use super::stats::{parse_period, project_scope, report_transaction};
use crate::{
    AppState, audit,
    auth::Principal,
    authz::{self, On, Permission, Resource},
    error::{AppError, ErrorBody},
    exempt,
    ingest::clip,
    share,
    store::{QueryContext, pg::goals},
};

const COLUMNS: &str = "id, name, kind, value";

#[derive(Serialize)]
struct Goal {
    id: i64,
    #[serde(flatten)]
    rule: Rule,
}

/// Règle d'un objectif.
#[derive(Deserialize, Serialize, ToSchema)]
#[schema(as = GoalRule)]
pub struct Rule {
    /// Nom (100 caractères au plus).
    name: String,
    /// `page` (chemin exact), `page_prefix` (début du chemin), `event` (nom d'événement) ou
    /// `matomo` (identifiant d'objectif Matomo). `page_prefix` est refusé (`403`) sur un site mesuré
    /// sans bandeau.
    kind: String,
    /// Chemin commençant par `/` sans paramètre, nom d'événement, ou entier positif.
    value: String,
}

impl Rule {
    fn clean(self) -> Result<Self, AppError> {
        let name = clip(&self.name, 100);
        if name.is_empty() {
            return Err(AppError::bad("Donnez un nom à l’objectif."));
        }
        let value = self.value.trim();
        let value = match self.kind.as_str() {
            "page" | "page_prefix" if value.starts_with('/') && !value.contains(['?', '#']) => clip(value, 1024),
            // Une page vue n'est pas un événement : l'objectif « page » sert à cela.
            "event" if value == crate::store::PAGEVIEW => {
                return Err(AppError::bad("Pour compter des pages vues, choisissez un objectif de type page."));
            }
            "event" if !value.is_empty() => clip(value, 100),
            "matomo" => value
                .parse::<i32>()
                .ok()
                .filter(|id| *id > 0)
                .map(|id| id.to_string())
                .ok_or_else(|| AppError::bad("L’identifiant d’objectif Matomo doit être un entier positif."))?,
            _ => {
                return Err(AppError::bad(
                    "Renseignez un nom d’événement ou un chemin de page commençant par /, sans paramètre.",
                ));
            }
        };
        if value.is_empty() {
            return Err(AppError::bad("La règle de l’objectif ne peut pas être vide."));
        }
        Ok(Self { name, kind: self.kind, value })
    }

    /// En mode sans bandeau, un objectif vise une page précise : essayer des débuts de chemin l'un après
    /// l'autre donnerait l'adresse d'une page que les listes taisent.
    fn precise(&self, scope: &QueryContext) -> Result<(), AppError> {
        if scope.exempt && self.kind == "page_prefix" {
            return Err(exempt::closed("un objectif y vise une page précise, pas un début de chemin."));
        }
        Ok(())
    }
}

impl From<&Row> for Goal {
    fn from(row: &Row) -> Self {
        Self { id: row.get(0), rule: Rule { name: row.get(1), kind: row.get(2), value: row.get(3) } }
    }
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/goals",
    operation_id = "goals_list",
    tag = "objectifs",
    summary = "Lister les objectifs",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    responses((status = 200, description = "Objectifs du projet, par nom.", body = doc::GoalList)),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    let rows = client
        .query(
            &format!("SELECT {COLUMNS} FROM goals WHERE project_id = $1 AND deleted_at IS NULL ORDER BY name, id"),
            &[&project],
        )
        .await?;
    Ok(Json(json!({"goals": rows.iter().map(Goal::from).collect::<Vec<_>>()})))
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/goals",
    operation_id = "goals_create",
    tag = "objectifs",
    summary = "Créer un objectif",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    request_body = Rule,
    responses(
        (status = 200, description = "L'objectif créé.", body = doc::Goal),
        (status = 400, description = "Règle invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    super::JsonBody(rule): super::JsonBody<Rule>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::None)
            .await?;
    let rule = rule.clean()?;
    let tx = client.transaction().await?;
    rule.precise(&project_scope(&*tx, project).await?)?;
    let Rule { name, kind, value } = rule;
    let row = tx
        .query_one(
            &format!("INSERT INTO goals (project_id, name, kind, value) VALUES ($1, $2, $3, $4) RETURNING {COLUMNS}"),
            &[&project, &name, &kind, &value],
        )
        .await?;
    let goal = json!(Goal::from(&row));
    audit::record(&*tx, access.audit("goal.create").target("goal", row.get::<_, i64>(0)).after(goal.clone())).await?;
    tx.commit().await?;
    Ok(Json(goal))
}

#[utoipa::path(
    put,
    path = "/projects/{project_id}/goals/{goal_id}",
    operation_id = "goals_update",
    tag = "objectifs",
    summary = "Modifier un objectif",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("goal_id" = i64, Path, description = "Identifiant de l'objectif")),
    request_body = Rule,
    responses(
        (status = 200, description = "L'objectif modifié.", body = doc::Goal),
        (status = 400, description = "Règle invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
    super::JsonBody(rule): super::JsonBody<Rule>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::Goal(id))
            .await?;
    let rule = rule.clean()?;
    let tx = client.transaction().await?;
    rule.precise(&project_scope(&*tx, project).await?)?;
    let Rule { name, kind, value } = rule;
    let before = tx
        .query_opt(
            &format!("SELECT {COLUMNS} FROM goals WHERE project_id = $1 AND id = $2 AND deleted_at IS NULL FOR UPDATE"),
            &[&project, &id],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let row = tx
        .query_opt(
            &format!(
                "UPDATE goals SET name = $3, kind = $4, value = $5
                  WHERE project_id = $1 AND id = $2 AND deleted_at IS NULL RETURNING {COLUMNS}"
            ),
            &[&project, &id, &name, &kind, &value],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let goal = json!(Goal::from(&row));
    let before = json!(Goal::from(&before));
    // Un enregistrement sans changement n'écrit rien au journal.
    if before != goal {
        if share::counts(&*tx, project, id).await? {
            share::retain(&*tx, &principal, &access).await?;
        }
        audit::record(&*tx, access.audit("goal.update").target("goal", id).changes(&before, &goal)).await?;
    }
    tx.commit().await?;
    Ok(Json(goal))
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/goals/{goal_id}",
    operation_id = "goals_delete",
    tag = "objectifs",
    summary = "Supprimer un objectif",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("goal_id" = i64, Path, description = "Identifiant de l'objectif")),
    responses((status = 200, description = "Objectif supprimé.", body = doc::Deleted)),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn delete(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::Goal(id))
            .await?;
    let tx = client.transaction().await?;
    if share::counts(&*tx, project, id).await? {
        share::retain(&*tx, &principal, &access).await?;
    }
    let row = tx
        .query_opt(
            &format!(
                "UPDATE goals SET deleted_at = now() WHERE project_id = $1 AND id = $2 AND deleted_at IS NULL
                 RETURNING {COLUMNS}"
            ),
            &[&project, &id],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    audit::record(&*tx, access.audit("goal.delete").target("goal", id).before(json!(Goal::from(&row)))).await?;
    tx.commit().await?;
    Ok(Json(json!({"deleted": id})))
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/goals/report",
    operation_id = "goals_report",
    tag = "objectifs",
    summary = "Conversions des objectifs",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), doc::PeriodParams, doc::FilterParams),
    responses(
        (status = 200, description = "Conversions de chaque objectif sur la période.", body = doc::GoalReport),
        (status = 400, description = "Période ou filtre invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn report(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    let period = parse_period(&query)?;
    let tx = report_transaction(&mut client).await?;
    let scope = project_scope(&*tx, project).await?;
    let filters = scope.filters(&query)?;
    let range = period.range(&scope)?;
    let reports = goals::report(&*tx, &scope, &range, &filters).await?;
    tx.commit().await?;
    let goals: Vec<Value> = reports
        .into_iter()
        .map(|g| {
            let mut value = json!(Goal { id: g.id, rule: Rule { name: g.name, kind: g.kind, value: g.value } });
            value["hits"] = json!(g.hits);
            value["converted_sessions"] = json!(g.converted);
            value["sessions"] = json!(g.sessions);
            value["rate"] = json!(g.rate);
            value
        })
        .collect();
    Ok(Json(json!({"from": period.from, "to": period.to, "rounded": scope.exempt, "goals": goals})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(kind: &str, value: &str) -> Result<Rule, AppError> {
        Rule { name: "Essai".into(), kind: kind.into(), value: value.into() }.clean()
    }

    #[test]
    fn page_views_are_not_event_goals() {
        assert!(rule("event", "$pageview").is_err(), "une page vue n'est pas un événement");
        assert_eq!(rule("event", " Achat ").unwrap().value, "Achat");
        assert!(rule("event", "outlink").is_ok(), "ancien nom du pont Matomo");
        assert!(rule("page", "/merci?x").is_err());
    }
}
