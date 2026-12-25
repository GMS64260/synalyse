//! Projets, jetons d'API et import d'événements datés. `admin` gère les jetons d'organisation avec
//! les mêmes fonctions (`tokens`, `add_token`, `drop_token`).

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tokio_postgres::error::SqlState;
use tokio_postgres::{GenericClient, Row};
use utoipa::ToSchema;

use super::doc;
use crate::AppState;
use crate::audit;
use crate::auth::{self, Principal, Scope, Target};
use crate::authz::{self, Access, On, Permission, Resource, Role};
use crate::error::{AppError, ErrorBody};
use crate::exempt;
use crate::geoip::Place;
use crate::ids;
use crate::ingest::exclusion::{self, Network};
use crate::ingest::{self, RawEvent};
use crate::metrics;
use crate::recording::{RecordingPatch, RecordingSettings};
use crate::share;
use crate::ua;

const PROJECT_COLUMNS: &str = "id, org_id, name, public_key, timezone, domains, created_at, settings, matomo_site_id, \
                               audience_retention_days, exempt_mode";

/// Projet tel que le rend l'API. `admin` : l'appelant administre le projet, et voit donc ses
/// adresses exclues (celles de l'équipe) ; null pour les autres.
fn project_json(state: &AppState, row: &Row, admin: bool) -> Value {
    let settings: Value = row.get(7);
    let excluded = || exclusion::from_settings(&settings).iter().map(ToString::to_string).collect::<Vec<_>>();
    json!({
        "id": row.get::<_, i64>(0),
        "org_id": row.get::<_, i64>(1),
        "name": row.get::<_, String>(2),
        "public_key": row.get::<_, String>(3),
        "tracker_url": state.config.tracker_url(),
        "timezone": row.get::<_, String>(4),
        "domains": row.get::<_, Vec<String>>(5),
        "created_at": row.get::<_, DateTime<Utc>>(6),
        "recording": RecordingSettings::from_settings(&settings),
        "matomo_site_id": row.get::<_, Option<i32>>(8),
        "audience_retention_days": row.get::<_, i32>(9),
        "exempt_mode": row.get::<_, bool>(10),
        "geoip": state.geoip.credit(),
        "excluded_ips": admin.then(excluded),
    })
}

/// L'appelant, dont l'accès au projet est déjà vérifié, l'administre-t-il ? Il en voit alors les
/// adresses exclues.
fn administers(access: &Access, principal: &Principal) -> bool {
    match principal {
        Principal::User { .. } => access.role.is_some_and(|role| role.allows(Permission::AdminProject)),
        Principal::Token { scope, .. } => authz::token_allows(*scope, Permission::AdminProject),
    }
}

/// Avant et après d'un réglage, tels que le journal d'audit les garde : le nombre d'adresses exclues
/// et le fait qu'elles changent, jamais leur valeur (celles de l'équipe y resteraient des années).
fn audited(mut before: Value, mut after: Value) -> (Value, Value) {
    if before[exclusion::SETTING] != after[exclusion::SETTING] {
        for (side, changed) in [(&mut before, false), (&mut after, true)] {
            let count = side[exclusion::SETTING].as_array().map_or(0, Vec::len);
            side[exclusion::SETTING] = json!({ "count": count, "changed": changed });
        }
    }
    (before, after)
}

fn clean_name(name: &str) -> Result<String, AppError> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(100).collect();
    if name.is_empty() { Err(AppError::bad("Le nom est obligatoire.")) } else { Ok(name) }
}

fn clean_timezone(timezone: &str) -> Result<String, AppError> {
    timezone.parse::<Tz>().map(|tz| tz.name().to_string()).map_err(|_| AppError::bad("Fuseau horaire inconnu."))
}

/// Refuse un fuseau que PostgreSQL ne connaît pas, hors de toute transaction. Les rapports rangent les
/// visites par jour avec ses règles, et certaines installations n'ont pas les anciens noms
/// (`Asia/Calcutta`) : ce site n'aurait aucun rapport, et ferait échouer l'aperçu de tous les autres.
async fn check_timezone(client: &impl GenericClient, timezone: &str) -> Result<(), AppError> {
    match client.query_one("SELECT now() AT TIME ZONE $1::text", &[&timezone]).await {
        Ok(_) => Ok(()),
        Err(error) if error.code() == Some(&SqlState::INVALID_PARAMETER_VALUE) => {
            Err(AppError::bad("Fuseau horaire inconnu de la base de données."))
        }
        Err(error) => Err(error.into()),
    }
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

/// Adresses exclues, remises en forme et sans doublon : « 203.0.113.7/24 » devient « 203.0.113.0/24 ».
fn clean_exclusions(raw: &[String]) -> Result<Vec<String>, AppError> {
    let entries: Vec<&str> = raw.iter().map(|text| text.trim()).filter(|text| !text.is_empty()).collect();
    if entries.len() > exclusion::MAX {
        return Err(AppError::bad(format!("Au plus {} adresses exclues.", exclusion::MAX)));
    }
    let mut out: Vec<String> = Vec::new();
    for text in entries {
        let network = Network::parse(text).ok_or_else(|| {
            AppError::bad(format!(
                "Adresse exclue invalide : {}. Exemples : 203.0.113.7, 203.0.113.0/24, 2001:db8:1:2::/64.",
                ingest::clip(text, 64)
            ))
        })?;
        let text = network.to_string();
        if !out.contains(&text) {
            out.push(text);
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
    security(
        ("session" = []),
        ("jeton_organisation" = ["read"]),
        ("jeton_organisation" = ["read_personal"]),
        ("jeton_organisation" = ["admin"]),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Org(org_id), Permission::ReadOrganization, Resource::None).await?;
    let rows = client
        .query(
            &format!("SELECT {PROJECT_COLUMNS} FROM {OPEN_PROJECTS} ORDER BY name, id"),
            &[&org_id, &opens_all(&access), &access.user_id()],
        )
        .await?;
    Ok(Json(json!({ "projects": rows.iter().map(|row| project_json(&state, row, false)).collect::<Vec<_>>() })))
}

/// Projets actifs d'une organisation que l'appelant peut ouvrir, à placer après `FROM`. Paramètres :
/// l'organisation, `opens_all`, l'utilisateur. L'accès vient d'un `authz::check` réussi sur elle.
pub(super) const OPEN_PROJECTS: &str = "projects p WHERE org_id = $1 AND archived_at IS NULL
    AND ($2 OR NOT EXISTS (SELECT 1 FROM project_memberships pm
                            WHERE pm.project_id = p.id AND pm.user_id = $3 AND pm.role = 'none'))";

/// Aucun projet de l'organisation n'est fermé à ses administrateurs, ni à un jeton, qui n'a pas de rôle.
pub(super) fn opens_all(access: &Access) -> bool {
    access.role.is_none_or(|role| role >= Role::Admin)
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
    /// Mesure sans bandeau de consentement ; vrai par défaut. Faux : c'est à vous d'obtenir l'accord du
    /// visiteur avant de charger le traceur, Synalyse ne le demande pas (`docs/sans-bandeau.md` du dépôt).
    #[serde(default = "enabled")]
    #[schema(default = true)]
    exempt_mode: bool,
}

/// Un nouveau site mesure sans bandeau : les autres finalités se choisissent, elles ne se subissent pas.
fn enabled() -> bool {
    true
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
    security(("session" = []), ("jeton_organisation" = ["admin"]))
)]
pub async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
    super::JsonBody(body): super::JsonBody<NewProject>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Org(org_id), Permission::CreateProject, Resource::None).await?;
    let name = clean_name(&body.name)?;
    let timezone = clean_timezone(body.timezone.as_deref().unwrap_or("UTC"))?;
    let domains = clean_domains(&body.domains)?;
    check_timezone(&**client, &timezone).await?;
    let tx = client.transaction().await?;
    let row = tx
        .query_one(
            &format!(
                "INSERT INTO projects (org_id, name, public_key, timezone, domains, exempt_mode)
                 VALUES ($1, $2, $3, $4, $5, $6) RETURNING {PROJECT_COLUMNS}"
            ),
            &[&org_id, &name, &ids::random_public_key(), &timezone, &domains, &body.exempt_mode],
        )
        .await?;
    let id: i64 = row.get(0);
    let entry = access
        .audit("project.create")
        .project(Some(id))
        .target("project", id)
        .after(json!({ "name": name, "timezone": timezone, "domains": domains, "exempt_mode": body.exempt_mode }));
    audit::record(&*tx, entry).await?;
    tx.commit().await?;
    Ok(Json(project_json(&state, &row, true)))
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
    let mut project = project_json(&state, &row, administers(&access, &principal));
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
    /// Conservation des visites détaillées, de 1 à 800 jours ; 760 au plus en mode sans bandeau.
    #[serde(default)]
    audience_retention_days: Option<i32>,
    /// Mesure sans bandeau de consentement (`docs/sans-bandeau.md` du dépôt). Vrai : aucun identifiant,
    /// aucune campagne ni aucune propriété d'action n'est plus gardé, et ce qui a été reçu avant ne se lit
    /// plus que selon ces règles. Faux : tout ce qui est gardé devient lisible, par filtre, canal et heure,
    /// et c'est à vous d'obtenir l'accord du visiteur avant de charger le traceur.
    #[serde(default)]
    exempt_mode: Option<bool>,
    /// Adresses IP et réseaux dont les envois publics ne sont pas comptés : postes de l'équipe,
    /// contrôles de disponibilité (50 au plus ; « 203.0.113.7 », « 2001:db8:1:2::/64 »). La liste
    /// remplace la précédente. L'import n'est pas concerné.
    #[serde(default)]
    excluded_ips: Option<Vec<String>>,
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
    super::JsonBody(body): super::JsonBody<ProjectPatch>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::AdminProject, Resource::None).await?;
    let name = body.name.as_deref().map(clean_name).transpose()?;
    let timezone = body.timezone.as_deref().map(clean_timezone).transpose()?;
    let domains = body.domains.as_deref().map(clean_domains).transpose()?;
    let exclusions = body.excluded_ips.as_deref().map(clean_exclusions).transpose()?;
    let matomo_site_id = body.matomo_site_id.flatten();
    if matomo_site_id.is_some_and(|id| id <= 0) {
        return Err(AppError::bad("L’identifiant Matomo doit être un entier positif."));
    }
    if body.audience_retention_days.is_some_and(|days| !(1..=800).contains(&days)) {
        return Err(AppError::bad("La conservation des visites détaillées doit aller de 1 à 800 jours."));
    }
    if let Some(timezone) = &timezone {
        check_timezone(&**client, timezone).await?;
    }
    let tx = client.transaction().await?;
    // Un réglage absent de la requête garde sa valeur : on part de ce qui est en base.
    let before = tx
        .query_one(&format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id = $1 FOR UPDATE"), &[&project_id])
        .await?;
    if body.exempt_mode.unwrap_or_else(|| before.get(10))
        && body.audience_retention_days.unwrap_or_else(|| before.get(9)) > exempt::MAX_RETENTION_DAYS
    {
        return Err(AppError::bad(
            "Sans bandeau de consentement, les visites détaillées se gardent 760 jours (25 mois) au plus.",
        ));
    }
    let mut settings = serde_json::Map::new();
    if let Some(patch) = &body.recording {
        let merged = RecordingSettings::from_settings(&before.get::<_, Value>(7)).patched(patch);
        settings.insert("recording".into(), serde_json::to_value(merged).expect("réglages sérialisables"));
    }
    if let Some(exclusions) = exclusions {
        settings.insert(exclusion::SETTING.into(), json!(exclusions));
    }
    let row = tx
        .query_one(
            &format!(
                "UPDATE projects SET name = COALESCE($2, name), timezone = COALESCE($3, timezone),
                        domains = COALESCE($4, domains),
                        settings = settings || $5::jsonb,
                        matomo_site_id = CASE WHEN $6 THEN $7 ELSE matomo_site_id END,
                        audience_retention_days = COALESCE($8, audience_retention_days),
                        exempt_mode = COALESCE($9, exempt_mode)
                  WHERE id = $1 RETURNING {PROJECT_COLUMNS}"
            ),
            &[
                &project_id,
                &name,
                &timezone,
                &domains,
                &Value::Object(settings),
                &body.matomo_site_id.is_some(),
                &matomo_site_id,
                &body.audience_retention_days,
                &body.exempt_mode,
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
    let shown = |row: &Row| (row.get::<_, String>("name"), row.get::<_, String>("timezone"));
    if shown(&row) != shown(&before) && share::shows(&*tx, project_id).await? {
        share::retain(&*tx, &principal, &access).await?;
    }
    if row.get::<_, bool>(10) != before.get::<_, bool>(10) {
        share::cut(&*tx, &access, share::Cut::Mode(project_id)).await?;
    }
    let after = project_json(&state, &row, true);
    let (old, new) = audited(project_json(&state, &before, true), after.clone());
    let entry = access.audit("project.update").target("project", project_id).changes(&old, &new);
    if entry.after.as_ref().is_some_and(|a| a.as_object().is_some_and(|m| !m.is_empty())) {
        audit::record(&*tx, entry).await?;
    }
    tx.commit().await?;
    state.projects.invalidate();
    Ok(Json(after))
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}",
    operation_id = "projects_delete",
    tag = "projets",
    summary = "Supprimer un projet et ses données",
    description = "Le site se ferme aussitôt : plus rien n'y est reçu ni lu, et ses jetons ne servent plus. Une \
                   tâche de fond efface ensuite ses visites, ses personnes, ses enregistrements, ses archives et \
                   ses réglages, en moins de deux heures pour un site ordinaire. Rien ne permet d'y revenir ; les \
                   sauvegardes déjà faites gardent ces données jusqu'à leur propre suppression. Le journal d'audit \
                   garde la demande (`project.delete`) et la fin de l'effacement (`project.erase`). Réservé aux \
                   propriétaires de l'organisation ; aucun jeton ne le permet.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    responses((status = 200, description = "Site fermé, effacement en cours.", body = doc::Deleted)),
    security(("session" = []))
)]
pub async fn delete(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::DeleteProject, Resource::None).await?;
    let tx = client.transaction().await?;
    let row = tx
        .query_opt(
            "UPDATE projects SET archived_at = now() WHERE id = $1 AND archived_at IS NULL RETURNING name, domains",
            &[&project_id],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let before = json!({ "name": row.get::<_, String>(0), "domains": row.get::<_, Vec<String>>(1) });
    audit::record(&*tx, access.audit("project.delete").target("project", project_id).before(before)).await?;
    tx.commit().await?;
    state.projects.invalidate();
    Ok(Json(json!({ "deleted": project_id })))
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
    Ok(Json(tokens(&**client, Target::Project(project_id)).await?))
}

/// Jetons actifs d'un projet, ou d'une organisation.
pub(super) async fn tokens(client: &impl GenericClient, target: Target) -> Result<Value, AppError> {
    let (project, org) = target.columns();
    let rows = client
        .query(
            "SELECT t.id, t.name, t.scope, t.created_at, t.last_used_at, u.email FROM api_tokens t
               LEFT JOIN users u ON u.id = t.created_by
              WHERE (t.project_id = $1 OR t.org_id = $2) AND t.revoked_at IS NULL ORDER BY t.id",
            &[&project, &org],
        )
        .await?;
    // L'auteur de chaque jeton : un jeton survit au rôle de qui l'a créé.
    Ok(json!({ "tokens": rows.iter().map(|r| json!({
        "id": r.get::<_, i64>(0), "name": r.get::<_, String>(1), "scope": r.get::<_, String>(2),
        "created_at": r.get::<_, DateTime<Utc>>(3), "last_used_at": r.get::<_, Option<DateTime<Utc>>>(4),
        "created_by": r.get::<_, Option<String>>(5),
    })).collect::<Vec<_>>() }))
}

/// Jeton à créer.
#[derive(Deserialize, ToSchema)]
pub struct NewToken {
    name: String,
    #[schema(value_type = doc::Scope)]
    scope: String,
    /// Jeton de lettres et de chiffres seulement (`synm…`), pour les clients hérités de Matomo ;
    /// portée `read` seulement, sur un projet.
    #[serde(default)]
    matomo_compatible: bool,
}

impl NewToken {
    /// Jeton demandé en ligne de commande.
    pub fn new(name: &str, scope: &str) -> Self {
        Self { name: name.to_string(), scope: scope.to_string(), matomo_compatible: false }
    }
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
    super::JsonBody(body): super::JsonBody<NewToken>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project_id), Permission::ManageTokens, Resource::None).await?;
    let tx = client.transaction().await?;
    let created =
        add_token(&*tx, access.audit("token.create"), access.user_id(), Target::Project(project_id), body).await?;
    tx.commit().await?;
    Ok(Json(created))
}

/// Crée un jeton de projet ou d'organisation, et son entrée au journal, dans la transaction reçue.
/// `author` : None pour la ligne de commande.
pub async fn add_token(
    tx: &impl GenericClient,
    entry: audit::Entry,
    author: Option<i64>,
    target: Target,
    body: NewToken,
) -> Result<Value, AppError> {
    let name = clean_name(&body.name)?;
    let scope = Scope::parse(&body.scope)
        .ok_or_else(|| AppError::bad("Portée inconnue : read, read_personal, ingest, erase ou admin."))?;
    if body.matomo_compatible && scope != Scope::Read {
        return Err(AppError::bad("Un jeton compatible Matomo ne lit que les analyses (portée read)."));
    }
    if body.matomo_compatible && matches!(target, Target::Org(_)) {
        return Err(AppError::bad("Un jeton compatible Matomo se crée sur un site, pas sur l'organisation."));
    }
    // Certains clients hérités n’acceptent que les chiffres et les lettres.
    let prefix = if body.matomo_compatible { "synm" } else { "syn_" };
    let token = format!("{prefix}{}", ids::random_token());
    let (project, org) = target.columns();
    let row = tx
        .query_one(
            "INSERT INTO api_tokens (project_id, org_id, name, scope, token_hash, created_by)
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
            &[&project, &org, &name, &body.scope, &auth::token_hash(&token).as_slice(), &author],
        )
        .await?;
    let id: i64 = row.get(0);
    // Le nom et la portée, jamais la valeur du jeton.
    let entry = entry.target("token", id).after(json!({
        "name": name,
        "scope": body.scope,
        "matomo_compatible": body.matomo_compatible,
    }));
    audit::record(tx, entry).await?;
    Ok(json!({ "id": id, "name": name, "scope": body.scope, "token": token }))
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
    let revoked = drop_token(&*tx, access.audit("token.revoke"), Target::Project(project_id), token_id).await?;
    tx.commit().await?;
    Ok(Json(revoked))
}

/// Révoque un jeton de ce projet ou de cette organisation, avec son entrée au journal.
pub(super) async fn drop_token(
    tx: &impl GenericClient,
    entry: audit::Entry,
    target: Target,
    token_id: i64,
) -> Result<Value, AppError> {
    let (project, org) = target.columns();
    let row = tx
        .query_opt(
            "UPDATE api_tokens SET revoked_at = now()
              WHERE id = $1 AND (project_id = $2 OR org_id = $3) AND revoked_at IS NULL
             RETURNING name, scope",
            &[&token_id, &project, &org],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let before = json!({ "name": row.get::<_, String>(0), "scope": row.get::<_, String>(1) });
    audit::record(tx, entry.target("token", token_id).before(before)).await?;
    Ok(json!({ "revoked": token_id }))
}

/// Événement daté à importer : les champs du traceur (`t`, `n`, `u`, `r`, `ti`, `p`), plus son
/// instant et son visiteur. Des propriétés (`p`) ou des traits de plus de 64 Kio de JSON sont
/// abandonnés, l'événement est gardé.
// `p` et `traits` restent du texte emprunté au corps jusqu'à la construction de leur événement
// (`raw_object`) : l'arbre JSON d'un objet coûte plusieurs fois sa taille, hors du budget.
#[derive(Deserialize, ToSchema)]
pub struct ImportEvent<'a> {
    /// Horodatage Unix en millisecondes.
    ts: i64,
    /// Identifiant du visiteur dans le système d'origine, différent pour chaque personne et tiré au
    /// hasard ; il est haché, jamais stocké. Un numéro de client ou une adresse e-mail se retrouverait
    /// en essayant toutes les valeurs.
    visitor: String,
    /// Identifiant d'utilisateur connu du site : le visiteur est alors un utilisateur identifié.
    #[serde(default)]
    user: Option<String>,
    #[serde(default, borrow)]
    #[schema(value_type = Option<Object>)]
    traits: Option<&'a RawValue>,
    /// Groupes de la personne au moment de l'événement : la clé de chacun, par type (`{"entreprise": "42"}`), cinq types au
    /// plus par site.
    #[serde(default, borrow)]
    #[schema(value_type = Option<Object>)]
    groups: Option<&'a RawValue>,
    /// Propriétés à poser sur ces groupes, par type (`{"entreprise": {"offre": "pro"}}`).
    #[serde(default, borrow)]
    #[schema(value_type = Option<Object>)]
    group_traits: Option<&'a RawValue>,
    #[serde(default)]
    ua: Option<String>,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    screen_w: Option<i32>,
    /// Pays de la visite, en deux lettres (`FR`), si vous le connaissez : l'import ne reçoit pas d'adresse IP.
    #[serde(default)]
    country: Option<String>,
    /// Région et ville, gardées avec un pays seulement.
    #[serde(default)]
    region: Option<String>,
    #[serde(default)]
    city: Option<String>,
    /// Identifiant de l'événement (UUID), pour un import qui a les siens ; sinon un identifiant
    /// déterministe est calculé. Rejouer un import ne double pas ses événements.
    #[serde(default)]
    uuid: Option<String>,
    /// Type : « pageview » (défaut) ou « event ».
    #[serde(default)]
    t: Option<String>,
    /// Nom de l'événement personnalisé.
    #[serde(default)]
    n: Option<String>,
    /// URL complète de la page.
    u: String,
    /// Référent.
    #[serde(default)]
    r: Option<String>,
    /// Titre de la page.
    #[serde(default)]
    ti: Option<String>,
    /// Propriétés libres.
    #[serde(default, borrow)]
    #[schema(value_type = Option<Object>)]
    p: Option<&'a RawValue>,
    /// Ancienneté de l'événement en millisecondes au moment de l'envoi (sans effet à l'import).
    #[serde(default)]
    o: Option<u64>,
}

/// Texte JSON d'un objet emprunté au corps, analysé s'il ne dépasse pas la taille lue au plus ;
/// vrai en second s'il a été abandonné : trop long, ou refusé par l'analyse (nombre hors bornes,
/// imbrication de plus de 128 niveaux).
fn raw_object(raw: Option<&RawValue>) -> (Option<Value>, bool) {
    match raw {
        None => (None, false),
        Some(raw) if raw.get().len() > ingest::normalize::MAX_RAW_PROPS_BYTES => (None, true),
        Some(raw) => match serde_json::from_str(raw.get()) {
            Ok(value) => (Some(value), false),
            Err(_) => (None, true),
        },
    }
}

/// Longueur au plus du message de serde repris dans un refus : il peut citer la valeur fautive en
/// entier, et la réponse ne doit pas être une copie amplifiée du corps.
const REFUSAL_DETAIL_CHARS: usize = 200;

/// Refus d'un JSON d'import : illisible (400) ou de forme inattendue (422), comme les refus des
/// autres routes ; avec le rang de l'événement fautif (à partir de 1) quand il est connu. La ligne
/// et la colonne citées sont alors celles du texte de cet événement.
fn json_refusal(error: &serde_json::Error, rank: Option<usize>) -> AppError {
    let mut detail: String = error.to_string().chars().take(REFUSAL_DETAIL_CHARS).collect();
    if detail.len() < error.to_string().len() {
        detail.push('…');
    }
    let at = rank.map(|rank| format!("événement n° {rank} : ")).unwrap_or_default();
    match error.classify() {
        serde_json::error::Category::Data => AppError::InvalidBody(format!("JSON de forme inattendue, {at}{detail}")),
        _ => AppError::bad(format!("JSON illisible, {at}{detail}")),
    }
}

/// Identifiant déterministe d'un événement importé : même visiteur, même utilisateur, même instant,
/// même nom et même adresse donnent le même uuid, quel que soit le fuseau du site. En mode sans
/// bandeau, `user` est vide : l'utilisateur, que le site ne garde pas, s'y retrouverait par essais.
fn import_uuid(project_id: i64, visitor: &str, user: &str, ts: i64, event: &ingest::CanonicalEvent) -> ids::Uuid {
    ids::uuid_v8(&[
        b"synalyse:import",
        &project_id.to_be_bytes(),
        visitor.as_bytes(),
        user.as_bytes(),
        &ts.to_be_bytes(),
        event.name.as_bytes(),
        event.host.as_bytes(),
        event.path.as_bytes(),
    ])
}

/// Lot d'événements datés.
// La liste est lue d'abord comme des morceaux du corps, puis chaque événement à son tour : aucun
// arbre JSON de tout l'appel n'est construit.
#[derive(Deserialize, ToSchema)]
pub struct Import<'a> {
    /// 5 000 événements au plus.
    #[serde(borrow)]
    #[schema(value_type = Vec<ImportEvent>)]
    events: Events<'a>,
}

/// Événements d'un appel, empruntés au corps : `IMPORT_MAX` gardés au plus, les suivants seulement
/// comptés (une liste de millions de petits éléments ne construit pas un vecteur à leur mesure).
struct Events<'a> {
    kept: Vec<&'a RawValue>,
    total: usize,
}

impl<'de: 'a, 'a> Deserialize<'de> for Events<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Bounded<'a>(std::marker::PhantomData<&'a ()>);
        impl<'de: 'a, 'a> serde::de::Visitor<'de> for Bounded<'a> {
            type Value = Events<'a>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("une liste d'événements")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Events<'a>, A::Error> {
                let mut kept = Vec::new();
                while kept.len() < IMPORT_MAX {
                    match seq.next_element::<&'de RawValue>()? {
                        Some(raw) => kept.push(raw),
                        None => return Ok(Events { total: kept.len(), kept }),
                    }
                }
                let mut total = kept.len();
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                    total += 1;
                }
                Ok(Events { kept, total })
            }
        }
        deserializer.deserialize_seq(Bounded(std::marker::PhantomData))
    }
}

const IMPORT_MAX: usize = 5000;
/// Pas de réservation des événements d'un import pendant leur construction.
const IMPORT_RESERVE_STEP: usize = 256 << 10;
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
    let allowed = async {
        let client = state.pool.get().await?;
        authz::check(&**client, principal, On::Project(project_id), Permission::Ingest, Resource::None).await?;
        Ok::<_, AppError>(())
    };
    if let Err(error) = allowed.await {
        return Err(unread(body)(error));
    }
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
    // La liste, puis la forme de chaque événement, avant d'en construire un seul : un appel refusé
    // (400, 422) ne compte rien.
    let list = serde_json::from_slice::<Import<'_>>(&bytes).map_err(|e| fail(json_refusal(&e, None)))?;
    if list.events.total > IMPORT_MAX {
        return Err(fail(AppError::bad(format!("Au plus {IMPORT_MAX} événements par appel."))));
    }
    let items = list
        .events
        .kept
        .iter()
        .enumerate()
        .map(|(i, raw)| serde_json::from_str::<ImportEvent<'_>>(raw.get()).map_err(|e| (i, e)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|(i, e)| fail(json_refusal(&e, Some(i + 1))))?;
    drop(list);
    // Lus à ce moment seulement : un réglage changé pendant l'envoi du corps s'applique.
    let row = async {
        let client = state.pool.get().await?;
        let sql = "SELECT timezone, domains, exempt_mode FROM projects WHERE id = $1 AND archived_at IS NULL";
        client.query_opt(sql, &[&project_id]).await?.ok_or(AppError::NotFound)
    };
    let row = row.await.map_err(fail)?;
    let timezone: String = row.get(0);
    let project = std::sync::Arc::new(ingest::Project {
        id: project_id,
        tz: timezone.parse().unwrap_or(chrono_tz::UTC),
        domains: row.get(1),
        recording: RecordingSettings::default(),
        excluded: Vec::new(),
        exempt: row.get(2),
    });

    // Dates plausibles seulement : un mois absent est demandé à la tâche « partitions », et un
    // instant libre (an 1, an 9999) en ferait demander à volonté. Un événement hors bornes, ou dont
    // l'uuid est illisible, compte comme refusé. Envoi serveur authentifié : jamais d'empreinte,
    // le visiteur est un identifiant stable. Des événements qui ne tiendraient jamais dans le
    // budget : 413 dès qu'ils le dépassent, un nouvel essai n'y changerait rien.
    let earliest = DateTime::<Utc>::from_timestamp(IMPORT_EARLIEST, 0).expect("1er janvier 2000");
    let latest = Utc::now() + chrono::Duration::days(1);
    let budget = crate::admission::budget();
    let ceiling = budget.ceiling(crate::admission::Class::Bulk);
    let total = items.len();
    // Tenus ensemble jusqu'à la fin de la boucle : le corps, la liste des événements lus (leurs
    // textes restent dans le corps, sauf ceux qui ont des échappements), la liste des événements
    // construits, allouée d'emblée, et ce que chacun possède. Un appel dont le tout dépasserait
    // la part des envois en gros : 413.
    let slots = total * std::mem::size_of::<ingest::CanonicalEvent>();
    let base = bytes.len() + total * std::mem::size_of::<ImportEvent<'_>>() + slots;
    let (mut need, mut refused, mut dropped) = (0usize, 0u64, 0u64);
    let mut saturated = false;
    let mut events = Vec::with_capacity(total);
    for item in items {
        let agent = ua::parse(item.ua.as_deref().unwrap_or(""));
        let ts = DateTime::<Utc>::from_timestamp_millis(item.ts).filter(|ts| (earliest..=latest).contains(ts));
        // Un uuid donné et illisible : refusé avant de construire l'événement (compté une fois).
        let given = match item.uuid.as_deref().map(|text| ids::Uuid::parse(text.trim())) {
            Some(None) => {
                refused += 1;
                continue;
            }
            Some(Some(uuid)) => Some(uuid),
            None => None,
        };
        let Some(ts) = ts else {
            refused += 1;
            continue;
        };
        // Des traits abandonnés ne sont pas comptés, comme `tr` en direct : seules les propriétés
        // le sont.
        let (traits, _) = raw_object(item.traits);
        let (p, props_dropped) = raw_object(item.p);
        let groups = ingest::normalize::groups(&project, raw_object(item.groups).0, raw_object(item.group_traits).0);
        let ctx = ingest::normalize::import_context(
            project.clone(),
            ts,
            &item.u,
            item.user.as_deref(),
            &item.visitor,
            traits,
            agent,
            item.lang.as_deref(),
            item.screen_w,
            item.country.as_deref().and_then(|code| Place::new(code, item.region.as_deref(), item.city.as_deref())),
            groups,
        );
        let raw = RawEvent { t: item.t, n: item.n, u: item.u, r: item.r, ti: item.ti, p, o: item.o };
        let Some((mut event, cleaned_away)) = ingest::normalize::build_event_uncounted(&ctx, ts, raw) else {
            refused += 1;
            continue;
        };
        dropped += u64::from(props_dropped || cleaned_away);
        event.uuid = Some(given.unwrap_or_else(|| {
            let user = item.user.as_deref().filter(|_| !project.exempt).unwrap_or("");
            import_uuid(project_id, &item.visitor, user, item.ts, &event)
        }));
        need += metrics::event_bytes(&event) - std::mem::size_of::<ingest::CanonicalEvent>();
        if base + need > ceiling {
            return Err(fail(AppError::TooLarge(
                "Événements trop lourds pour un appel : coupez l'import en appels plus petits.".into(),
            )));
        }
        // Budget plein en route : les événements construits sont lâchés, la suite est seulement
        // mesurée, pour répondre 413 plutôt que 503 à un appel qui ne tiendrait jamais.
        if saturated {
            continue;
        }
        // Réservé au fil de la construction, par pas qui ne dépassent pas le plafond : près de
        // lui, seul le manque est demandé.
        if base + need > held.bytes() {
            let step = (base + need - held.bytes()).max(IMPORT_RESERVE_STEP.min(ceiling.saturating_sub(held.bytes())));
            match budget.try_reserve_for(step, crate::admission::Class::Bulk) {
                Some(more) => held.merge(more),
                None => {
                    saturated = true;
                    events = Vec::new();
                    continue;
                }
            }
        }
        events.push(event);
    }
    if saturated {
        metrics::reject(metrics::Rejection::Saturated, 1);
        return Err(fail(crate::admission::full()));
    }
    drop(bytes);
    // La place réservée suit désormais les événements, pas le corps lu.
    held.shrink_to(slots + need);
    let written = state.writer.import(project_id, events, held).await.map_err(fail)?;
    drop(slot);
    // Comptés une fois l'appel écrit : un appel refusé (413, 503) puis rejoué ne compte qu'une fois.
    if refused > 0 {
        metrics::reject(metrics::Rejection::Import, refused);
    }
    if dropped > 0 {
        metrics::reject(metrics::Rejection::Properties, dropped);
    }
    let accepted = written.events + written.told;
    let rejected = total - accepted - written.duplicates;
    Ok(Json(json!({ "accepted": accepted, "rejected": rejected, "duplicates": written.duplicates })).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Propriétés et traits d'un import : analysés jusqu'à 64 Kio de JSON, abandonnés au-delà
    /// sans être lus, ou quand l'analyse les refuse.
    #[test]
    fn import_objects_are_read_within_a_bound() {
        let small = RawValue::from_string(r#"{"a":1}"#.into()).unwrap();
        assert_eq!(raw_object(Some(&*small)), (Some(json!({ "a": 1 })), false));
        let big = RawValue::from_string(format!(r#"{{"t":"{}"}}"#, "x".repeat(70 * 1024))).unwrap();
        assert_eq!(raw_object(Some(&*big)), (None, true));
        let huge_number = RawValue::from_string(r#"{"n":1e999}"#.into()).unwrap();
        assert_eq!(raw_object(Some(&*huge_number)), (None, true));
        assert_eq!(raw_object(None), (None, false));
    }

    /// Valeurs figées : une version qui les changerait compterait deux fois un import rejoué.
    #[test]
    fn import_ids_never_change() {
        let event = ingest::normalize::test_event(json!({}));
        let id = |user| import_uuid(7, "v", user, 1_700_000_000_000, &event);
        assert_eq!(Some(id("42")), ids::Uuid::parse("c7998ad6-0751-863c-be8e-8b264196fca7"));
        assert_eq!(
            Some(id("")),
            ids::Uuid::parse("19b04cf5-79c7-8cba-b6a2-5328cb80ccff"),
            "sans utilisateur, ou sans bandeau"
        );
    }

    /// Un JSON d'import illisible donne 400, de forme inattendue 422, que le défaut soit dans la
    /// liste ou dans un événement ; le refus nomme l'événement et ne recopie pas la valeur.
    #[test]
    fn import_json_refusals() {
        let syntax = serde_json::from_str::<Import<'_>>(r#"{"events":["#).err().unwrap();
        assert!(matches!(json_refusal(&syntax, None), AppError::BadRequest(_)));
        let shape = serde_json::from_str::<Import<'_>>(r#"{"evenements":[]}"#).err().unwrap();
        assert!(matches!(json_refusal(&shape, None), AppError::InvalidBody(_)));
        let event = serde_json::from_str::<ImportEvent<'_>>(r#"{"ts":"hier","visitor":"v","u":"https://a.test/"}"#)
            .err()
            .unwrap();
        let AppError::InvalidBody(message) = json_refusal(&event, Some(3412)) else { panic!("422 attendu") };
        assert!(message.contains("événement n° 3412"), "{message}");
        let long = format!(r#"{{"ts":"{}","visitor":"v","u":"https://a.test/"}}"#, "\u{85}".repeat(100_000));
        let event = serde_json::from_str::<ImportEvent<'_>>(&long).err().unwrap();
        let AppError::InvalidBody(message) = json_refusal(&event, Some(1)) else { panic!("422 attendu") };
        assert!(message.chars().count() < REFUSAL_DETAIL_CHARS + 60, "{} caractères", message.chars().count());
    }

    /// Une liste de plus de 5 000 éléments est comptée sans être gardée.
    #[test]
    fn import_lists_are_bounded() {
        let body = format!(r#"{{"events":[{}]}}"#, vec!["0"; IMPORT_MAX + 1000].join(","));
        let list = serde_json::from_str::<Import<'_>>(&body).unwrap();
        assert_eq!((list.events.kept.len(), list.events.total), (IMPORT_MAX, IMPORT_MAX + 1000));
        let list = serde_json::from_str::<Import<'_>>(r#"{"events":[{},{}]}"#).unwrap();
        assert_eq!((list.events.kept.len(), list.events.total), (2, 2));
    }

    /// Chaque champ d'un événement du traceur est aussi un champ de l'import : un champ ajouté au
    /// traceur sans l'être à l'import y serait ignoré sans erreur.
    #[test]
    fn import_events_carry_every_tracker_field() {
        use utoipa::PartialSchema;
        let fields = |schema: utoipa::openapi::RefOr<utoipa::openapi::schema::Schema>| match schema {
            utoipa::openapi::RefOr::T(utoipa::openapi::schema::Schema::Object(object)) => {
                object.properties.keys().cloned().collect::<Vec<_>>()
            }
            _ => panic!("objet attendu"),
        };
        let import = fields(ImportEvent::schema());
        for field in fields(RawEvent::schema()) {
            assert!(import.contains(&field), "champ « {field} » absent de l'import");
        }
    }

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
