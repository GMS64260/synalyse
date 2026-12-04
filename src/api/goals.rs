//! Objectifs fondés sur une page, un événement ou un identifiant d’objectif Matomo.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::Row;

use super::stats::{Sql, parse_period, session_where};
use crate::{
    AppState,
    auth::{self, Need, Principal},
    error::AppError,
    ingest::clip,
};

const COLUMNS: &str = "id, name, kind, value";

#[derive(Serialize)]
struct Goal {
    id: i64,
    #[serde(flatten)]
    rule: Rule,
}

#[derive(Deserialize, Serialize)]
pub struct Rule {
    name: String,
    kind: String,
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
}

impl From<&Row> for Goal {
    fn from(row: &Row) -> Self {
        Self { id: row.get(0), rule: Rule { name: row.get(1), kind: row.get(2), value: row.get(3) } }
    }
}

pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_project(&client, &principal, project, Need::Read).await?;
    let rows = client
        .query(
            &format!("SELECT {COLUMNS} FROM goals WHERE project_id = $1 AND deleted_at IS NULL ORDER BY name, id"),
            &[&project],
        )
        .await?;
    Ok(Json(json!({"goals": rows.iter().map(Goal::from).collect::<Vec<_>>()})))
}

pub async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Json(rule): Json<Rule>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_project(&client, &principal, project, Need::Write).await?;
    let Rule { name, kind, value } = rule.clean()?;
    let row = client
        .query_one(
            &format!("INSERT INTO goals (project_id, name, kind, value) VALUES ($1, $2, $3, $4) RETURNING {COLUMNS}"),
            &[&project, &name, &kind, &value],
        )
        .await?;
    Ok(Json(json!(Goal::from(&row))))
}

pub async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
    Json(rule): Json<Rule>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_project(&client, &principal, project, Need::Write).await?;
    let Rule { name, kind, value } = rule.clean()?;
    let row = client
        .query_opt(
            &format!(
                "UPDATE goals SET name = $3, kind = $4, value = $5
                  WHERE project_id = $1 AND id = $2 AND deleted_at IS NULL RETURNING {COLUMNS}"
            ),
            &[&project, &id, &name, &kind, &value],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(Json(json!(Goal::from(&row))))
}

pub async fn delete(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_project(&client, &principal, project, Need::Write).await?;
    let n = client
        .execute(
            "UPDATE goals SET deleted_at = now() WHERE project_id = $1 AND id = $2 AND deleted_at IS NULL",
            &[&project, &id],
        )
        .await?;
    if n == 0 {
        return Err(AppError::NotFound);
    }
    Ok(Json(json!({"deleted": id})))
}

pub async fn report(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_project(&client, &principal, project, Need::Read).await?;
    let period = parse_period(&query)?;
    let mut sql = Sql::new();
    let filter = session_where(&mut sql, project, &period, &query)?;
    let project = sql.bind(project);
    let lower = sql.bind(period.lower);
    let upper = sql.bind(period.upper + chrono::Duration::days(1));
    sql.text = format!(
        "WITH selected AS (SELECT {COLUMNS} FROM goals WHERE project_id = {project} AND deleted_at IS NULL),
              visits AS (SELECT s.id FROM sessions s WHERE {filter}),
              conversions AS (
                  SELECT g.id, COUNT(*) AS hits, COUNT(DISTINCT e.session_id) AS converted
                  FROM events e JOIN visits v ON v.id = e.session_id
                  JOIN selected g ON CASE g.kind
                      WHEN 'page' THEN e.kind = 0 AND e.path = g.value
                      WHEN 'page_prefix' THEN e.kind = 0 AND starts_with(e.path, g.value)
                      WHEN 'event' THEN e.kind = 1 AND e.name = g.value
                      WHEN 'matomo' THEN e.kind = 1 AND e.name = 'matomo_goal' AND e.props->>'goal_id' = g.value
                  END
                  WHERE e.project_id = {project} AND e.ts >= {lower} AND e.ts < {upper}
                  GROUP BY g.id)
         SELECT g.id, g.name, g.kind, g.value, COALESCE(c.hits, 0), COALESCE(c.converted, 0),
                (SELECT COUNT(*) FROM visits)
         FROM selected g LEFT JOIN conversions c ON c.id = g.id ORDER BY g.name, g.id"
    );
    let rows = client.query(&sql.text, &sql.refs()).await?;
    let goals: Vec<Value> = rows
        .iter()
        .map(|row| {
            let mut value = json!(Goal::from(row));
            let converted: i64 = row.get(5);
            let sessions: i64 = row.get(6);
            value["hits"] = json!(row.get::<_, i64>(4));
            value["converted_sessions"] = json!(converted);
            value["sessions"] = json!(sessions);
            value["rate"] = json!(if sessions > 0 { converted as f64 / sessions as f64 } else { 0.0 });
            value
        })
        .collect();
    Ok(Json(json!({"from": period.from, "to": period.to, "goals": goals})))
}
