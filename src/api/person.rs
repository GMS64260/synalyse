//! Agir sur une personne : corriger ses propriétés, la réunir à une autre, l'exporter, l'effacer.

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use deadpool_postgres::Pool;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;
use utoipa::ToSchema;

use super::people::{detail, parse_visitor};
use super::{JsonBody, doc};
use crate::AppState;
use crate::auth::Principal;
use crate::authz::{self, On, Permission, Resource};
use crate::error::{AppError, ErrorBody};
use crate::meta::cohorts;
use crate::meta::erasures::{self, Erasure};
use crate::meta::merges;
use crate::meta::persons::{self, Change};
use crate::store::pg::people;
use crate::store::pg::people::ActorSet;
use crate::{audit, ingest};

/// Changement demandé : `set` pose, `set_once` pose ce qui manque, `unset` retire.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PersonChange {
    /// Propriétés posées : du texte, un nombre ou oui/non.
    #[serde(default)]
    #[schema(value_type = Object)]
    set: Map<String, Value>,
    /// Propriétés posées seulement si la fiche n'en a pas.
    #[serde(default)]
    #[schema(value_type = Object)]
    set_once: Map<String, Value>,
    /// Noms des propriétés retirées.
    #[serde(default)]
    unset: Vec<String>,
}

impl PersonChange {
    pub(super) fn checked(self) -> Result<Change, AppError> {
        for (name, value) in self.set.iter().chain(&self.set_once) {
            persons::acceptable(name, value)?;
        }
        let change = Change::new(self.set, self.set_once, self.unset);
        if change.is_empty() { Err(AppError::bad("Aucune propriété à changer.")) } else { Ok(change) }
    }
}

/// Une erreur passagère de la base (fiche qui change au même moment, attente trop longue) se retente.
pub(super) fn busy(error: AppError) -> AppError {
    use tokio_postgres::error::SqlState;
    match &error {
        AppError::Database { state: Some(state), .. }
            if [SqlState::QUERY_CANCELED, SqlState::T_R_SERIALIZATION_FAILURE, SqlState::T_R_DEADLOCK_DETECTED]
                .contains(state) =>
        {
            AppError::Unavailable { message: "Cette fiche change en ce moment : réessayez.".into(), retry_after: 5 }
        }
        _ => error,
    }
}

#[utoipa::path(
    patch,
    path = "/projects/{project_id}/visitors/{visitor_id}",
    operation_id = "person_update",
    tag = "personnes",
    summary = "Corriger les propriétés d'une personne",
    description = "Pose ou retire des propriétés, cent au plus et huit Kio. Le site peut les changer à son tour \
                   (`identify`, `set`). Le journal garde les noms des propriétés changées, jamais leurs valeurs.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("visitor_id" = String, Path, description = "Identifiant interne du visiteur, en texte")),
    request_body = PersonChange,
    responses(
        (status = 200, description = "La fiche après le changement.", body = doc::VisitorDetail),
        (status = 400, description = "Propriété refusée, ou trop de propriétés (`bad_request`).", body = ErrorBody),
        (status = 503, description = "La fiche change au même moment : réessayer (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, visitor)): Path<(i64, String)>,
    JsonBody(body): JsonBody<PersonChange>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let visitor = parse_visitor(&visitor)?;
    let resource = Resource::Visitor(visitor);
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::ManagePeople, resource).await?;
    let change = body.checked()?;
    let tx = client.transaction().await?;
    let changed = persons::change(&tx, project_id, visitor, change).await.map_err(busy)?;
    if !changed.is_empty() {
        let entry = access.audit("person.update").target("visitor", visitor).after(json!({ "properties": changed }));
        audit::record(&*tx, entry).await?;
    }
    tx.commit().await?;
    Ok(Json(detail(&**client, project_id, visitor).await?))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PersonMerge {
    /// Identifiant interne de la personne qui disparaît, en texte.
    visitor: String,
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/visitors/{visitor_id}/merge",
    operation_id = "person_merge",
    tag = "personnes",
    summary = "Réunir deux personnes",
    description = "La personne de l'adresse reste, avec ses propriétés ; elle reçoit les visites, les identifiants et \
                   les enregistrements de l'autre, et les propriétés qu'elle n'avait pas. Sans retour possible. Les \
                   journées déjà archivées ne changent pas.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("visitor_id" = String, Path, description = "Identifiant interne de la personne gardée, en texte")),
    request_body = PersonMerge,
    responses(
        (status = 200, description = "La fiche de la personne gardée.", body = doc::VisitorDetail),
        (status = 400, description = "Deux fois la même personne, ou plus de propriétés, ensemble, qu'une fiche n'en \
                                      garde (`bad_request`).", body = ErrorBody),
        (status = 503, description = "Une des deux change au même moment : réessayer (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn merge(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, visitor)): Path<(i64, String)>,
    JsonBody(body): JsonBody<PersonMerge>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let into = parse_visitor(&visitor)?;
    let resource = Resource::Visitor(into);
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::ManagePeople, resource).await?;
    let from = parse_visitor(&body.visitor)?;
    if from == into {
        return Err(AppError::bad("Choisissez une autre personne : celle-ci est déjà la même."));
    }
    let tx = client.transaction().await?;
    merges::asked(&tx, project_id, from, into).await.map_err(busy)?;
    let entry = access.audit("person.merge").target("visitor", into).after(json!({ "from": from.to_string() }));
    audit::record(&*tx, entry).await?;
    tx.commit().await?;
    Ok(Json(detail(&**client, project_id, into).await?))
}

/// La personne à effacer, par l'un ou l'autre de ses identifiants.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ErasureRequest {
    /// Identifiant interne, en texte, tel que l'API le rend.
    #[serde(default)]
    visitor: Option<String>,
    /// Identifiant d'utilisateur, tel que le site le donne à `identify`.
    #[serde(default)]
    user: Option<String>,
}

fn erasure_json(erasure: &Erasure) -> Value {
    json!({
        "id": erasure.id,
        "asked_at": erasure.asked_at,
        "erased_at": erasure.erased_at,
        "events": erasure.events,
        "sessions": erasure.sessions,
        "recordings": erasure.recordings,
    })
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/erasures",
    operation_id = "person_erase",
    tag = "personnes",
    summary = "Effacer une personne",
    description = "Sa fiche, ses propriétés et ses identifiants disparaissent aussitôt ; ses visites, ses événements et \
                   ses enregistrements dans les minutes qui suivent, puis une seconde fois un jour plus tard, pour ce \
                   qui était encore en route. Sans retour possible. Les journées déjà archivées ne tiennent que des \
                   nombres : elles ne changent pas. Une personne qui revient ensuite est une inconnue ; ce qu'elle avait \
                   fait avant et qui arrive en retard n'est pas gardé. Un jeton de portée `erase` ne sait faire que \
                   cela : il convient à une application qui ferme un compte.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    request_body = ErasureRequest,
    responses(
        (status = 202, description = "Effacement en cours.", body = doc::Erasure),
        (status = 400, description = "Donner `visitor` ou `user`, pas les deux (`bad_request`).", body = ErrorBody),
        (status = 503, description = "La personne change au même moment : réessayer (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["erase"]), ("jeton" = ["admin"]))
)]
pub async fn erase(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    JsonBody(body): JsonBody<ErasureRequest>,
) -> Result<Response, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::ErasePeople, Resource::None).await?;
    let tx = client.transaction().await?;
    let asked = match (&body.visitor, &body.user) {
        (Some(visitor), None) => erasures::ask(&tx, project_id, parse_visitor(visitor)?, false).await,
        (None, Some(user)) => {
            let distinct = ingest::stable_id(Some(&format!("u:{user}"))).ok_or(AppError::NotFound)?;
            erasures::ask_user(&tx, project_id, &ingest::canonical(&distinct).0).await
        }
        _ => return Err(AppError::bad("Donnez « visitor » ou « user », l'un des deux.")),
    };
    let erasure = asked.map_err(busy)?;
    // L'effacement, pas la personne : son numéro se calcule d'après l'identifiant que le site lui donne.
    audit::record(&*tx, access.audit("person.erase").target("erasure", erasure.id)).await?;
    tx.commit().await?;
    Ok((StatusCode::ACCEPTED, Json(erasure_json(&erasure))).into_response())
}

/// Effacements montrés, les plus récents.
const ERASURES: i64 = 50;

#[utoipa::path(
    get,
    path = "/projects/{project_id}/erasures",
    operation_id = "person_erasures",
    tag = "personnes",
    summary = "Suivre les effacements",
    description = "Les cinquante derniers effacements du site, du plus récent au plus ancien, sans rien qui désigne la \
                   personne.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    responses((status = 200, description = "Les effacements.", body = doc::Erasures)),
    security(("session" = []), ("jeton" = ["erase"]), ("jeton" = ["admin"]))
)]
pub async fn erasures(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ErasePeople, Resource::None).await?;
    let recent = erasures::recent(&**client, project_id, ERASURES).await?;
    Ok(Json(json!({ "erasures": recent.iter().map(erasure_json).collect::<Vec<Value>>() })))
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/visitors/{visitor_id}/export",
    operation_id = "person_export",
    tag = "personnes",
    summary = "Exporter une personne",
    description = "Tout ce que Synalyse garde d'une personne, en NDJSON : une ligne par objet, dont `type` dit la nature. \
                   D'abord `person` (la fiche, ses propriétés et ses identifiants), puis ses visites (`session`), de la \
                   plus ancienne à la plus récente, ses enregistrements (`recording`, sans leur contenu) et ses événements \
                   (`event`, dont `session` donne la visite), du plus récent au plus ancien. Une dernière ligne `end` compte les autres : sans elle, le \
                   fichier est incomplet.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("visitor_id" = String, Path, description = "Identifiant interne du visiteur, en texte")),
    responses((status = 200, description = "Une ligne par objet.", content_type = "application/x-ndjson", body = String)),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn export(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, visitor)): Path<(i64, String)>,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let visitor = parse_visitor(&visitor)?;
    let resource = Resource::Visitor(visitor);
    let access = authz::check(&**client, &principal, On::Project(project_id), Permission::ViewPeople, resource).await?;
    let person = persons::get(&**client, project_id, visitor).await?.ok_or(AppError::NotFound)?;
    let set = persons::actor_set(&**client, project_id, visitor).await?;
    let identifiers = persons::identifiers(&**client, project_id, visitor, i64::MAX).await?;
    let cohorts = cohorts::of_person(&**client, project_id, visitor).await?;
    let cohorts: Vec<String> = cohorts.into_iter().map(|(_, name)| name).collect();
    audit::record(&**client, access.audit("person.export").target("visitor", visitor)).await?;
    drop(client);
    let first = json!({
        "type": "person",
        "id": person.id.to_string(),
        "user": person.user,
        "identifiers": identifiers,
        "first_seen": person.first_seen,
        "last_seen": person.last_seen,
        "properties": person.properties,
        "cohorts": cohorts,
    });
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(2);
    let pool = state.pool.clone();
    tokio::spawn(async move {
        if let Err(error) = write_export(&pool, project_id, visitor, &set, first, &tx).await {
            tracing::warn!(%error, "export d'une personne interrompu");
            let _ = tx.send(Err(std::io::Error::other("export interrompu"))).await;
        }
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|item| (item, rx)) });
    let mut response = Body::from_stream(stream).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/x-ndjson; charset=utf-8"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"personne-{visitor}.ndjson\""))
            .map_err(|e| AppError::Internal(e.to_string()))?,
    );
    Ok(response)
}

/// Lignes lues à la fois : l'export d'une personne très active ne tient jamais en mémoire, ni une connexion entre deux
/// pages.
const EXPORT_PAGE: i64 = 500;

type Lines = mpsc::Sender<Result<Bytes, std::io::Error>>;

async fn write_export(
    pool: &Pool,
    project: i64,
    person: i64,
    set: &ActorSet,
    first: Value,
    out: &Lines,
) -> Result<(), AppError> {
    let mut lines = 1;
    if !send(out, vec![first]).await {
        return Ok(());
    }
    let mut after: Option<(DateTime<Utc>, i64)> = None;
    loop {
        let page = people::session_rows(&**pool.get().await?, project, person, after, EXPORT_PAGE).await?;
        let Some((at, id, _)) = page.last() else { break };
        after = Some((*at, *id));
        lines += page.len();
        if !send(out, page.into_iter().map(|(_, _, row)| tagged("session", row)).collect()).await {
            return Ok(());
        }
    }
    let recordings = people::recording_rows(&**pool.get().await?, project, person).await?;
    lines += recordings.len();
    if !send(out, recordings.into_iter().map(|row| tagged("recording", row)).collect()).await {
        return Ok(());
    }
    let mut after: Option<(DateTime<Utc>, String)> = None;
    loop {
        let page = people::event_rows(&**pool.get().await?, project, set, after, EXPORT_PAGE).await?;
        let Some((at, uuid, _)) = page.last() else { break };
        after = Some((*at, uuid.clone()));
        lines += page.len();
        if !send(out, page.into_iter().map(|(_, _, row)| tagged("event", row)).collect()).await {
            return Ok(());
        }
    }
    // Réunie à une autre ou effacée pendant la lecture, une partie de ce qu'elle a fait manque : le fichier le dit.
    let client = pool.get().await?;
    let now = persons::actor_set(&**client, project, person).await?;
    let kept = set.actors.iter().all(|one| now.actors.contains(one));
    if !kept || persons::get(&**client, project, person).await?.is_none() {
        return Err(AppError::Moved);
    }
    send(out, vec![json!({ "type": "end", "lines": lines })]).await;
    Ok(())
}

fn tagged(kind: &str, mut row: Value) -> Value {
    row["type"] = json!(kind);
    row
}

/// Faux si plus personne ne lit.
async fn send(out: &Lines, rows: Vec<Value>) -> bool {
    let mut text = String::new();
    for row in rows {
        text.push_str(&row.to_string());
        text.push('\n');
    }
    text.is_empty() || out.send(Ok(Bytes::from(text))).await.is_ok()
}
