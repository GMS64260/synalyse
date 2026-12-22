//! Notes datées (`docs/analyses.md`) : ce qui s'est passé ce jour-là, écrit sous les graphiques du site ou d'une
//! seule de ses analyses.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::{GenericClient, Row};
use utoipa::ToSchema;

use super::cursor::{self, Cursor, List};
use super::doc;
use crate::{
    AppState, audit,
    auth::Principal,
    authz::{self, Access, On, Permission, Resource},
    error::{AppError, ErrorBody},
    share,
};

const COLUMNS: &str = "a.id, a.insight_id, a.at, a.whole_day, a.text, u.name, a.created_at, a.updated_at";
const FROM: &str = "FROM annotations a LEFT JOIN users u ON u.id = a.created_by";
const MAX_TEXT_CHARS: usize = 400;

/// Note datée.
#[derive(Serialize, ToSchema)]
pub struct Annotation {
    id: i64,
    /// Analyse sur laquelle elle se montre ; null : sur tous les graphiques du site.
    insight_id: Option<i64>,
    /// `AAAA-MM-JJ` pour un jour entier, `AAAA-MM-JJTHH:MM` pour un instant, à l'heure du site.
    at: String,
    text: String,
    /// Nom de qui l'a écrite ; null si un jeton l'a fait, si son compte n'existe plus, ou si l'appelant est un jeton.
    created_by: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// Page de notes, de la date la plus récente à la plus ancienne.
#[derive(Serialize, ToSchema)]
pub struct AnnotationList {
    annotations: Vec<Annotation>,
    /// Curseur de la page suivante ; null à la dernière.
    next_cursor: Option<String>,
}

/// Note à écrire, ou à remettre en entier à la place d'une autre.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AnnotationText {
    /// `AAAA-MM-JJ` pour un jour entier, `AAAA-MM-JJTHH:MM` pour un instant, à l'heure du site.
    at: String,
    /// 400 caractères au plus.
    text: String,
    /// Analyse du même site ; absente ou null : la note se montre sur tous ses graphiques.
    insight_id: Option<i64>,
}

/// Note prête à être écrite.
struct Note {
    at: NaiveDateTime,
    whole_day: bool,
    text: String,
    insight: Option<i64>,
}

fn moment(text: &str) -> Option<(NaiveDateTime, bool)> {
    let (at, whole_day) = match text.parse::<NaiveDate>() {
        Ok(day) => (day.and_time(NaiveTime::MIN), true),
        Err(_) => (NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M").ok()?, false),
    };
    (2000..=2100).contains(&at.year()).then_some((at, whole_day))
}

pub(super) fn written(at: NaiveDateTime, whole_day: bool) -> String {
    at.format(if whole_day { "%Y-%m-%d" } else { "%Y-%m-%dT%H:%M" }).to_string()
}

/// Texte de la note : ses lignes restent des lignes.
fn plain(text: &str) -> String {
    let kept = text.trim().chars().filter(|c| *c == '\n' || !c.is_control());
    kept.take(MAX_TEXT_CHARS).collect::<String>().trim_end().to_string()
}

impl AnnotationText {
    async fn checked(self, client: &impl GenericClient, project: i64) -> Result<Note, AppError> {
        let (at, whole_day) = moment(self.at.trim())
            .ok_or_else(|| AppError::bad("Date attendue au format AAAA-MM-JJ, ou AAAA-MM-JJTHH:MM."))?;
        let text = plain(&self.text);
        if text.is_empty() {
            return Err(AppError::bad("Écrivez la note."));
        }
        if let Some(insight) = self.insight_id {
            let known = "SELECT 1 FROM insights WHERE id = $1 AND project_id = $2 AND deleted_at IS NULL FOR SHARE";
            if client.query_opt(known, &[&insight, &project]).await?.is_none() {
                return Err(AppError::bad("Cette analyse n'existe pas, ou plus, sur ce site."));
            }
        }
        Ok(Note { at, whole_day, text, insight: self.insight_id })
    }
}

fn annotation(principal: &Principal, row: &Row) -> Annotation {
    let member = matches!(principal, Principal::User { .. });
    Annotation {
        id: row.get(0),
        insight_id: row.get(1),
        at: written(row.get(2), row.get(3)),
        text: row.get(4),
        created_by: row.get::<_, Option<String>>(5).filter(|_| member),
        created_at: row.get(6),
        updated_at: row.get(7),
    }
}

/// Ce que le journal garde d'une note : sa date et son analyse. Son texte n'y va pas : supprimée, elle doit l'être.
fn traced(note: &Annotation) -> Value {
    json!({ "date": note.at, "insight": note.insight_id })
}

/// Retient l'écriture d'une note que montre un lien de partage. `insight` : la seule analyse où elle se lit.
async fn kept(
    client: &impl GenericClient,
    principal: &Principal,
    access: &Access,
    insight: Option<i64>,
) -> Result<(), AppError> {
    let project = access.project_id.ok_or(AppError::NotFound)?;
    if share::tells(client, project, insight).await? { share::retain(client, principal, access).await } else { Ok(()) }
}

async fn read(
    client: &impl GenericClient,
    principal: &Principal,
    project: i64,
    id: i64,
) -> Result<Annotation, AppError> {
    let text = format!("SELECT {COLUMNS} {FROM} WHERE a.project_id = $1 AND a.id = $2 FOR UPDATE OF a");
    let row = client.query_opt(&text, &[&project, &id]).await?.ok_or(AppError::NotFound)?;
    Ok(annotation(principal, &row))
}

fn day(params: &HashMap<String, String>, key: &str) -> Result<Option<NaiveDateTime>, AppError> {
    let Some(text) = params.get(key) else { return Ok(None) };
    let day = text.parse::<NaiveDate>().ok().filter(|day| (1900..=9998).contains(&day.year()));
    let day = day.ok_or_else(|| AppError::bad(format!("« {key} » attendu au format AAAA-MM-JJ.")))?;
    Ok(Some(day.and_time(NaiveTime::MIN)))
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/annotations",
    operation_id = "annotations_list",
    tag = "notes",
    summary = "Lister les notes",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("from" = Option<String>, Query, description = "Premier jour (`AAAA-MM-JJ`), à l'heure du site."),
        ("to" = Option<String>, Query, description = "Dernier jour, compris."),
        ("insight" = Option<i64>, Query, description = "Celles que montre cette analyse : les siennes et celles du site."),
        ("limit" = Option<i64>, Query, description = "Notes par page, de 1 à 500 (100 par défaut)."),
        ("cursor" = Option<String>, Query, description = "`next_cursor` de la page précédente."),
    ),
    responses(
        (status = 200, description = "Notes, de la date la plus récente à la plus ancienne.", body = AnnotationList),
        (status = 400, description = "Date ou curseur invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<AnnotationList>, AppError> {
    let limit = cursor::limit(params.get("limit").and_then(|limit| limit.parse().ok()), 100, 500);
    let after = match Cursor::decode(List::Annotations, params.get("cursor").map(String::as_str))? {
        Some(cursor) => Some((cursor.at.naive_utc(), cursor.int_id()?)),
        None => None,
    };
    let (from, to) = (day(&params, "from")?, day(&params, "to")?);
    let insight = match params.get("insight") {
        Some(text) => Some(text.parse::<i64>().map_err(|_| AppError::bad("« insight » attend un identifiant."))?),
        None => None,
    };
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    let mut rows = client
        .query(
            &format!(
                "SELECT {COLUMNS} {FROM}
                  WHERE a.project_id = $1
                    AND ($2::timestamp IS NULL OR a.at >= $2)
                    AND ($3::timestamp IS NULL OR a.at < $3 + interval '1 day')
                    AND ($4::bigint IS NULL OR a.insight_id IS NULL OR a.insight_id = $4)
                    AND ($5::timestamp IS NULL OR (a.at, a.id) < ($5, $6))
                  ORDER BY a.at DESC, a.id DESC LIMIT $7"
            ),
            &[&project, &from, &to, &insight, &after.map(|(at, _)| at), &after.map(|(_, id)| id), &(limit + 1)],
        )
        .await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let next_cursor = rows
        .last()
        .filter(|_| more)
        .map(|row| Cursor::encode(List::Annotations, row.get::<_, NaiveDateTime>(2).and_utc(), row.get::<_, i64>(0)));
    let annotations = rows.iter().map(|row| annotation(&principal, row)).collect();
    Ok(Json(AnnotationList { annotations, next_cursor }))
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/annotations",
    operation_id = "annotations_create",
    tag = "notes",
    summary = "Écrire une note",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    request_body = AnnotationText,
    responses(
        (status = 200, description = "La note.", body = Annotation),
        (status = 400, description = "Date invalide, texte vide ou analyse absente (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    super::JsonBody(body): super::JsonBody<AnnotationText>,
) -> Result<Json<Annotation>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::None)
            .await?;
    let tx = client.transaction().await?;
    let note = body.checked(&*tx, project).await?;
    kept(&*tx, &principal, &access, note.insight).await?;
    let author = access.user_id();
    let id: i64 = tx
        .query_one(
            "INSERT INTO annotations (project_id, insight_id, at, whole_day, text, created_by)
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
            &[&project, &note.insight, &note.at, &note.whole_day, &note.text, &author],
        )
        .await?
        .get(0);
    let note = read(&*tx, &principal, project, id).await?;
    audit::record(&*tx, access.audit("annotation.create").target("annotation", id).after(traced(&note))).await?;
    tx.commit().await?;
    Ok(Json(note))
}

#[utoipa::path(
    put,
    path = "/projects/{project_id}/annotations/{annotation_id}",
    operation_id = "annotations_update",
    tag = "notes",
    summary = "Modifier une note",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("annotation_id" = i64, Path, description = "Identifiant de la note"),
    ),
    request_body = AnnotationText,
    responses(
        (status = 200, description = "La note modifiée.", body = Annotation),
        (status = 400, description = "Date invalide, texte vide ou analyse absente (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
    super::JsonBody(body): super::JsonBody<AnnotationText>,
) -> Result<Json<Annotation>, AppError> {
    let mut client = state.pool.get().await?;
    let on = On::Project(project);
    let access =
        authz::check(&**client, &principal, on, Permission::ManageDefinitions, Resource::Annotation(id)).await?;
    let tx = client.transaction().await?;
    let before = read(&*tx, &principal, project, id).await?;
    let note = body.checked(&*tx, project).await?;
    kept(&*tx, &principal, &access, before.insight_id).await?;
    kept(&*tx, &principal, &access, note.insight).await?;
    tx.execute(
        "UPDATE annotations SET insight_id = $2, at = $3, whole_day = $4, text = $5, updated_at = now() WHERE id = $1",
        &[&id, &note.insight, &note.at, &note.whole_day, &note.text],
    )
    .await?;
    let note = read(&*tx, &principal, project, id).await?;
    let (old, mut new) = (traced(&before), traced(&note));
    if before.text != note.text {
        new["content"] = json!({ "changed": true });
    }
    // Une note renvoyée telle quelle n'écrit rien au journal.
    if old != new {
        audit::record(&*tx, access.audit("annotation.update").target("annotation", id).changes(&old, &new)).await?;
    }
    tx.commit().await?;
    Ok(Json(note))
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/annotations/{annotation_id}",
    operation_id = "annotations_delete",
    tag = "notes",
    summary = "Supprimer une note",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("annotation_id" = i64, Path, description = "Identifiant de la note"),
    ),
    responses((status = 200, description = "Note supprimée, texte compris.", body = doc::Deleted)),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn delete(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let on = On::Project(project);
    let access =
        authz::check(&**client, &principal, on, Permission::ManageDefinitions, Resource::Annotation(id)).await?;
    let tx = client.transaction().await?;
    let note = read(&*tx, &principal, project, id).await?;
    kept(&*tx, &principal, &access, note.insight_id).await?;
    tx.execute("DELETE FROM annotations WHERE id = $1", &[&id]).await?;
    audit::record(&*tx, access.audit("annotation.delete").target("annotation", id).before(traced(&note))).await?;
    tx.commit().await?;
    Ok(Json(json!({ "deleted": id })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_keeps_its_lines() {
        assert_eq!(plain("  Un\r\ndeux\0\n "), "Un\ndeux");
        assert_eq!(plain(&"é".repeat(900)).chars().count(), 400);
    }

    #[test]
    fn a_date_is_a_day_or_a_minute() {
        let read = |text: &str| moment(text).map(|(at, whole)| written(at, whole));
        assert_eq!(read("2026-12-22").as_deref(), Some("2026-12-22"));
        assert_eq!(read("2026-12-22T09:30").as_deref(), Some("2026-12-22T09:30"));
        for bad in ["", "hier", "2026-13-01", "2026-12-22T25:00", "2026-12-22T09:30:15Z", "0001-01-01", "9999-12-31"] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }
}
