//! Projets, jetons d'API et import d'événements datés.

use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_postgres::Row;

use crate::AppState;
use crate::auth::{self, Need, Principal, Scope};
use crate::error::AppError;
use crate::ids;
use crate::ingest::{self, RawEvent, VisitorContext, writer::Msg};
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

pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_org(&client, &principal, org_id, false).await?;
    let rows = client
        .query(
            &format!(
                "SELECT {PROJECT_COLUMNS} FROM projects WHERE org_id = $1 AND archived_at IS NULL ORDER BY name, id"
            ),
            &[&org_id],
        )
        .await?;
    Ok(Json(json!({ "projects": rows.iter().map(project_json).collect::<Vec<_>>() })))
}

#[derive(Deserialize)]
pub struct NewProject {
    name: String,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default)]
    domains: Vec<String>,
}

pub async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Path(org_id): Path<i64>,
    Json(body): Json<NewProject>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_org(&client, &principal, org_id, true).await?;
    let name = clean_name(&body.name)?;
    let timezone = clean_timezone(body.timezone.as_deref().unwrap_or("UTC"))?;
    let domains = clean_domains(&body.domains)?;
    let row = client
        .query_one(
            &format!(
                "INSERT INTO projects (org_id, name, public_key, timezone, domains) VALUES ($1, $2, $3, $4, $5)
                 RETURNING {PROJECT_COLUMNS}"
            ),
            &[&org_id, &name, &ids::random_public_key(), &timezone, &domains],
        )
        .await?;
    Ok(Json(project_json(&row)))
}

pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_project(&client, &principal, project_id, Need::Read).await?;
    let row =
        client.query_one(&format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id = $1"), &[&project_id]).await?;
    Ok(Json(project_json(&row)))
}

#[derive(Deserialize)]
pub struct ProjectPatch {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    timezone: Option<String>,
    #[serde(default)]
    domains: Option<Vec<String>>,
    #[serde(default)]
    recording: Option<RecordingPatch>,
    #[serde(default, deserialize_with = "matomo_site_id_patch")]
    matomo_site_id: Option<Option<i32>>,
    #[serde(default)]
    audience_retention_days: Option<i32>,
}

fn matomo_site_id_patch<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Option<i32>>, D::Error> {
    Option::deserialize(input).map(Some)
}

pub async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Json(body): Json<ProjectPatch>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_project(&client, &principal, project_id, Need::Admin).await?;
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
    // Un réglage absent de la requête garde sa valeur : on part de ce qui est en base.
    let recording = match &body.recording {
        Some(patch) => {
            let current: Value =
                client.query_one("SELECT settings FROM projects WHERE id = $1", &[&project_id]).await?.get(0);
            let merged = RecordingSettings::from_settings(&current).patched(patch);
            Some(serde_json::to_value(merged).expect("réglages sérialisables"))
        }
        None => None,
    };
    let row = client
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
    state.projects.invalidate();
    Ok(Json(project_json(&row)))
}

pub async fn list_tokens(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_project(&client, &principal, project_id, Need::Admin).await?;
    let rows = client
        .query(
            "SELECT id, name, scope, created_at, last_used_at FROM api_tokens
              WHERE project_id = $1 AND revoked_at IS NULL ORDER BY id",
            &[&project_id],
        )
        .await?;
    Ok(Json(json!({ "tokens": rows.iter().map(|r| json!({
        "id": r.get::<_, i64>(0), "name": r.get::<_, String>(1), "scope": r.get::<_, String>(2),
        "created_at": r.get::<_, DateTime<Utc>>(3), "last_used_at": r.get::<_, Option<DateTime<Utc>>>(4),
    })).collect::<Vec<_>>() })))
}

#[derive(Deserialize)]
pub struct NewToken {
    name: String,
    scope: String,
    #[serde(default)]
    matomo_compatible: bool,
}

/// Crée un jeton. Sa valeur n'est renvoyée qu'ici : seule son empreinte est conservée.
pub async fn create_token(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Json(body): Json<NewToken>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_project(&client, &principal, project_id, Need::Admin).await?;
    let name = clean_name(&body.name)?;
    let scope = Scope::parse(&body.scope).ok_or_else(|| AppError::bad("Portée inconnue : read, ingest ou admin."))?;
    if body.matomo_compatible && scope != Scope::Read {
        return Err(AppError::bad("Un jeton compatible Matomo doit être en lecture seule."));
    }
    // Certains clients hérités n’acceptent que les chiffres et les lettres.
    let prefix = if body.matomo_compatible { "synm" } else { "syn_" };
    let token = format!("{prefix}{}", ids::random_token());
    let created_by = principal.user_id().ok();
    let row = client
        .query_one(
            "INSERT INTO api_tokens (project_id, name, scope, token_hash, created_by) VALUES ($1, $2, $3, $4, $5) RETURNING id",
            &[&project_id, &name, &body.scope, &auth::token_hash(&token).as_slice(), &created_by],
        )
        .await?;
    Ok(Json(json!({ "id": row.get::<_, i64>(0), "name": name, "scope": body.scope, "token": token })))
}

pub async fn revoke_token(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, token_id)): Path<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_project(&client, &principal, project_id, Need::Admin).await?;
    let n = client
        .execute(
            "UPDATE api_tokens SET revoked_at = now() WHERE id = $1 AND project_id = $2 AND revoked_at IS NULL",
            &[&token_id, &project_id],
        )
        .await?;
    if n == 0 { Err(AppError::NotFound) } else { Ok(Json(json!({ "revoked": token_id }))) }
}

#[derive(Deserialize)]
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
fn import_uuid(project_id: i64, item: &ImportEvent, event: &ingest::IngestEvent) -> ids::Uuid {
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

#[derive(Deserialize)]
pub struct Import {
    events: Vec<ImportEvent>,
}

const IMPORT_MAX: usize = 5000;
/// Premier instant accepté par l'import : le 1er janvier 2000 à minuit UTC.
const IMPORT_EARLIEST: i64 = 946_684_800;

/// Import d'événements datés (reprise d'historique, jeux d'essai). La réponse n'arrive
/// qu'une fois les événements écrits. Les événements d'un même visiteur doivent être
/// envoyés dans l'ordre chronologique. Un mois sans partition donne 503 avec `Retry-After` :
/// la tâche « partitions » le crée, l'appel se rejoue tel quel (les doublons sont comptés,
/// pas réécrits).
pub async fn import(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Json(body): Json<Import>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    auth::authorize_project(&client, &principal, project_id, Need::Ingest).await?;
    if body.events.len() > IMPORT_MAX {
        return Err(AppError::bad(format!("Au plus {IMPORT_MAX} événements par appel.")));
    }
    let row = client.query_one("SELECT timezone, domains FROM projects WHERE id = $1", &[&project_id]).await?;
    drop(client);
    let timezone: String = row.get(0);
    let project = std::sync::Arc::new(ingest::Project {
        id: project_id,
        tz: timezone.parse().unwrap_or(chrono_tz::UTC),
        domains: row.get(1),
        recording: RecordingSettings::default(),
    });

    // Dates plausibles seulement : un mois absent est demandé à la tâche « partitions », et un
    // instant libre (an 1, an 9999) en ferait demander à volonté. Un événement hors bornes, ou dont
    // l'uuid est illisible, compte comme refusé.
    let earliest = DateTime::<Utc>::from_timestamp(IMPORT_EARLIEST, 0).expect("1er janvier 2000");
    let latest = Utc::now() + chrono::Duration::days(1);
    let mut events = Vec::with_capacity(body.events.len());
    for item in &body.events {
        let agent = ua::parse(item.ua.as_deref().unwrap_or(""));
        let ts = DateTime::<Utc>::from_timestamp_millis(item.ts).filter(|ts| (earliest..=latest).contains(ts));
        let built = ts.and_then(|ts| {
            let identity = ingest::stable_id(item.user.as_ref().map(|u| format!("u:{u}")).as_deref())
                .map(|d| ingest::canonical(&d));
            let ctx = VisitorContext {
                project: project.clone(),
                visitor: match &identity {
                    Some((d, _)) => ingest::stable_visitor(project_id, d),
                    None => ingest::stable_visitor(project_id, &format!("import:{}", item.visitor)),
                },
                fallbacks: [None, None],
                identified: identity.is_some(),
                user: identity.is_some(),
                traits: identity.as_ref().and(ingest::clean_traits(item.traits.clone())),
                distinct: identity.map(|(d, _)| d),
                agent,
                lang: item.lang.clone().filter(|l| l.len() <= 16),
                screen_w: item.screen_w.filter(|w| (1..=20_000).contains(w)),
            };
            let mut event = ingest::build_event(&ctx, ts, &item.event)?;
            event.uuid = Some(match &item.uuid {
                Some(text) => ids::Uuid::parse(text.trim())?,
                None => import_uuid(project_id, item, &event),
            });
            Some(event)
        });
        if let Some(event) = built {
            events.push(event);
        }
    }
    let (reply, done) = oneshot::channel();
    let slot =
        state.imports.clone().acquire_owned().await.map_err(|_| AppError::Internal("rédacteur arrêté".into()))?;
    state
        .writer
        .send(Msg::Import { project: project_id, events, reply, _slot: slot })
        .await
        .map_err(|_| AppError::Internal("rédacteur arrêté".into()))?;
    let written = done.await.map_err(|_| AppError::Internal("rédacteur arrêté".into()))??;
    let rejected = body.events.len() - written.events - written.duplicates;
    Ok(Json(json!({ "accepted": written.events, "rejected": rejected, "duplicates": written.duplicates })))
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
