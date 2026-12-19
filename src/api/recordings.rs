//! Enregistrements de session : liste, résumé, lecture des événements, suppression.

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_postgres::Row;
use utoipa::IntoParams;

use super::cursor::{self, Cursor, List};
use super::doc;
use crate::AppState;
use crate::audit;
use crate::auth::Principal;
use crate::authz::{self, Access, On, Permission, Resource};
use crate::error::{AppError, ErrorBody};
use crate::recording;

const COLUMNS: &str = "id, started_at, last_at, active_ms, events, bytes, clicks, pages, entry_host, entry_path, \
                       device, browser, os, view_w, view_h, actor_id";

fn recording_json(row: &Row) -> Value {
    let started: DateTime<Utc> = row.get(1);
    let last: DateTime<Utc> = row.get(2);
    json!({
        "id": row.get::<_, String>(0),
        "started_at": started,
        "last_at": last,
        "duration_ms": (last - started).num_milliseconds().max(0),
        "active_ms": row.get::<_, i64>(3),
        "events": row.get::<_, i32>(4),
        "bytes": row.get::<_, i64>(5),
        "clicks": row.get::<_, i32>(6),
        "pages": row.get::<_, i32>(7),
        "entry_host": row.get::<_, String>(8),
        "entry_path": row.get::<_, String>(9),
        "device": row.get::<_, i16>(10),
        "browser": row.get::<_, String>(11),
        "os": row.get::<_, String>(12),
        "view_w": row.get::<_, Option<i32>>(13),
        "view_h": row.get::<_, Option<i32>>(14),
        // Identifiant interne du visiteur, en texte : il dépasse la précision des nombres JavaScript.
        "visitor": row.get::<_, i64>(15).to_string(),
    })
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Enregistrements par page, de 1 à 200 (50 par défaut).
    #[serde(default)]
    limit: Option<i64>,
    /// Curseur rendu par la page précédente (`next_cursor`) ; absent pour la première.
    #[serde(default)]
    cursor: Option<String>,
    /// Durée active minimale, en secondes.
    #[serde(default)]
    min_active: Option<i64>,
    /// Enregistrements d'un seul visiteur (identifiant interne, en texte).
    #[serde(default)]
    visitor: Option<String>,
}

/// Enregistrements du projet, du plus récent au plus ancien, par pages.
#[utoipa::path(
    get,
    path = "/projects/{project_id}/recordings",
    operation_id = "recordings_list",
    tag = "enregistrements",
    summary = "Lister les enregistrements",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ListQuery),
    responses(
        (status = 200, description = "Une page d'enregistrements et l'occupation du projet.", body = doc::RecordingList),
        (status = 400, description = "Curseur ou visiteur illisible (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ViewRecordings, Resource::None).await?;
    let limit = cursor::limit(query.limit, 50, 200);
    let after = Cursor::decode(List::Recordings, query.cursor.as_deref())?;
    if after.as_ref().is_some_and(|c| !recording::valid_id(&c.id)) {
        return Err(AppError::bad("Curseur invalide : reprenez la valeur de next_cursor telle quelle."));
    }
    let (after_at, after_id) = after.map(|c| (c.at, c.id)).unzip();
    let min_active_ms = query.min_active.unwrap_or(0).clamp(0, 86_400) * 1000;
    let visitor = match query.visitor.as_deref() {
        Some(v) => Some(v.parse::<i64>().map_err(|_| AppError::bad("Visiteur invalide."))?),
        None => None,
    };
    let rows = client
        .query(
            &format!(
                "SELECT {COLUMNS} FROM recordings
                  WHERE project_id = $1 AND active_ms >= $3 AND ($5::bigint IS NULL OR actor_id = $5)
                    AND ($2::timestamptz IS NULL OR (started_at <= $2 AND (started_at < $2 OR id > $6::text)))
                  ORDER BY started_at DESC, id LIMIT $4"
            ),
            &[&project_id, &after_at, &min_active_ms, &(limit + 1), &visitor, &after_id],
        )
        .await?;
    // Totaux sur la première page seulement, comme pour les personnes.
    let totals = match after_at {
        None => Some(
            client
                .query_one(
                    "SELECT count(*)::bigint, COALESCE(SUM(bytes), 0)::bigint FROM recordings WHERE project_id = $1",
                    &[&project_id],
                )
                .await?,
        ),
        Some(_) => None,
    };
    let shown = &rows[..rows.len().min(limit as usize)];
    let next = shown
        .last()
        .filter(|_| rows.len() as i64 > limit)
        .map(|r| Cursor::encode(List::Recordings, r.get::<_, DateTime<Utc>>(1), r.get::<_, String>(0)));
    let page: Vec<Value> = shown.iter().map(recording_json).collect();
    Ok(Json(json!({
        "recordings": page,
        "next_cursor": next,
        "total": totals.as_ref().map(|t| t.get::<_, i64>(0)),
        "stored_bytes": totals.as_ref().map(|t| t.get::<_, i64>(1)),
    })))
}

async fn find(
    state: &AppState,
    principal: &Principal,
    project_id: i64,
    id: &str,
    permission: Permission,
) -> Result<(deadpool_postgres::Client, Row, Access), AppError> {
    if !recording::valid_id(id) {
        return Err(AppError::NotFound);
    }
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, principal, On::Project(project_id), permission, Resource::Recording(id)).await?;
    let row = client
        .query_opt(&format!("SELECT {COLUMNS} FROM recordings WHERE project_id = $1 AND id = $2"), &[&project_id, &id])
        .await?
        .ok_or(AppError::NotFound)?;
    Ok((client, row, access))
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/recordings/{recording_id}",
    operation_id = "recordings_get",
    tag = "enregistrements",
    summary = "Lire un enregistrement",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("recording_id" = String, Path, description = "Identifiant de l'enregistrement")),
    responses((status = 200, description = "Résumé de l'enregistrement.", body = doc::Recording)),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, id)): Path<(i64, String)>,
) -> Result<Json<Value>, AppError> {
    let (_, row, _) = find(&state, &principal, project_id, &id, Permission::ViewRecordings).await?;
    Ok(Json(recording_json(&row)))
}

/// Événements de l'enregistrement : une ligne par morceau reçu, chaque ligne est un tableau JSON.
#[utoipa::path(
    get,
    path = "/projects/{project_id}/recordings/{recording_id}/events",
    operation_id = "recordings_events",
    tag = "enregistrements",
    summary = "Rejouer un enregistrement",
    description = "Événements de l'enregistrement en NDJSON : une ligne par morceau reçu, chaque ligne \
                   est un tableau JSON d'événements rrweb. Un dernier morceau abîmé termine le flux.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("recording_id" = String, Path, description = "Identifiant de l'enregistrement")),
    responses((status = 200, description = "Flux NDJSON des événements.", content_type = "application/x-ndjson",
               body = String)),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn events(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, id)): Path<(i64, String)>,
) -> Result<Response, AppError> {
    drop(find(&state, &principal, project_id, &id, Permission::ViewRecordings).await?);
    let path = recording::file_path(&state.config.data_dir, project_id, &id);
    if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return Err(AppError::NotFound);
    }
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(8);
    tokio::task::spawn_blocking(move || {
        let result = recording::read_recording(&path, |block| tx.blocking_send(Ok(Bytes::from(block))).is_ok());
        // Un dernier bloc en cours d'écriture ou abîmé termine le flux sans le faire échouer :
        // ce qui a été lu avant reste rejouable.
        if let Err(e) = result {
            tracing::warn!(erreur = %e, "lecture d'un enregistrement interrompue");
        }
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|item| (item, rx)) });
    let mut response = Body::from_stream(stream).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/x-ndjson; charset=utf-8"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    Ok(response)
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/recordings/{recording_id}",
    operation_id = "recordings_delete",
    tag = "enregistrements",
    summary = "Supprimer un enregistrement",
    params(("project_id" = i64, Path, description = "Identifiant du projet"),
           ("recording_id" = String, Path, description = "Identifiant de l'enregistrement")),
    responses((status = 200, description = "Enregistrement supprimé.", body = doc::RecordingDeleted)),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn delete(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, id)): Path<(i64, String)>,
) -> Result<Json<Value>, AppError> {
    let (mut client, _, access) = find(&state, &principal, project_id, &id, Permission::DeleteRecordings).await?;
    let tx = client.transaction().await?;
    // Supprimé ici, ou rien : deux suppressions simultanées, ou la purge passée entre-temps,
    // n'écrivent pas deux fois au journal.
    let row = tx
        .query_opt(
            &format!("DELETE FROM recordings WHERE project_id = $1 AND id = $2 RETURNING {COLUMNS}"),
            &[&project_id, &id],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    // Ce que l'enregistrement était, sans la personne : début, durée, taille.
    let recording = recording_json(&row);
    let entry = access.audit("recording.delete").target("recording", &id).before(json!({
        "started_at": recording["started_at"],
        "duration_ms": recording["duration_ms"],
        "bytes": recording["bytes"],
    }));
    audit::record(&*tx, entry).await?;
    tx.commit().await?;
    state.usage.forget(project_id);
    let dir = state.config.data_dir.clone();
    tokio::task::spawn_blocking(move || recording::delete_file(&dir, project_id, &id)).await.ok();
    Ok(Json(json!({ "deleted": true })))
}
