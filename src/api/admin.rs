//! Administration : réglages et jetons de l'organisation, journal d'audit, accès du support, état
//! du service et rôles par projet.

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::Row;
use utoipa::{IntoParams, ToSchema};

use super::cursor::{self, Cursor};
use super::doc;
use super::projects::{self, NewToken};
use crate::AppState;
use crate::audit;
use crate::auth::{Principal, Target};
use crate::authz::{self, On, Permission, Resource, Role};
use crate::error::{AppError, ErrorBody};
use crate::status;

const ORG_COLUMNS: &str = "id, name, audit_ip, audit_ip_days, audit_retention_days";

fn org_json(row: &Row) -> Value {
    json!({
        "id": row.get::<_, i64>(0),
        "name": row.get::<_, String>(1),
        "audit": {
            "ip": row.get::<_, String>(2),
            "ip_days": row.get::<_, i32>(3),
            "retention_days": row.get::<_, i32>(4),
        },
    })
}

/// `GET /orgs/{org}` : l'organisation et, pour une session, ses réglages du journal et le rôle de
/// l'appelant.
#[utoipa::path(
    get,
    path = "/orgs/{org_id}",
    operation_id = "admin_get_org",
    tag = "organisations",
    summary = "Lire une organisation",
    params(("org_id" = i64, Path, description = "Identifiant de l'organisation")),
    responses((status = 200, description = "L'organisation. Réglages du journal et rôle de l'appelant : null pour un jeton.", body = doc::Organization)),
    security(
        ("session" = []),
        ("jeton_organisation" = ["read"]),
        ("jeton_organisation" = ["read_personal"]),
        ("jeton_organisation" = ["admin"]),
    )
)]
pub async fn get_org(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Org(org_id), Permission::ReadOrganization, Resource::None).await?;
    let row = client.query_one(&format!("SELECT {ORG_COLUMNS} FROM organizations WHERE id = $1"), &[&org_id]).await?;
    let mut org = org_json(&row);
    org["role"] = json!(access.role);
    if matches!(principal, Principal::Token { .. }) {
        org["audit"] = Value::Null;
    }
    Ok(Json(org))
}

/// Réglages de l'organisation : un champ absent garde sa valeur.
#[derive(Deserialize, ToSchema)]
pub struct OrgPatch {
    #[serde(default)]
    name: Option<String>,
    /// Adresse IP notée au journal pour les connexions : `full`, `truncated` ou `none`.
    #[serde(default)]
    audit_ip: Option<String>,
    /// Garde des adresses, de 1 à 183 jours.
    #[serde(default)]
    audit_ip_days: Option<i32>,
    /// Garde du journal, de 365 à 3 650 jours.
    #[serde(default)]
    audit_retention_days: Option<i32>,
}

/// `PATCH /orgs/{org}` : nom, adresse IP au journal (complète, tronquée, aucune) et durées de garde.
#[utoipa::path(
    patch,
    path = "/orgs/{org_id}",
    operation_id = "admin_update_org",
    tag = "organisations",
    summary = "Régler une organisation",
    params(("org_id" = i64, Path, description = "Identifiant de l'organisation")),
    request_body = OrgPatch,
    responses(
        (status = 200, description = "L'organisation après modification (sans le rôle de l'appelant).", body = doc::Organization),
        (status = 400, description = "Valeur hors des bornes (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []))
)]
pub async fn update_org(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
    super::JsonBody(body): super::JsonBody<OrgPatch>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Org(org_id), Permission::AdminOrganization, Resource::None).await?;
    let name = match body.name.as_deref().map(str::trim) {
        Some("") => return Err(AppError::bad("Le nom est obligatoire.")),
        Some(name) => Some(name.chars().filter(|c| !c.is_control()).take(100).collect::<String>()),
        None => None,
    };
    if body.audit_ip.as_deref().is_some_and(|mode| !matches!(mode, "full" | "truncated" | "none")) {
        return Err(AppError::bad("Adresse IP au journal : full, truncated ou none."));
    }
    // Six mois au plus pour les adresses (décision 7), un an au moins pour le journal : le
    // réglage ne peut ni allonger la garde des adresses, ni faire effacer l'année écoulée.
    if body.audit_ip_days.is_some_and(|d| !(1..=audit::MAX_IP_DAYS).contains(&d)) {
        return Err(AppError::bad(format!("Les adresses IP se gardent de 1 à {} jours.", audit::MAX_IP_DAYS)));
    }
    if body.audit_retention_days.is_some_and(|d| !(audit::MIN_RETENTION_DAYS..=3650).contains(&d)) {
        return Err(AppError::bad(format!(
            "Le journal d'audit se garde de {} à 3650 jours.",
            audit::MIN_RETENTION_DAYS
        )));
    }
    let tx = client.transaction().await?;
    let before =
        tx.query_one(&format!("SELECT {ORG_COLUMNS} FROM organizations WHERE id = $1 FOR UPDATE"), &[&org_id]).await?;
    let row = tx
        .query_one(
            &format!(
                "UPDATE organizations SET name = COALESCE($2, name), audit_ip = COALESCE($3, audit_ip),
                        audit_ip_days = COALESCE($4, audit_ip_days),
                        audit_retention_days = COALESCE($5, audit_retention_days)
                  WHERE id = $1 RETURNING {ORG_COLUMNS}"
            ),
            &[&org_id, &name, &body.audit_ip, &body.audit_ip_days, &body.audit_retention_days],
        )
        .await?;
    let after = org_json(&row);
    let entry = access.audit("org.update").target("organization", org_id).changes(&org_json(&before), &after);
    if entry.after.as_ref().and_then(Value::as_object).is_some_and(|m| !m.is_empty()) {
        audit::record(&*tx, entry).await?;
    }
    tx.commit().await?;
    Ok(Json(after))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuditQuery {
    /// Curseur rendu par la page précédente (`next_cursor`) ; absent pour la première.
    #[serde(default)]
    cursor: Option<String>,
    /// Entrées par page, de 1 à 200 (50 par défaut).
    #[serde(default)]
    limit: Option<i64>,
    /// Début du nom des actions retenues : « auth. », « support. », « token.create »…
    #[serde(default)]
    action: Option<String>,
    /// Entrées d'un seul projet.
    #[serde(default)]
    project: Option<i64>,
}

/// `GET /orgs/{org}/audit` : journal de l'organisation, du plus récent au plus ancien, par pages.
#[utoipa::path(
    get,
    path = "/orgs/{org_id}/audit",
    operation_id = "admin_audit_log",
    tag = "organisations",
    summary = "Lire le journal d'audit",
    params(("org_id" = i64, Path, description = "Identifiant de l'organisation"), AuditQuery),
    responses(
        (status = 200, description = "Une page du journal, du plus récent au plus ancien.", body = doc::AuditPage),
        (status = 400, description = "Curseur illisible (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []))
)]
pub async fn audit_log(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
    Query(query): Query<AuditQuery>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Org(org_id), Permission::ReadAudit, Resource::None).await?;
    let limit = cursor::limit(query.limit, 50, 200);
    let after = match Cursor::decode(cursor::List::Audit, query.cursor.as_deref())? {
        Some(c) => Some((c.at, c.int_id()?)),
        None => None,
    };
    let action = query.action.as_deref().map(str::trim).filter(|a| !a.is_empty() && a.len() <= 64);
    let mut entries = audit::page(&**client, org_id, after, limit + 1, action, query.project).await?;
    let more = entries.len() as i64 > limit;
    entries.truncate(limit as usize);
    let next = entries.last().filter(|_| more).map(|(at, id, _)| Cursor::encode(cursor::List::Audit, *at, id));
    let entries: Vec<Value> = entries.into_iter().map(|(_, _, entry)| entry).collect();
    Ok(Json(json!({ "entries": entries, "next_cursor": next })))
}

/// `GET /orgs/{org}/tokens` : jetons qui ouvrent tous les projets de l'organisation.
#[utoipa::path(
    get,
    path = "/orgs/{org_id}/tokens",
    operation_id = "admin_list_org_tokens",
    tag = "jetons",
    summary = "Lister les jetons d'une organisation",
    description = "Jetons non révoqués qui ouvrent tous les projets de l'organisation, par identifiant. Ceux d'un \
                   seul projet se lisent sur ce projet.",
    params(("org_id" = i64, Path, description = "Identifiant de l'organisation")),
    responses((status = 200, description = "Jetons actifs de l'organisation (jamais leur valeur).", body = doc::TokenList)),
    security(("session" = []))
)]
pub async fn list_org_tokens(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Org(org_id), Permission::AdminOrganization, Resource::None).await?;
    Ok(Json(projects::tokens(&**client, Target::Org(org_id)).await?))
}

/// `POST /orgs/{org}/tokens` : jeton qui ouvre tous les projets, présents et à venir.
#[utoipa::path(
    post,
    path = "/orgs/{org_id}/tokens",
    operation_id = "admin_create_org_token",
    tag = "jetons",
    summary = "Créer un jeton d'organisation",
    description = "Le jeton ouvre tous les projets de l'organisation, présents et à venir, dans sa portée. La valeur \
                   n'est donnée que dans cette réponse : seule son empreinte est gardée.",
    params(("org_id" = i64, Path, description = "Identifiant de l'organisation")),
    request_body = NewToken,
    responses(
        (status = 200, description = "Le jeton créé et sa valeur.", body = doc::CreatedToken),
        (status = 400, description = "Nom vide, portée inconnue ou jeton compatible Matomo (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []))
)]
pub async fn create_org_token(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
    super::JsonBody(body): super::JsonBody<NewToken>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Org(org_id), Permission::AdminOrganization, Resource::None).await?;
    let tx = client.transaction().await?;
    let entry = access.audit("token.create");
    let created = projects::add_token(&*tx, entry, access.user_id(), Target::Org(org_id), body).await?;
    tx.commit().await?;
    Ok(Json(created))
}

/// `DELETE /orgs/{org}/tokens/{token}` : révoque un jeton d'organisation.
#[utoipa::path(
    delete,
    path = "/orgs/{org_id}/tokens/{token_id}",
    operation_id = "admin_revoke_org_token",
    tag = "jetons",
    summary = "Révoquer un jeton d'organisation",
    params(
        ("org_id" = i64, Path, description = "Identifiant de l'organisation"),
        ("token_id" = i64, Path, description = "Identifiant du jeton"),
    ),
    responses((status = 200, description = "Jeton révoqué.", body = doc::Revoked)),
    security(("session" = []))
)]
pub async fn revoke_org_token(
    State(state): State<AppState>,
    principal: Principal,
    Path((org_id, token_id)): Path<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let token = Resource::Token(token_id);
    let access = authz::check(&**client, &principal, On::Org(org_id), Permission::AdminOrganization, token).await?;
    let tx = client.transaction().await?;
    let revoked = projects::drop_token(&*tx, access.audit("token.revoke"), Target::Org(org_id), token_id).await?;
    tx.commit().await?;
    Ok(Json(revoked))
}

fn grant_json(row: &Row) -> Value {
    let closed: Option<DateTime<Utc>> = row.get(9);
    let expires: DateTime<Utc> = row.get(8);
    json!({
        "id": row.get::<_, i64>(0),
        "project_id": row.get::<_, Option<i64>>(1),
        "project_name": row.get::<_, Option<String>>(2),
        "write": row.get::<_, bool>(3),
        "personal_data": row.get::<_, bool>(4),
        "reason": row.get::<_, String>(5),
        "opened_by": row.get::<_, Option<String>>(6),
        "opened_at": row.get::<_, DateTime<Utc>>(7),
        "expires_at": expires,
        "closed_at": closed,
        "open": closed.is_none() && expires > Utc::now(),
    })
}

const GRANT_SELECT: &str = "SELECT g.id, g.project_id, p.name, g.write, g.personal_data, g.reason, u.email,
                                   g.opened_at, g.expires_at, g.closed_at
                              FROM support_grants g
                              LEFT JOIN projects p ON p.id = g.project_id
                              LEFT JOIN users u ON u.id = g.opened_by";

/// `GET /orgs/{org}/support` : accès du support ouverts, et les cinquante derniers.
#[utoipa::path(
    get,
    path = "/orgs/{org_id}/support",
    operation_id = "admin_list_support",
    tag = "organisations",
    summary = "Lister les accès du support",
    description = "Les cinquante derniers accès du support ouverts par l'organisation, du plus récent au plus ancien.",
    params(("org_id" = i64, Path, description = "Identifiant de l'organisation")),
    responses((status = 200, description = "Accès du support.", body = doc::SupportGrantList)),
    security(("session" = []))
)]
pub async fn list_support(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Org(org_id), Permission::ManageSupport, Resource::None).await?;
    let rows = client
        .query(&format!("{GRANT_SELECT} WHERE g.org_id = $1 ORDER BY g.opened_at DESC, g.id DESC LIMIT 50"), &[&org_id])
        .await?;
    Ok(Json(json!({ "grants": rows.iter().map(grant_json).collect::<Vec<_>>() })))
}

/// Accès du support à ouvrir.
#[derive(Deserialize, ToSchema)]
pub struct NewGrant {
    /// Un projet de l'organisation, ou tous.
    #[serde(default)]
    project_id: Option<i64>,
    /// Durée de l'accès, en heures (une heure à trente jours).
    #[serde(default)]
    hours: Option<i64>,
    /// Créer et modifier les objectifs et les entonnoirs (jamais les réglages d'un site).
    #[serde(default)]
    write: bool,
    /// Voir les personnes et les enregistrements.
    #[serde(default)]
    personal_data: bool,
    /// Motif, montré au journal (300 caractères au plus).
    #[serde(default)]
    reason: String,
}

/// Durée maximale d'un accès du support : trente jours.
const SUPPORT_MAX_HOURS: i64 = 720;

/// `POST /orgs/{org}/support` : ouvre un accès du support, borné dans le temps.
#[utoipa::path(
    post,
    path = "/orgs/{org_id}/support",
    operation_id = "admin_open_support",
    tag = "organisations",
    summary = "Ouvrir un accès du support",
    params(("org_id" = i64, Path, description = "Identifiant de l'organisation")),
    request_body = NewGrant,
    responses(
        (status = 200, description = "L'accès ouvert.", body = doc::SupportGrant),
        (status = 400, description = "Durée hors bornes ou projet inconnu (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []))
)]
pub async fn open_support(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
    super::JsonBody(body): super::JsonBody<NewGrant>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Org(org_id), Permission::ManageSupport, Resource::None).await?;
    let hours = body.hours.unwrap_or(24);
    if !(1..=SUPPORT_MAX_HOURS).contains(&hours) {
        return Err(AppError::bad(format!("La durée d'un accès va d'une heure à {SUPPORT_MAX_HOURS} heures.")));
    }
    let reason: String = body.reason.trim().chars().filter(|c| !c.is_control()).take(300).collect();
    let tx = client.transaction().await?;
    if let Some(project) = body.project_id {
        tx.query_opt(
            "SELECT 1 FROM projects WHERE id = $1 AND org_id = $2 AND archived_at IS NULL",
            &[&project, &org_id],
        )
        .await?
        .ok_or_else(|| AppError::bad("Projet inconnu dans cette organisation."))?;
    }
    let id: i64 = tx
        .query_one(
            "INSERT INTO support_grants (org_id, project_id, write, personal_data, reason, opened_by, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(hours => $7)) RETURNING id",
            &[&org_id, &body.project_id, &body.write, &body.personal_data, &reason, &access.user_id(), &(hours as i32)],
        )
        .await?
        .get(0);
    let entry = access.audit("support.open").project(body.project_id).target("support_grant", id).after(json!({
        "project_id": body.project_id,
        "hours": hours,
        "write": body.write,
        "personal_data": body.personal_data,
        "reason": reason,
    }));
    audit::record(&*tx, entry).await?;
    let row = tx.query_one(&format!("{GRANT_SELECT} WHERE g.id = $1"), &[&id]).await?;
    tx.commit().await?;
    Ok(Json(grant_json(&row)))
}

/// `DELETE /orgs/{org}/support/{grant}` : ferme un accès avant son terme.
#[utoipa::path(
    delete,
    path = "/orgs/{org_id}/support/{grant_id}",
    operation_id = "admin_close_support",
    tag = "organisations",
    summary = "Fermer un accès du support",
    params(
        ("org_id" = i64, Path, description = "Identifiant de l'organisation"),
        ("grant_id" = i64, Path, description = "Identifiant de l'accès"),
    ),
    responses((status = 200, description = "Accès fermé.", body = doc::Closed)),
    security(("session" = []))
)]
pub async fn close_support(
    State(state): State<AppState>,
    principal: Principal,
    Path((org_id, grant_id)): Path<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Org(org_id), Permission::ManageSupport, Resource::Grant(grant_id))
            .await?;
    let tx = client.transaction().await?;
    let row = tx
        .query_opt(
            "UPDATE support_grants SET closed_at = now(), closed_by = $3
              WHERE id = $1 AND org_id = $2 AND closed_at IS NULL AND expires_at > now()
          RETURNING project_id",
            &[&grant_id, &org_id, &access.user_id()],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let entry = access.audit("support.close").project(row.get(0)).target("support_grant", grant_id);
    audit::record(&*tx, entry).await?;
    tx.commit().await?;
    Ok(Json(json!({ "closed": grant_id })))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct StatusQuery {
    /// « all » : la conservation de tous les projets de l'organisation, pas seulement ceux en
    /// retard ou en erreur.
    #[serde(default)]
    retention: Option<String>,
}

/// `GET /orgs/{org}/status` : état du service vu par l'organisation. Sur une instance qui en porte
/// plusieurs, ce qui appartient aux autres ou à l'exploitant est réduit (`status::View`).
#[utoipa::path(
    get,
    path = "/orgs/{org_id}/status",
    operation_id = "admin_status",
    tag = "organisations",
    summary = "État du service",
    params(("org_id" = i64, Path, description = "Identifiant de l'organisation"), StatusQuery),
    responses((status = 200, description = "État du service vu par l'organisation.", body = status::Snapshot)),
    security(("session" = []))
)]
pub async fn status(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
    Query(query): Query<StatusQuery>,
) -> Result<Json<status::Snapshot>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Org(org_id), Permission::ViewStatus, Resource::None).await?;
    drop(client);
    let view = status::View::Organization { id: org_id, all_projects: query.retention.as_deref() == Some("all") };
    Ok(Json(status::collect(&state.pool, &state.config.data_dir, view).await))
}

/// `GET /projects/{project}/members` : membres de l'organisation, leur rôle dans l'organisation,
/// sur le projet, et le rôle effectif qui en résulte.
#[utoipa::path(
    get,
    path = "/projects/{project_id}/members",
    operation_id = "admin_list_members",
    tag = "projets",
    summary = "Membres d'un projet",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    responses((status = 200, description = "Membres et rôles.", body = doc::MemberList)),
    security(("session" = []))
)]
pub async fn list_members(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::ManageMembers, Resource::None).await?;
    let rows = client
        .query(
            "SELECT u.id, u.email, u.name, m.role, pm.role FROM memberships m
               JOIN users u ON u.id = m.user_id
               LEFT JOIN project_memberships pm ON pm.project_id = $1 AND pm.user_id = m.user_id
              WHERE m.org_id = $2 ORDER BY u.email",
            &[&project_id, &access.org_id],
        )
        .await?;
    let members: Vec<Value> = rows
        .iter()
        .map(|r| {
            let org = Role::parse(r.get(3)).unwrap_or(Role::Viewer);
            let project = r.get::<_, Option<&str>>(4).and_then(Role::parse);
            json!({
                "user_id": r.get::<_, i64>(0),
                "email": r.get::<_, String>(1),
                "name": r.get::<_, String>(2),
                "org_role": org,
                "project_role": project,
                "role": Role::on_project(org, project),
                // Les propriétaires et administrateurs de l'organisation gardent leur rôle partout.
                "fixed": org >= Role::Admin,
            })
        })
        .collect();
    Ok(Json(json!({ "members": members })))
}

/// Rôle propre à un projet.
#[derive(Deserialize, ToSchema)]
pub struct MemberRole {
    /// admin, member, viewer, none ; absent ou null : le rôle de l'organisation s'applique.
    #[serde(default)]
    #[schema(value_type = Option<Role>)]
    role: Option<String>,
}

/// `PUT /projects/{project}/members/{user}` : rôle propre au projet, ou retour au rôle de
/// l'organisation (`role: null`).
#[utoipa::path(
    put,
    path = "/projects/{project_id}/members/{user_id}",
    operation_id = "admin_set_member",
    tag = "projets",
    summary = "Donner un rôle sur un projet",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("user_id" = i64, Path, description = "Identifiant de l'utilisateur, membre de l'organisation"),
    ),
    request_body = MemberRole,
    responses(
        (status = 200, description = "Rôle propre et rôle effectif.", body = doc::MemberRoleSet),
        (status = 400, description = "Rôle inconnu, ou membre administrateur de l'organisation (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []))
)]
pub async fn set_member(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, user_id)): Path<(i64, i64)>,
    super::JsonBody(body): super::JsonBody<MemberRole>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access = authz::check(
        &**client,
        &principal,
        On::Project(project_id),
        Permission::ManageMembers,
        Resource::User(user_id),
    )
    .await?;
    let role = match body.role.as_deref() {
        None => None,
        Some(text) => match Role::parse(text) {
            Some(role @ (Role::Admin | Role::Member | Role::Viewer | Role::None)) => Some(role),
            _ => return Err(AppError::bad("Rôle de projet : admin, member, viewer ou none.")),
        },
    };
    let tx = client.transaction().await?;
    // L'adhésion verrouillée, deux changements du même rôle passent l'un après l'autre ; le rôle
    // de projet est lu ensuite, par une nouvelle instruction, donc après le changement précédent :
    // l'« avant » écrit au journal est juste.
    let row = tx
        .query_opt(
            "SELECT role FROM memberships WHERE org_id = $1 AND user_id = $2 FOR UPDATE",
            &[&access.org_id, &user_id],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let org_role = Role::parse(row.get(0)).unwrap_or(Role::Viewer);
    if org_role >= Role::Admin {
        return Err(AppError::bad(
            "Un propriétaire ou administrateur de l'organisation garde son rôle sur tous ses projets.",
        ));
    }
    let before: Option<String> = tx
        .query_opt(
            "SELECT role FROM project_memberships WHERE project_id = $1 AND user_id = $2",
            &[&project_id, &user_id],
        )
        .await?
        .map(|r| r.get(0));
    match role {
        Some(role) => {
            tx.execute(
                "INSERT INTO project_memberships (project_id, user_id, role) VALUES ($1, $2, $3)
                 ON CONFLICT (project_id, user_id) DO UPDATE SET role = EXCLUDED.role",
                &[&project_id, &user_id, &role.name()],
            )
            .await?;
        }
        None => {
            tx.execute(
                "DELETE FROM project_memberships WHERE project_id = $1 AND user_id = $2",
                &[&project_id, &user_id],
            )
            .await?;
        }
    }
    let after = role.map(Role::name);
    if before.as_deref() != after {
        let entry = access
            .audit("member.update")
            .target("user", user_id)
            .before(json!({ "project_role": before }))
            .after(json!({ "project_role": after }));
        audit::record(&*tx, entry).await?;
    }
    tx.commit().await?;
    let effective = Role::on_project(org_role, role);
    Ok(Json(json!({ "user_id": user_id, "project_role": after, "role": effective })))
}
