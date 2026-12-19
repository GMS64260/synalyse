//! Projets, jetons d'API et import d'événements datés.

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::Row;
use utoipa::ToSchema;

use super::doc;
use crate::AppState;
use crate::audit;
use crate::auth::{self, Principal, Scope};
use crate::authz::{self, On, Permission, Resource, Role};
use crate::error::{AppError, ErrorBody};
use crate::ids;
use crate::ingest::{self, RawEvent};
use crate::metrics;
use crate::recording::{RecordingPatch, RecordingSettings};
use crate::ua;

const PROJECT_COLUMNS: &str =
    "id, org_id, name, public_key, timezone, domains, created_at, settings, matomo_site_id, audience_retention_days";

fn project_json(row: &Row) -> Value {
    json!({
        "id": row.get::<_, i64>(0),
        "org_id": row.get::<_, i64>(1),
        "name": row.get::<_, String>(2),
        "public_key": row.get::<_, String>(3),
        "timezone": row.get::<_, String>(4),
        "domains": row.get::<_, Vec<String>>(5),
        "created_at": row.get::<_, DateTime<Utc>>(6),
        "recording": RecordingSettings::from_settings(&row.get::<_, Value>(7)),
        "matomo_site_id": row.get::<_, Option<i32>>(8),
        "audience_retention_days": row.get::<_, i32>(9),
    })
}

fn clean_name(name: &str) -> Result<String, AppError> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(100).collect();
    if name.is_empty() { Err(AppError::bad("Le nom est obligatoire.")) } else { Ok(name) }
}

fn clean_timezone(timezone: &str) -> Result<String, AppError> {
    timezone.parse::<Tz>().map(|tz| tz.name().to_string()).map_err(|_| AppError::bad("Fuseau horaire inconnu."))
}

/// Normalise une liste de domaines : « https://www.Exemple.fr/ » devient « exemple.fr ».
fn clean_domains(domains: &[String]) -> Result<Vec<String>, AppError> {
    let mut out = Vec::new();
    for raw in domains.iter().take(50) {
        let host = raw.trim().to_ascii_lowercase();
        let host = host.strip_prefix("https://").or_else(|| host.strip_prefix("http://")).unwrap_or(&host);
        let host = host.split(['/', ':', '?']).next().unwrap_or("").trim_start_matches("www.").trim_end_matches('.');
        if host.is_empty() {
            continue;
        }
        let valid = host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
        if !valid {
            return Err(AppError::bad(format!("Domaine invalide : {raw}")));
        }
        if !out.iter().any(|d| d == host) {
            out.push(host.to_string());
        }
    }
    Ok(out)
}

/// Projets de l'organisation que l'appelant peut ouvrir : un projet fermé par un rôle de projet
/// « none » n'est pas listé.
#[utoipa::path(
    get,
    path = "/orgs/{org_id}/projects",
    operation_id = "projects_list",
    tag = "projets",
    summary = "Lister les projets d'une organisation",
    description = "Projets que l'appelant peut ouvrir, par nom. Liste bornée par le nombre de sites d'une \
                   organisation : elle n'est pas paginée.",
    params(("org_id" = i64, Path, description = "Identifiant de l'organisation")),
    responses((status = 200, description = "Projets ouverts à l'appelant.", body = doc::ProjectList)),
    security(("session" = []))
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Org(org_id), Permission::ReadOrganization, Resource::None).await?;
    let all = access.role.is_some_and(|role| role >= Role::Admin);
    let rows = client
        .query(
            &format!(
                "SELECT {PROJECT_COLUMNS} FROM projects p WHERE org_id = $1 AND archived_at IS NULL
                    AND ($2 OR NOT EXISTS (SELECT 1 FROM project_memberships pm
                                            WHERE pm.project_id = p.id AND pm.user_id = $3 AND pm.role = 'none'))
                  ORDER BY name, id"
            ),
            &[&org_id, &all, &access.user_id()],
        )
        .await?;
    Ok(Json(json!({ "projects": rows.iter().map(project_json).collect::<Vec<_>>() })))
}

/// Projet à créer.
#[derive(Deserialize, ToSchema)]
pub struct NewProject {
    /// Nom (100 caractères au plus).
    name: String,
    /// Fuseau IANA des jours locaux ; UTC par défaut.
    #[serde(default)]
    timezone: Option<String>,
    /// Domaines autorisés à envoyer des événements (50 au plus).
    #[serde(default)]
    domains: Vec<String>,
}

#[utoipa::path(
    post,
    path = "/orgs/{org_id}/projects",
    operation_id = "projects_create",
    tag = "projets",
    summary = "Créer un projet",
    params(("org_id" = i64, Path, description = "Identifiant de l'organisation")),
    request_body = NewProject,
    responses(
        (status = 200, description = "Le projet créé.", body = doc::Project),
        (status = 400, description = "Nom vide, fuseau ou domaine invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []))
)]
pub async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
    Json(body): Json<NewProject>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Org(org_id), Permission::AdminOrganization, Resource::None).await?;
    let name = clean_name(&body.name)?;
    let timezone = clean_timezone(body.timezone.as_deref().unwrap_or("UTC"))?;
    let domains = clean_domains(&body.domains)?;
    let tx = client.transaction().await?;
    let row = tx
        .query_one(
            &format!(
                "INSERT INTO projects (org_id, name, public_key, timezone, domains) VALUES ($1, $2, $3, $4, $5)
                 RETURNING {PROJECT_COLUMNS}"
            ),
            &[&org_id, &name, &ids::random_public_key(), &timezone, &domains],
        )
        .await?;
    let id: i64 = row.get(0);
    let entry = access
        .audit("project.create")
        .project(Some(id))
        .target("project", id)
        .after(json!({ "name": name, "timezone": timezone, "domains": domains }));
    audit::record(&*tx, entry).await?;
    tx.commit().await?;
    Ok(Json(project_json(&row)))
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}",
    operation_id = "projects_get",
    tag = "projets",
    summary = "Lire un projet",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    responses((status = 200, description = "Le projet et le rôle effectif de l'appelant.", body = doc::Project)),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::ReadProject, Resource::None).await?;
    let row =
        client.query_one(&format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id = $1"), &[&project_id]).await?;
    let mut project = project_json(&row);
    // Rôle effectif, pour que l'interface ne propose que ce qui est permis ; « support » pour un
    // accès du support.
    project["role"] = match access.actor {
        authz::Actor::Support { .. } => json!("support"),
        _ => json!(access.role),
    };
    Ok(Json(project))
}

/// Réglages du projet : un champ absent garde sa valeur.
#[derive(Deserialize, ToSchema)]
pub struct ProjectPatch {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default)]
    domains: Option<Vec<String>>,
    #[serde(default)]
    recording: Option<RecordingPatch>,
    /// Identifiant de site Matomo (entier positif) ; null retire l'association.
    #[serde(default, deserialize_with = "matomo_site_id_patch")]
    #[schema(value_type = Option<i32>)]
    matomo_site_id: Option<Option<i32>>,
    /// Conservation des visites détaillées, de 1 à 800 jours.
    #[serde(default)]
    audience_retention_days: Option<i32>,
}

fn matomo_site_id_patch<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Option<i32>>, D::Error> {
    Option::deserialize(input).map(Some)
}

#[utoipa::path(
    patch,
    path = "/projects/{project_id}",
    operation_id = "projects_update",
    tag = "projets",
    summary = "Régler un projet",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    request_body = ProjectPatch,
    responses(
        (status = 200, description = "Le projet après modification.", body = doc::Project),
        (status = 400, description = "Valeur refusée (`bad_request`).", body = ErrorBody),
        (status = 409, description = "Identifiant Matomo déjà associé à un autre projet (`conflict`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Json(body): Json<ProjectPatch>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::AdminProject, Resource::None).await?;
    let name = body.name.as_deref().map(clean_name).transpose()?;
    let timezone = body.timezone.as_deref().map(clean_timezone).transpose()?;
    let domains = body.domains.as_deref().map(clean_domains).transpose()?;
    let matomo_site_id = body.matomo_site_id.flatten();
    if matomo_site_id.is_some_and(|id| id <= 0) {
        return Err(AppError::bad("L’identifiant Matomo doit être un entier positif."));
    }
    if body.audience_retention_days.is_some_and(|days| !(1..=800).contains(&days)) {
        return Err(AppError::bad("La conservation des visites détaillées doit aller de 1 à 800 jours."));
    }
    let tx = client.transaction().await?;
    // Un réglage absent de la requête garde sa valeur : on part de ce qui est en base.
    let before = tx
        .query_one(&format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id = $1 FOR UPDATE"), &[&project_id])
        .await?;
    let recording = body.recording.as_ref().map(|patch| {
        let merged = RecordingSettings::from_settings(&before.get::<_, Value>(7)).patched(patch);
        serde_json::to_value(merged).expect("réglages sérialisables")
    });
    let row = tx
        .query_one(
            &format!(
                "UPDATE projects SET name = COALESCE($2, name), timezone = COALESCE($3, timezone),
                        domains = COALESCE($4, domains),
                        settings = CASE WHEN $5::jsonb IS NULL THEN settings
                                        ELSE jsonb_set(settings, '{{recording}}', $5::jsonb) END,
                        matomo_site_id = CASE WHEN $6 THEN $7 ELSE matomo_site_id END,
                        audience_retention_days = COALESCE($8, audience_retention_days)
                  WHERE id = $1 RETURNING {PROJECT_COLUMNS}"
            ),
            &[
                &project_id,
                &name,
                &timezone,
                &domains,
                &recording,
                &body.matomo_site_id.is_some(),
                &matomo_site_id,
                &body.audience_retention_days,
            ],
        )
        .await
        .map_err(|error| {
            if error.as_db_error().and_then(|e| e.constraint()) == Some("projects_matomo_site_id_key") {
                AppError::Conflict("Cet identifiant Matomo est déjà associé à un projet.".into())
            } else {
                error.into()
            }
        })?;
    let after = project_json(&row);
    let entry = access.audit("project.update").target("project", project_id).changes(&project_json(&before), &after);
    if entry.after.as_ref().is_some_and(|a| a.as_object().is_some_and(|m| !m.is_empty())) {
        audit::record(&*tx, entry).await?;
    }
    tx.commit().await?;
    state.projects.invalidate();
    Ok(Json(after))
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/tokens",
    operation_id = "projects_list_tokens",
    tag = "jetons",
    summary = "Lister les jetons d'un projet",
    description = "Jetons non révoqués, par identifiant. Un projet en garde peu : la liste n'est pas paginée.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    responses((status = 200, description = "Jetons actifs du projet (jamais leur valeur).", body = doc::TokenList)),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn list_tokens(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ManageTokens, Resource::None).await?;
    let rows = client
        .query(
            "SELECT t.id, t.name, t.scope, t.created_at, t.last_used_at, u.email FROM api_tokens t
               LEFT JOIN users u ON u.id = t.created_by
              WHERE t.project_id = $1 AND t.revoked_at IS NULL ORDER BY t.id",
            &[&project_id],
        )
        .await?;
    // L'auteur de chaque jeton : un jeton survit au rôle de qui l'a créé.
    Ok(Json(json!({ "tokens": rows.iter().map(|r| json!({
        "id": r.get::<_, i64>(0), "name": r.get::<_, String>(1), "scope": r.get::<_, String>(2),
        "created_at": r.get::<_, DateTime<Utc>>(3), "last_used_at": r.get::<_, Option<DateTime<Utc>>>(4),
        "created_by": r.get::<_, Option<String>>(5),
    })).collect::<Vec<_>>() })))
}

/// Jeton à créer.
#[derive(Deserialize, ToSchema)]
pub struct NewToken {
    name: String,
    #[schema(value_type = doc::Scope)]
    scope: String,
    /// Jeton de lettres et de chiffres seulement (`synm…`), pour les clients hérités de Matomo ;
    /// portée `read` seulement.
    #[serde(default)]
    matomo_compatible: bool,
}

/// Crée un jeton. Sa valeur n'est renvoyée qu'ici : seule son empreinte est conservée.
#[utoipa::path(
    post,
    path = "/projects/{project_id}/tokens",
    operation_id = "projects_create_token",
    tag = "jetons",
    summary = "Créer un jeton",
    description = "La valeur du jeton n'est donnée que dans cette réponse : seule son empreinte est gardée.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    request_body = NewToken,
    responses(
        (status = 200, description = "Le jeton créé et sa valeur.", body = doc::CreatedToken),
        (status = 400, description = "Nom vide ou portée inconnue (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn create_token(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Json(body): Json<NewToken>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::ManageTokens, Resource::None).await?;
    let name = clean_name(&body.name)?;
    let scope = Scope::parse(&body.scope)
        .ok_or_else(|| AppError::bad("Portée inconnue : read, read_personal, ingest ou admin."))?;
    if body.matomo_compatible && scope != Scope::Read {
        return Err(AppError::bad("Un jeton compatible Matomo ne lit que les analyses (portée read)."));
    }
    // Certains clients hérités n’acceptent que les chiffres et les lettres.
    let prefix = if body.matomo_compatible { "synm" } else { "syn_" };
    let token = format!("{prefix}{}", ids::random_token());
    let tx = client.transaction().await?;
    let row = tx
        .query_one(
            "INSERT INTO api_tokens (project_id, name, scope, token_hash, created_by) VALUES ($1, $2, $3, $4, $5) RETURNING id",
            &[&project_id, &name, &body.scope, &auth::token_hash(&token).as_slice(), &access.user_id()],
        )
        .await?;
    let id: i64 = row.get(0);
    // Le nom et la portée, jamais la valeur du jeton.
    let entry = access.audit("token.create").target("token", id).after(json!({
        "name": name,
        "scope": body.scope,
        "matomo_compatible": body.matomo_compatible,
    }));
    audit::record(&*tx, entry).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id, "name": name, "scope": body.scope, "token": token })))
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/tokens/{token_id}",
    operation_id = "projects_revoke_token",
    tag = "jetons",
    summary = "Révoquer un jeton",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("token_id" = i64, Path, description = "Identifiant du jeton"),
    ),
    responses((status = 200, description = "Jeton révoqué.", body = doc::Revoked)),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn revoke_token(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, token_id)): Path<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access = authz::check(
        &**client,
        &principal,
        On::Project(project_id),
        Permission::ManageTokens,
        Resource::Token(token_id),
    )
    .await?;
    let tx = client.transaction().await?;
    let row = tx
        .query_opt(
            "UPDATE api_tokens SET revoked_at = now() WHERE id = $1 AND project_id = $2 AND revoked_at IS NULL
             RETURNING name, scope",
            &[&token_id, &project_id],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let entry = access
        .audit("token.revoke")
        .target("token", token_id)
        .before(json!({ "name": row.get::<_, String>(0), "scope": row.get::<_, String>(1) }));
    audit::record(&*tx, entry).await?;
    tx.commit().await?;
    Ok(Json(json!({ "revoked": token_id })))
}

/// Événement daté à importer : les champs du traceur (`t`, `n`, `u`, `r`, `ti`, `p`), plus son
/// instant et son visiteur.
#[derive(Deserialize, ToSchema)]
pub struct ImportEvent {
    /// Horodatage Unix en millisecondes.
    ts: i64,
    /// Identifiant du visiteur dans le système d'origine ; il est haché, jamais stocké.
    visitor: String,
    /// Identifiant d'utilisateur connu du site : le visiteur est alors un utilisateur identifié.
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    traits: Option<Value>,
    #[serde(default)]
    ua: Option<String>,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    screen_w: Option<i32>,
    /// Identifiant de l'événement (UUID), pour un import qui a les siens ; sinon un identifiant
    /// déterministe est calculé. Rejouer un import ne double pas ses événements.
    #[serde(default)]
    uuid: Option<String>,
    #[serde(flatten)]
    event: RawEvent,
}

/// Identifiant déterministe d'un événement importé : même visiteur, même utilisateur, même
/// instant, même nom et même adresse donnent le même uuid.
fn import_uuid(project_id: i64, item: &ImportEvent, event: &ingest::CanonicalEvent) -> ids::Uuid {
    ids::uuid_v8(&[
        b"synalyse:import",
        &project_id.to_be_bytes(),
        item.visitor.as_bytes(),
        item.user.as_deref().unwrap_or("").as_bytes(),
        &item.ts.to_be_bytes(),
        event.name.as_bytes(),
        event.host.as_bytes(),
        event.path.as_bytes(),
    ])
}

/// Lot d'événements datés.
#[derive(Deserialize, ToSchema)]
pub struct Import {
    /// 5 000 événements au plus.
    events: Vec<ImportEvent>,
}

const IMPORT_MAX: usize = 5000;
/// Premier instant accepté par l'import : le 1er janvier 2000 à minuit UTC.
const IMPORT_EARLIEST: i64 = 946_684_800;
/// Attente au plus du tour d'un import (un appel à la fois au palier S), avant de lire le corps.
const IMPORT_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// Vrai pour un type de contenu JSON (`application/json`, `application/…+json`).
fn json_content(headers: &HeaderMap) -> bool {
    let Some(value) = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()) else { return false };
    let mime = value.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    mime == "application/json" || (mime.starts_with("application/") && mime.ends_with("+json"))
}

/// Import d'événements datés (reprise d'historique, jeux d'essai). La réponse n'arrive
/// qu'une fois les événements écrits. Les événements d'un même visiteur doivent être
/// envoyés dans l'ordre chronologique. Un mois sans partition donne 503 avec `Retry-After` :
/// la tâche « partitions » le crée, l'appel se rejoue tel quel (les doublons sont comptés,
/// pas réécrits).
///
/// La permission est vérifiée avant la lecture du corps ; un appel à la fois est écrit, les
/// autres attendent leur tour sans rien réserver ; le corps (8 Mio au plus) et les événements
/// tiennent leur place dans le budget d'admission jusqu'à la fin de l'écriture.
#[utoipa::path(
    post,
    path = "/projects/{project_id}/import",
    operation_id = "projects_import",
    tag = "projets",
    summary = "Importer des événements datés",
    description = "Reprise d'historique ou jeu d'essai. La réponse n'arrive qu'une fois les événements \
                   écrits. Les événements d'un même visiteur s'envoient dans l'ordre chronologique. Un \
                   appel se rejoue tel quel : un événement déjà présent (même uuid) est compté comme \
                   doublon, pas réécrit. Un appel est écrit à la fois ; corps de 8 Mio au plus.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    request_body = Import,
    responses(
        (status = 200, description = "Événements écrits, refusés et doublons.", body = doc::ImportResult),
        (status = 400, description = "Plus de 5 000 événements, ou JSON illisible (`bad_request`).", body = ErrorBody),
        (status = 413, description = "Corps de plus de 8 Mio (`payload_too_large`).", body = ErrorBody),
        (status = 422, description = "JSON de forme inattendue (`invalid_body`).", body = ErrorBody),
        (status = 503, description = "Partition du mois en cours de création, import déjà en cours ou serveur \
                                      saturé : réessayer après `Retry-After` (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["ingest"]), ("jeton" = ["admin"]))
)]
pub async fn import(
    State(state): State<AppState>,
    principal: Result<Principal, AppError>,
    Path(project_id): Path<i64>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let announced = crate::body::announced(&body);
    let result = match principal {
        Ok(principal) => import_inner(&state, &principal, project_id, &headers, announced, body).await,
        Err(error) => Err(Box::new((error.into_response(), Some(body)))),
    };
    match result.map_err(|refusal| *refusal) {
        Ok(response) => response,
        Err((error, Some(body))) => {
            // Refus avant lecture : le corps est lu à vide, borné, pour que la réponse arrive.
            crate::body::discard(announced, body, crate::body::Limits::IMPORT).await;
            error
        }
        Err((error, None)) => error,
    }
}

/// Réponse d'erreur, et le corps de la requête s'il n'a pas encore été lu.
type Refusal = Box<(Response, Option<Body>)>;

async fn import_inner(
    state: &AppState,
    principal: &Principal,
    project_id: i64,
    headers: &HeaderMap,
    announced: Option<u64>,
    body: Body,
) -> Result<Response, Refusal> {
    let unread = |body: Body| move |error: AppError| Box::new((error.into_response(), Some(body)));
    let row = async {
        let client = state.pool.get().await?;
        authz::check(&**client, principal, On::Project(project_id), Permission::Ingest, Resource::None).await?;
        let row = client.query_one("SELECT timezone, domains FROM projects WHERE id = $1", &[&project_id]).await?;
        Ok::<_, AppError>(row)
    }
    .await;
    let row = match row {
        Ok(row) => row,
        Err(error) => return Err(unread(body)(error)),
    };
    if !json_content(headers) {
        let refusal = (StatusCode::UNSUPPORTED_MEDIA_TYPE, "Expected request with `Content-Type: application/json`");
        return Err(Box::new((refusal.into_response(), Some(body))));
    }
    // Le corps est lu, réservé au fil de la lecture, avant le tour d'import : un envoi lent ne
    // tient pas le tour des autres. Le budget borne les corps lus en même temps.
    let limits = crate::body::Limits::IMPORT;
    let mut admitted = match crate::body::admit(announced, limits, 0, crate::admission::Class::Bulk) {
        Ok(admitted) => admitted,
        Err(error) => return Err(unread(body)(error)),
    };
    let fail = |error: AppError| Box::new((error.into_response(), None));
    let bytes = crate::body::read(announced, body, limits, Some(&mut admitted)).await.map_err(fail)?;
    let mut held = admitted.into_reserved(bytes.len());
    // Un import à la fois est analysé et écrit (§ 5.2, palier S).
    let slot = match tokio::time::timeout(IMPORT_WAIT, state.imports.clone().acquire_owned()).await {
        Ok(Ok(slot)) => slot,
        Ok(Err(_)) => return Err(fail(AppError::Internal("rédacteur arrêté".into()))),
        Err(_) => {
            metrics::reject(metrics::Rejection::Saturated, 1);
            return Err(fail(AppError::Unavailable {
                message: "Un import est déjà en cours d'écriture : réessayez.".into(),
                retry_after: crate::admission::RETRY_AFTER_SECONDS,
            }));
        }
    };
    let Json(body) =
        Json::<Import>::from_bytes(&bytes).map_err(|rejection| Box::new((rejection.into_response(), None)))?;
    drop(bytes);
    if body.events.len() > IMPORT_MAX {
        return Err(fail(AppError::bad(format!("Au plus {IMPORT_MAX} événements par appel."))));
    }
    let timezone: String = row.get(0);
    let project = std::sync::Arc::new(ingest::Project {
        id: project_id,
        tz: timezone.parse().unwrap_or(chrono_tz::UTC),
        domains: row.get(1),
        recording: RecordingSettings::default(),
    });

    // Dates plausibles seulement : un mois absent est demandé à la tâche « partitions », et un
    // instant libre (an 1, an 9999) en ferait demander à volonté. Un événement hors bornes, ou dont
    // l'uuid est illisible, compte comme refusé. Envoi serveur authentifié : jamais d'empreinte,
    // le visiteur est un identifiant stable.
    let earliest = DateTime::<Utc>::from_timestamp(IMPORT_EARLIEST, 0).expect("1er janvier 2000");
    let latest = Utc::now() + chrono::Duration::days(1);
    let total = body.events.len();
    let mut events = Vec::with_capacity(total);
    for item in &body.events {
        let agent = ua::parse(item.ua.as_deref().unwrap_or(""));
        let ts = DateTime::<Utc>::from_timestamp_millis(item.ts).filter(|ts| (earliest..=latest).contains(ts));
        // Un uuid donné et illisible : refusé avant de construire l'événement (compté une fois).
        let given = match item.uuid.as_deref().map(|text| ids::Uuid::parse(text.trim())) {
            Some(None) => {
                metrics::reject(metrics::Rejection::Import, 1);
                continue;
            }
            Some(Some(uuid)) => Some(uuid),
            None => None,
        };
        let built = ts.and_then(|ts| {
            let ctx = ingest::normalize::import_context(
                project.clone(),
                item.user.as_deref(),
                &item.visitor,
                item.traits.clone(),
                agent,
                item.lang.as_deref(),
                item.screen_w,
            );
            let mut event = ingest::build_event(&ctx, ts, &item.event)?;
            event.uuid = Some(given.unwrap_or_else(|| import_uuid(project_id, item, &event)));
            Some(event)
        });
        match built {
            Some(event) => events.push(event),
            None => metrics::reject(metrics::Rejection::Import, 1),
        }
    }
    drop(body);
    // La place réservée suit désormais les événements, pas le corps lu. Des événements qui ne
    // tiendraient jamais dans le budget : 413, un nouvel essai n'y changerait rien.
    let need: usize = events.iter().map(metrics::event_bytes).sum();
    let budget = crate::admission::budget();
    if need > budget.ceiling(crate::admission::Class::Bulk) {
        return Err(fail(AppError::TooLarge(
            "Événements trop lourds pour un appel : coupez l'import en appels plus petits.".into(),
        )));
    }
    if need > held.bytes() {
        let more = budget.try_reserve_for(need - held.bytes(), crate::admission::Class::Bulk).ok_or_else(|| {
            metrics::reject(metrics::Rejection::Saturated, 1);
            fail(crate::admission::full())
        })?;
        held.merge(more);
    } else {
        held.shrink_to(need);
    }
    let written = state.writer.import(project_id, events, held).await.map_err(fail)?;
    drop(slot);
    let rejected = total - written.events - written.duplicates;
    Ok(Json(json!({ "accepted": written.events, "rejected": rejected, "duplicates": written.duplicates }))
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_domains() {
        let input =
            vec!["https://www.Exemple.fr/".to_string(), "exemple.fr".into(), " app.exemple.fr:8443 ".into(), "".into()];
        assert_eq!(clean_domains(&input).unwrap(), vec!["exemple.fr", "app.exemple.fr"]);
        assert!(clean_domains(&["exemple .fr".to_string()]).is_err());
        assert!(clean_domains(&["<script>".to_string()]).is_err());
    }

    #[test]
    fn validates_names_and_timezones() {
        assert_eq!(clean_name("  Boutique\n ").unwrap(), "Boutique");
        assert!(clean_name("   ").is_err());
        assert_eq!(clean_timezone("Europe/Paris").unwrap(), "Europe/Paris");
        assert!(clean_timezone("Mars/Olympus").is_err());
    }
}
