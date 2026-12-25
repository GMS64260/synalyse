//! Description OpenAPI 3.1 de l'API, générée depuis le code (utoipa) et servie sans
//! authentification en `GET /api/v1/openapi.json`. Une copie est versionnée dans
//! `docs/openapi.json` ; un test vérifie qu'elle est à jour (`bin/dev openapi` la réécrit).
//!
//! Chaque gestionnaire de l'API porte son annotation `#[utoipa::path]`, avec une adresse
//! relative au préfixe [`PREFIX`], qui est ajouté ici. Les tests de ce module vérifient que toute
//! route du routeur est décrite et que toute opération décrite est une route, au même
//! gestionnaire (`operationId` = `module_fonction`), et que la sécurité annoncée correspond à la
//! permission que le gestionnaire demande à `authz::check`.
//!
//! Les réponses construites par `json!` sont décrites par les types de ce module, qui ne servent
//! qu'à la description ; les autres le sont par le type qui les écrit, à côté de leur gestionnaire.
//! La suite d'intégration valide chaque réponse JSON qu'elle reçoit contre le schéma annoncé,
//! propriété par propriété (`tests/openapi.mjs`).

// Types de description seulement : jamais construits, leurs champs jamais lus.
#![allow(dead_code)]

use std::sync::OnceLock;

use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use utoipa::openapi::schema::AdditionalProperties;
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::openapi::{ContentBuilder, Ref, RefOr, ResponseBuilder, Schema};
use utoipa::{IntoParams, Modify, OpenApi, ToSchema};

use super::stats::DayPoint;
use crate::analysis::funnel::{FunnelResult, StepDef};
use crate::analysis::walk::PathsResult;
use crate::authz::{self, Role};
use crate::error::ErrorCode;
use crate::recording::RecordingSettings;

/// Préfixe de l'API versionnée. Une version incompatible prendrait `/api/v2`, servie à côté de
/// celle-ci pendant la durée de dépréciation (`docs/api.md`).
pub const PREFIX: &str = "/api/v1";

#[derive(OpenApi)]
#[openapi(
    info(
        title = "API de Synalyse",
        description = "API JSON de l'interface et des intégrations de Synalyse : comptes, organisations, \
                       projets, jetons, mesure d'audience, objectifs, analyses, entonnoirs, personnes et \
                       enregistrements. Authentification par la session de l'interface (cookie \
                       `synalyse_session`) ou par un jeton d'API (`Authorization: Bearer syn_…`) limité à \
                       un projet, ou à ceux d'une organisation, et à une portée. Erreurs : `{\"error\": {\"code\", \"message\"}}`, codes \
                       stables. Pagination par curseur opaque (`cursor`, `limit`, `next_cursor`). \
                       Versions et dépréciation : `docs/api.md` du dépôt.",
        license(name = "AGPL-3.0-or-later", identifier = "AGPL-3.0-or-later"),
        // Version de l'API (préfixe /api/v1), pas celle du binaire, qui n'est pas publique.
        version = "1",
    ),
    paths(
        super::account::login,
        super::account::logout,
        super::account::me,
        super::admin::get_org,
        super::admin::update_org,
        super::admin::audit_log,
        super::admin::list_org_tokens,
        super::admin::create_org_token,
        super::admin::revoke_org_token,
        super::admin::list_support,
        super::admin::open_support,
        super::admin::close_support,
        super::admin::status,
        super::projects::list,
        super::projects::create,
        super::projects::get,
        super::projects::update,
        super::projects::delete,
        super::projects::list_tokens,
        super::projects::create_token,
        super::projects::revoke_token,
        super::admin::list_members,
        super::admin::set_member,
        super::projects::import,
        super::stats::summary,
        super::stats::breakdown,
        super::stats::realtime,
        super::stats::overview,
        super::goals::list,
        super::goals::create,
        super::goals::report,
        super::goals::update,
        super::goals::delete,
        super::cohorts::list,
        super::cohorts::create,
        super::cohorts::preview,
        super::cohorts::get,
        super::cohorts::update,
        super::cohorts::delete,
        super::cohorts::refresh,
        super::cohorts::arrange,
        super::insights::list,
        super::insights::create,
        super::insights::get,
        super::insights::update,
        super::insights::delete,
        super::insights::report,
        super::insights::preview,
        super::insights::next,
        super::insights::behind,
        super::insights::contrast,
        super::insights::events,
        super::insights::properties,
        super::insights::values,
        super::annotations::list,
        super::annotations::create,
        super::annotations::update,
        super::annotations::delete,
        super::dashboards::list,
        super::dashboards::create,
        super::dashboards::get,
        super::dashboards::update,
        super::dashboards::delete,
        super::dashboards::report,
        super::shares::list,
        super::shares::create,
        super::shares::update,
        super::shares::delete,
        super::shares::create_password,
        super::shares::delete_password,
        super::shares::approve,
        super::shares::disapprove,
        super::shared::get,
        super::shared::unlock,
        super::shared::report,
        super::product::list_funnels,
        super::product::create_funnel,
        super::product::preview_funnel,
        super::product::update_funnel,
        super::product::delete_funnel,
        super::product::funnel_report,
        super::product::paths,
        super::people::retention,
        super::people::list,
        super::people::get,
        super::people::events,
        super::person::update,
        super::person::merge,
        super::person::export,
        super::person::erase,
        super::person::erasures,
        super::groups::types,
        super::groups::rename,
        super::groups::retire,
        super::groups::list,
        super::groups::get,
        super::groups::update,
        super::groups::delete,
        super::groups::events,
        super::recordings::list,
        super::recordings::get,
        super::recordings::delete,
        super::recordings::events,
        openapi,
    ),
    components(schemas(ErrorCode)),
    modifiers(&Security, &Strict, &Prefix),
    tags(
        (name = "compte", description = "Connexion, déconnexion, compte courant."),
        (name = "organisations", description = "Réglages, journal d'audit, accès du support, état du service."),
        (name = "projets", description = "Projets (sites), membres et import d'événements datés."),
        (name = "jetons", description = "Jetons d'API d'un projet, ou de tous ceux d'une organisation."),
        (name = "audience", description = "Mesure d'audience : résumés, répartitions, temps réel."),
        (name = "objectifs", description = "Objectifs et leurs conversions."),
        (name = "analyses", description = "Tendances, entonnoirs, rétention, assiduité et cycle de vie : enregistrés ou calculés à la volée."),
        (name = "tableaux de bord", description = "Tableaux d'analyses, de textes et de liens."),
        (name = "notes", description = "Notes datées, montrées sous les graphiques."),
        (name = "partage", description = "Liens qui montrent un tableau ou une analyse sans compte."),
        (name = "analyse produit", description = "Entonnoirs, parcours et rétention."),
        (name = "personnes", description = "Visiteurs reconnus (consentement ou utilisateur identifié)."),
        (name = "groupes", description = "Entreprises, clubs ou équipes que le site donne à ses visites."),
        (name = "cohortes", description = "Personnes réunies par des règles, ou rangées dans une liste."),
        (name = "enregistrements", description = "Enregistrements de session."),
        (name = "description", description = "Cette description OpenAPI."),
    ),
)]
pub struct ApiDoc;

/// Schémas de sécurité : session de l'interface et jeton d'API. Les portées d'un jeton
/// (`read`, `read_personal`, `ingest`, `erase`, `admin`) figurent dans chaque exigence de sécurité :
/// plusieurs exigences d'une opération sont des alternatives.
struct Security;

impl Modify for Security {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::with_description(
                crate::auth::SESSION_COOKIE,
                "Session de l'interface, ouverte par POST /api/v1/auth/login (cookie HttpOnly, 30 jours).",
            ))),
        );
        components.add_security_scheme(
            "jeton",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .bearer_format("syn_…")
                    .description(Some(
                        "Jeton d'API (`Authorization: Bearer syn_…`) d'un projet, créé par POST \
                         /api/v1/projects/{project_id}/tokens, ou de tous les projets d'une organisation, \
                         créé par POST /api/v1/orgs/{org_id}/tokens. Portées : `read` (analyses), \
                         `read_personal` (analyses, personnes, enregistrements), `ingest` (import), \
                         `erase` (effacer une personne), `admin` (réglages du projet et jetons). Un jeton n'ouvre ni le compte, ni les \
                         rôles des membres.",
                    ))
                    .build(),
            ),
        );
        components.add_security_scheme(
            "jeton_organisation",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .bearer_format("syn_…")
                    .description(Some(
                        "Le même jeton d'API, quand il est celui d'une organisation : il en voit le nom et les \
                         projets, et en crée avec la portée `admin`. Jamais ses réglages, son journal d'audit, \
                         l'accès du support ni ses jetons. Un jeton de projet n'ouvre pas ces opérations.",
                    ))
                    .build(),
            ),
        );
    }
}

/// Ferme les formes dont le serveur refuse un champ de trop, mais que leur `enum` ne dit pas : elles se lisent par une
/// structure à part (`#[serde(try_from)]`).
struct Strict;

impl Modify for Strict {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let schemas = &mut openapi.components.get_or_insert_with(Default::default).schemas;
        for name in ["PathsStage", "InsightPointStage"] {
            let Some(RefOr::T(Schema::OneOf(forms))) = schemas.get_mut(name) else {
                unreachable!("{name} a plusieurs formes");
            };
            for form in &mut forms.items {
                if let RefOr::T(Schema::Object(form)) = form {
                    form.additional_properties = Some(Box::new(AdditionalProperties::FreeForm(false)));
                }
            }
        }
    }
}

/// Ajoute le préfixe versionné aux adresses, et les réponses d'erreur communes à chaque
/// opération : 400 à celles qui ont des paramètres ou un corps (paramètre illisible), 408, 413,
/// 415 et 422 à celles qui ont un corps, 401 et 403 aux opérations authentifiées, 404 à celles qui
/// nomment une ressource, 500 partout. Toutes de forme `ErrorBody`.
struct Prefix;

fn error_response(description: &str) -> RefOr<utoipa::openapi::Response> {
    RefOr::T(
        ResponseBuilder::new()
            .description(description)
            .content("application/json", ContentBuilder::new().schema(Some(Ref::from_schema_name("ErrorBody"))).build())
            .build(),
    )
}

impl Modify for Prefix {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let paths = std::mem::take(&mut openapi.paths.paths);
        for (path, mut item) in paths {
            let named = path.contains('{');
            for operation in
                [&mut item.get, &mut item.post, &mut item.put, &mut item.patch, &mut item.delete].into_iter().flatten()
            {
                let public = operation.security.as_ref().is_some_and(|s| {
                    serde_json::to_value(s)
                        .ok()
                        .and_then(|v| v.as_array().cloned())
                        .is_some_and(|all| all.iter().all(|r| r.as_object().is_some_and(serde_json::Map::is_empty)))
                });
                let body = operation.request_body.is_some();
                let parameters = operation.parameters.as_ref().is_some_and(|p| !p.is_empty());
                let responses = &mut operation.responses.responses;
                let mut add = |status: &str, description: &str| {
                    responses.entry(status.to_string()).or_insert_with(|| error_response(description));
                };
                if body || parameters {
                    add("400", "Paramètre ou corps illisible (`bad_request`).");
                }
                if body {
                    add("408", "Corps reçu trop lentement (`request_timeout`).");
                    add("413", "Corps trop gros (`payload_too_large`).");
                    add("415", "Corps qui n'est pas du JSON (`unsupported_media_type`).");
                    add("422", "Corps JSON de forme inattendue (`invalid_body`).");
                }
                if !public {
                    add("401", "Ni session ni jeton valide (`unauthorized`).");
                    add("403", "Permission manquante : rôle ou portée du jeton (`forbidden`).");
                }
                if named || !public {
                    add("404", "Ressource inconnue ou hors de portée de l'appelant (`not_found`).");
                }
                add("500", "Erreur interne, journalisée par le serveur (`internal`).");
            }
            openapi.paths.paths.insert(format!("{PREFIX}{path}"), item);
        }
    }
}

/// Description OpenAPI de l'API.
pub fn document() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}

/// Texte de la description, tel que le sert l'API et que le garde `docs/openapi.json`.
pub fn pretty() -> String {
    document().to_pretty_json().expect("description sérialisable") + "\n"
}

/// `GET /openapi.json` : la description OpenAPI de l'API, sans authentification.
#[utoipa::path(
    get,
    path = "/openapi.json",
    operation_id = "doc_openapi",
    tag = "description",
    summary = "Description OpenAPI de l'API",
    responses(
        (status = 200, description = "Description OpenAPI 3.1 de cette version de l'API.", body = Value),
        (status = 304, description = "Description inchangée depuis celle que désigne `If-None-Match`."),
    ),
    security(())
)]
pub async fn openapi(headers: HeaderMap) -> Response {
    authz::public();
    let (body, etag) = served();
    let unchanged = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|tag| tag.trim() == etag.as_str() || tag.trim() == "*"));
    let mut response = if unchanged {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        ([(header::CONTENT_TYPE, "application/json")], body.clone()).into_response()
    };
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    headers.insert(header::ETAG, HeaderValue::from_str(etag).expect("empreinte ASCII"));
    response
}

/// Description sérialisée une seule fois par processus (environ 120 Ko : la route est publique),
/// et son empreinte, servie en `ETag`.
fn served() -> &'static (Bytes, String) {
    static SERVED: OnceLock<(Bytes, String)> = OnceLock::new();
    SERVED.get_or_init(|| {
        let text = serde_json::to_vec(&document()).expect("description sérialisable");
        let digest = Sha256::digest(&text);
        let etag = format!("\"{}\"", digest.as_slice()[..16].iter().map(|b| format!("{b:02x}")).collect::<String>());
        (Bytes::from(text), etag)
    })
}

// ---------------------------------------------------------------------------------------------
// Paramètres communs.

/// Période d'analyse, en jours locaux du projet, bornes comprises.
#[derive(IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PeriodParams {
    /// Premier jour (AAAA-MM-JJ), dans le fuseau du projet.
    from: NaiveDate,
    /// Dernier jour, compris ; 800 jours au plus après `from`.
    to: NaiveDate,
}

/// Filtres cumulables sur les visites. Une valeur vide d'un filtre texte désigne « non renseigné ».
/// Un site mesuré sans bandeau n'en admet aucun (403).
#[derive(IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FilterParams {
    /// Canal : 0 direct, 1 moteur de recherche, 2 réseau social, 3 site référent, 4 campagne, 5 assistant d'IA.
    channel: Option<i16>,
    /// Appareil : 0 inconnu, 1 ordinateur, 2 téléphone, 3 tablette.
    device: Option<i16>,
    /// Hôte du site référent.
    referrer: Option<String>,
    utm_source: Option<String>,
    utm_medium: Option<String>,
    utm_campaign: Option<String>,
    browser: Option<String>,
    os: Option<String>,
    /// Langue du navigateur.
    lang: Option<String>,
    /// Code du pays, à deux lettres (`FR`).
    country: Option<String>,
    /// Région, suivie du code de son pays (`Bretagne, FR`).
    region: Option<String>,
    /// Ville, suivie du code de son pays (`Pau, FR`).
    city: Option<String>,
    /// Chemin de la page d'entrée.
    entry: Option<String>,
    /// Chemin de la page de sortie.
    exit: Option<String>,
    /// Visites passées par ce chemin de page.
    page: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Réponses communes.

/// Réponse sans contenu propre.
#[derive(ToSchema)]
pub struct Done {
    ok: bool,
}

/// Identifiant de la ressource supprimée.
#[derive(ToSchema)]
pub struct Deleted {
    deleted: i64,
}

/// Portée d'un jeton d'API.
#[derive(ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Analyses du projet.
    Read,
    /// Analyses, personnes et enregistrements.
    ReadPersonal,
    /// Import d'événements datés.
    Ingest,
    /// Effacer une personne, et rien d'autre.
    Erase,
    /// Réglages du projet et jetons ; pour un jeton d'organisation, création de projets. Ni les rôles
    /// des membres, ni les réglages de l'organisation.
    Admin,
}

// ---------------------------------------------------------------------------------------------
// Compte.

/// Compte courant, ses organisations et les projets qui lui sont ouverts.
#[derive(ToSchema)]
pub struct Me {
    user: MeUser,
    organizations: Vec<MeOrganization>,
    projects: Vec<authz::Visible>,
    /// Base qui donne le pays, la région et la ville des visites, ou null si le serveur n'en a pas.
    geoip: Option<crate::geoip::Credit>,
}

#[derive(ToSchema)]
pub struct MeUser {
    id: i64,
    email: String,
    name: String,
    /// Compte du support de l'instance : il ne voit une organisation que si elle lui ouvre l'accès.
    support_staff: bool,
}

#[derive(ToSchema)]
pub struct MeOrganization {
    id: i64,
    name: String,
    role: Role,
}

// ---------------------------------------------------------------------------------------------
// Organisations.

#[derive(ToSchema)]
pub struct Organization {
    id: i64,
    name: String,
    /// Null pour un jeton.
    audit: Option<AuditSettings>,
    /// Rôle de l'appelant dans l'organisation (lecture seulement).
    role: Option<Role>,
}

/// Réglages du journal d'audit de l'organisation.
#[derive(ToSchema)]
pub struct AuditSettings {
    /// Adresse IP de l'utilisateur notée pour les connexions : `full`, `truncated` (/24, /48) ou `none`.
    ip: String,
    /// Garde des adresses, de 1 à 183 jours.
    ip_days: i32,
    /// Garde du journal, de 365 à 3 650 jours.
    retention_days: i32,
}

/// Page du journal d'audit, du plus récent au plus ancien.
#[derive(ToSchema)]
pub struct AuditPage {
    entries: Vec<AuditEntry>,
    /// Curseur de la page suivante ; null à la dernière.
    next_cursor: Option<String>,
}

#[derive(ToSchema)]
pub struct AuditEntry {
    id: i64,
    at: DateTime<Utc>,
    project_id: Option<i64>,
    actor: AuditActor,
    /// Action : `auth.login`, `token.create`, `support.access`…
    action: String,
    target: AuditTarget,
    /// État avant la modification (jamais un secret).
    before: Option<Value>,
    /// État après la modification, ou détail de l'action.
    after: Option<Value>,
    request_id: Option<String>,
    /// Adresse IP de l'utilisateur (connexions seulement), selon le réglage de l'organisation.
    ip: Option<String>,
}

#[derive(ToSchema)]
pub struct AuditActor {
    /// `user`, `token`, `support`, `system` ou `anonymous`.
    #[serde(rename = "type")]
    kind: String,
    label: String,
}

#[derive(ToSchema)]
pub struct AuditTarget {
    #[serde(rename = "type")]
    kind: String,
    id: String,
}

/// Accès du support ouvert par l'organisation.
#[derive(ToSchema)]
pub struct SupportGrant {
    id: i64,
    /// Projet ouvert, ou null pour tous.
    project_id: Option<i64>,
    project_name: Option<String>,
    /// Le support peut créer et modifier les objectifs, les entonnoirs et les analyses.
    write: bool,
    /// Le support voit les personnes et les enregistrements.
    personal_data: bool,
    reason: String,
    /// Adresse de qui l'a ouvert.
    opened_by: Option<String>,
    opened_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    closed_at: Option<DateTime<Utc>>,
    /// Ouvert maintenant : ni fermé, ni échu.
    open: bool,
}

#[derive(ToSchema)]
pub struct SupportGrantList {
    grants: Vec<SupportGrant>,
}

#[derive(ToSchema)]
pub struct Closed {
    closed: i64,
}

// ---------------------------------------------------------------------------------------------
// Projets, jetons, membres, import.

/// Rôle de l'appelant sur un projet ; `support` pour un accès du support.
#[derive(ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ProjectRole {
    Viewer,
    Member,
    Admin,
    Owner,
    Support,
}

#[derive(ToSchema)]
pub struct Project {
    id: i64,
    org_id: i64,
    name: String,
    /// Clé publique du traceur (`data-key`).
    public_key: String,
    /// Adresse du traceur à poser sur les pages ; null tant que `SYNALYSE_BASE_URL` n'est pas réglée.
    tracker_url: Option<String>,
    /// Fuseau IANA des jours locaux du projet.
    timezone: String,
    /// Domaines autorisés à envoyer des événements.
    domains: Vec<String>,
    created_at: DateTime<Utc>,
    recording: RecordingSettings,
    /// Identifiant de site Matomo associé (compatibilité), ou null.
    matomo_site_id: Option<i32>,
    /// Conservation des visites détaillées, en jours (1 à 800).
    audience_retention_days: i32,
    /// Mesure sans bandeau de consentement : données réduites, chiffres arrondis, ni filtre, ni canal, ni
    /// personne, ni enregistrement (`docs/sans-bandeau.md` du dépôt).
    exempt_mode: bool,
    /// Base qui donne le pays, la région et la ville des visites, ou null si le serveur n'en a pas.
    geoip: Option<crate::geoip::Credit>,
    /// Adresses et réseaux dont les envois publics ne sont pas comptés ; null dans une liste, et pour
    /// qui n'administre pas le projet.
    excluded_ips: Option<Vec<String>>,
    /// Rôle effectif de l'appelant (lecture d'un projet seulement ; null pour un jeton).
    role: Option<ProjectRole>,
}

#[derive(ToSchema)]
pub struct ProjectList {
    projects: Vec<Project>,
}

#[derive(ToSchema)]
pub struct Token {
    id: i64,
    name: String,
    scope: Scope,
    created_at: DateTime<Utc>,
    last_used_at: Option<DateTime<Utc>>,
    /// Adresse de qui l'a créé.
    created_by: Option<String>,
}

#[derive(ToSchema)]
pub struct TokenList {
    tokens: Vec<Token>,
}

/// Jeton créé : sa valeur n'est donnée qu'ici, seule son empreinte est gardée.
#[derive(ToSchema)]
pub struct CreatedToken {
    id: i64,
    name: String,
    scope: Scope,
    /// Valeur du jeton, `syn_…` (ou `synm…` pour un jeton compatible Matomo).
    token: String,
}

#[derive(ToSchema)]
pub struct Revoked {
    revoked: i64,
}

#[derive(ToSchema)]
pub struct Member {
    user_id: i64,
    email: String,
    name: String,
    org_role: Role,
    /// Rôle propre au projet, ou null : celui de l'organisation s'applique.
    project_role: Option<Role>,
    /// Rôle effectif sur le projet.
    role: Role,
    /// Propriétaire ou administrateur de l'organisation : son rôle vaut sur tous les projets.
    fixed: bool,
}

#[derive(ToSchema)]
pub struct MemberList {
    members: Vec<Member>,
}

#[derive(ToSchema)]
pub struct MemberRoleSet {
    user_id: i64,
    project_role: Option<Role>,
    role: Role,
}

#[derive(ToSchema)]
pub struct ImportResult {
    /// Événements écrits, et messages sur une personne ou ses groupes pris en compte.
    accepted: i64,
    /// Événements écartés : date hors bornes, uuid illisible, adresse invalide, ou faits par une personne avant qu'elle ne
    /// demande son effacement, encore en cours.
    rejected: i64,
    /// Événements déjà présents (même uuid), non réécrits.
    duplicates: i64,
}

// ---------------------------------------------------------------------------------------------
// Audience.

#[derive(ToSchema)]
pub struct Summary {
    from: NaiveDate,
    to: NaiveDate,
    visitors: i64,
    sessions: i64,
    pageviews: i64,
    /// Tous les événements, pages vues comprises.
    events: i64,
    /// Journées archivées de la période : leurs totaux viennent des agrégats.
    archived_days: i64,
    /// Des journées archivées sont exclues (filtre ou détail par heure).
    archive_excluded: bool,
    /// Visiteurs additionnés sur plusieurs journées archivées : un majorant.
    visitors_estimated: bool,
    /// Null sous cinq visiteurs pour un site mesuré sans bandeau.
    bounce_rate: Option<f64>,
    /// Null sous cinq visiteurs pour un site mesuré sans bandeau.
    avg_session_seconds: Option<f64>,
    /// Série par jour (sans `interval=hour`).
    by_day: Option<Vec<DayPoint>>,
    /// Série par heure (`interval=hour`, une seule journée).
    by_hour: Option<Vec<HourPoint>>,
}

#[derive(ToSchema)]
pub struct HourPoint {
    /// Heure locale, de 0 à 23.
    hour: i32,
    sessions: i64,
    visitors: i64,
    pageviews: i64,
    events: i64,
}

#[derive(ToSchema)]
pub struct Breakdown {
    dim: String,
    /// Site mesuré sans bandeau : nombres à la dizaine la plus proche, taux de rebond calculé sur eux.
    rounded: bool,
    rows: Vec<BreakdownRow>,
    /// Ce que les lignes ne montrent pas ; null si `rounded` est faux.
    others: Option<BreakdownOthers>,
}

/// Lignes de moins de cinq visiteurs, quel que soit `limit`. Dimensions de visite : `sessions` ;
/// `page` : `pageviews` ; `event` : `count`.
#[derive(ToSchema)]
pub struct BreakdownOthers {
    /// Nombre de lignes réunies, à la dizaine lui aussi : zéro veut dire aucune, ou moins de cinq.
    labels: i64,
    sessions: Option<i64>,
    pageviews: Option<i64>,
    count: Option<i64>,
}

/// Ligne d'une répartition. Dimensions de visite : `pageviews` et `bounce_rate` ; `page` :
/// `pageviews` ; `event` : `count`.
#[derive(ToSchema)]
pub struct BreakdownRow {
    label: String,
    visitors: i64,
    sessions: i64,
    pageviews: Option<i64>,
    bounce_rate: Option<f64>,
    count: Option<i64>,
}

#[derive(ToSchema)]
pub struct Realtime {
    last_5_minutes: i64,
    last_30_minutes: i64,
    /// Site mesuré sans bandeau : nombres à la dizaine la plus proche.
    rounded: bool,
}

// ---------------------------------------------------------------------------------------------
// Objectifs.

#[derive(ToSchema)]
pub struct Goal {
    id: i64,
    name: String,
    /// `page`, `page_prefix`, `event` ou `matomo`.
    kind: String,
    value: String,
}

#[derive(ToSchema)]
pub struct GoalList {
    goals: Vec<Goal>,
}

#[derive(ToSchema)]
pub struct GoalReport {
    from: NaiveDate,
    to: NaiveDate,
    /// Site mesuré sans bandeau : conversions à la dizaine la plus proche, taux calculés sur elles ; zéro
    /// veut dire moins de cinq visiteurs.
    rounded: bool,
    goals: Vec<GoalReportRow>,
}

#[derive(ToSchema)]
pub struct GoalReportRow {
    id: i64,
    name: String,
    kind: String,
    value: String,
    /// Événements qui remplissent l'objectif.
    hits: i64,
    /// Visites qui l'ont rempli au moins une fois.
    converted_sessions: i64,
    /// Visites de la période (filtres compris), toujours exact.
    sessions: i64,
    /// `converted_sessions` sur `sessions`, entre 0 et 1.
    rate: f64,
}

// ---------------------------------------------------------------------------------------------
// Analyse produit.

#[derive(ToSchema)]
pub struct Funnel {
    id: i64,
    name: String,
    steps: Vec<StepDef>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

#[derive(ToSchema)]
pub struct FunnelList {
    funnels: Vec<Funnel>,
}

/// Rapport d'un entonnoir sur une période.
#[derive(ToSchema)]
pub struct FunnelReport {
    #[serde(flatten)]
    result: FunnelResult,
    /// Site mesuré sans bandeau : nombres à la dizaine la plus proche, taux calculés sur eux, rien sous
    /// cinq visiteurs. `sessions_in_period` et les délais médians restent exacts.
    rounded: bool,
    from: NaiveDate,
    to: NaiveDate,
    definition: Vec<StepDef>,
    /// Entonnoir enregistré seulement.
    id: Option<i64>,
    /// Entonnoir enregistré seulement.
    name: Option<String>,
}

#[derive(ToSchema)]
pub struct PathsReport {
    #[serde(flatten)]
    result: PathsResult,
    /// Site mesuré sans bandeau : nombres à la dizaine la plus proche, pages de moins de cinq visiteurs
    /// réunies avec les autres. `sessions_in_period` reste exact.
    rounded: bool,
    from: NaiveDate,
    to: NaiveDate,
}

/// Tableau de rétention : une cohorte par période d'arrivée.
#[derive(ToSchema)]
pub struct RetentionTable {
    /// `day`, `week` ou `month`.
    unit: String,
    /// Visiteurs reconnus arrivés pendant la période.
    visitors: i64,
    cohorts: Vec<Cohort>,
}

#[derive(ToSchema)]
pub struct Cohort {
    start: NaiveDate,
    size: i64,
    /// Visiteurs revenus, période après période ; la première vaut `size`.
    values: Vec<i64>,
}

// ---------------------------------------------------------------------------------------------
// Personnes.

#[derive(ToSchema)]
pub struct VisitorList {
    visitors: Vec<Visitor>,
    /// Curseur de la page suivante ; null à la dernière.
    next_cursor: Option<String>,
    /// Personnes du projet ; sur la première page seulement (sans `cursor`), null ensuite.
    total: Option<i64>,
    /// Personnes identifiées par le site ; sur la première page seulement, null ensuite.
    users: Option<i64>,
}

#[derive(ToSchema)]
pub struct Visitor {
    /// Identifiant interne, en texte : il dépasse la précision des nombres JavaScript.
    id: String,
    /// Identifiant d'utilisateur donné par le site, pour une personne identifiée.
    user: Option<String>,
    first_seen: DateTime<Utc>,
    last_seen: DateTime<Utc>,
    /// Visites détaillées (une visite archivée n'y figure plus).
    sessions: i64,
    /// Propriétés de la personne.
    traits: Value,
}

#[derive(ToSchema)]
pub struct VisitorDetail {
    #[serde(flatten)]
    visitor: Visitor,
    /// Identifiants sous lesquels le site l'a envoyée, vingt au plus : l'utilisateur, puis ceux des consentements.
    identifiers: Vec<String>,
    /// Combien elle en a en tout.
    identifiers_count: i64,
    recordings: i64,
    /// Cohortes dont elle est, par nom.
    #[schema(inline)]
    cohorts: Vec<super::cohorts::CohortName>,
    /// Groupes où elle a agi depuis quatre-vingt-dix jours, du plus récent au plus ancien, vingt au plus.
    #[schema(inline)]
    groups: Vec<super::groups::GroupOfPerson>,
    recent_sessions: Vec<RecentSession>,
}

#[derive(ToSchema)]
pub struct RecentSession {
    id: String,
    started_at: DateTime<Utc>,
    duration_seconds: i64,
    entry_path: String,
    exit_path: String,
    pageviews: i32,
    events: i32,
    channel: i16,
    referrer: Option<String>,
    device: i16,
    browser: String,
    os: String,
    /// Code du pays, à deux lettres.
    country: Option<String>,
    region: Option<String>,
    city: Option<String>,
}

/// Effacement d'une personne, sans rien qui la désigne.
#[derive(ToSchema)]
pub struct Erasure {
    id: i64,
    asked_at: DateTime<Utc>,
    /// Instant où tout ce qui était gardé a été effacé ; null tant que l'effacement est en cours.
    erased_at: Option<DateTime<Utc>>,
    /// Événements, visites et enregistrements effacés jusqu'ici.
    events: i64,
    sessions: i64,
    recordings: i64,
}

#[derive(ToSchema)]
pub struct Erasures {
    erasures: Vec<Erasure>,
}

#[derive(ToSchema)]
pub struct Feed {
    events: Vec<FeedEvent>,
    /// Curseur de la page suivante ; null à la dernière.
    next_cursor: Option<String>,
}

#[derive(ToSchema)]
pub struct FeedEvent {
    ts: DateTime<Utc>,
    /// `page` (page vue) ou `event`.
    kind: String,
    /// Nom de l'événement (null pour une page vue).
    name: Option<String>,
    path: String,
    title: Option<String>,
    props: Option<Value>,
    /// Visite de l'événement, en texte ; null hors visite.
    session: Option<String>,
}

/// Fil d'un groupe.
#[derive(ToSchema)]
pub struct GroupFeed {
    events: Vec<GroupFeedEvent>,
    /// Curseur de la page suivante ; null à la dernière.
    next_cursor: Option<String>,
}

#[derive(ToSchema)]
pub struct GroupFeedEvent {
    #[serde(flatten)]
    event: FeedEvent,
    /// Identifiant interne de la personne, en texte ; null pour un visiteur anonyme.
    visitor: Option<String>,
    /// Son identifiant d'utilisateur, si elle est identifiée.
    user: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Enregistrements.

#[derive(ToSchema)]
pub struct RecordingList {
    recordings: Vec<Recording>,
    /// Curseur de la page suivante ; null à la dernière.
    next_cursor: Option<String>,
    /// Enregistrements du projet ; sur la première page seulement (sans `cursor`), null ensuite.
    total: Option<i64>,
    /// Octets stockés par les enregistrements du projet ; sur la première page seulement.
    stored_bytes: Option<i64>,
}

#[derive(ToSchema)]
pub struct Recording {
    id: String,
    started_at: DateTime<Utc>,
    last_at: DateTime<Utc>,
    duration_ms: i64,
    /// Durée d'activité (souris, clavier, défilement), en millisecondes.
    active_ms: i64,
    events: i32,
    bytes: i64,
    clicks: i32,
    pages: i32,
    entry_host: String,
    entry_path: String,
    device: i16,
    browser: String,
    os: String,
    view_w: Option<i32>,
    view_h: Option<i32>,
    /// Identifiant interne du visiteur, en texte.
    visitor: String,
}

#[derive(ToSchema)]
pub struct RecordingDeleted {
    deleted: bool,
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::Value;

    use super::*;
    use crate::auth::Scope as TokenScope;
    use crate::authz::Permission;

    fn spec() -> Value {
        serde_json::to_value(document()).unwrap()
    }

    /// Le serveur refuse un champ de trop dans une étape de parcours : le schéma le dit aussi.
    #[test]
    fn a_stage_of_a_path_is_closed() {
        let schemas = &spec()["components"]["schemas"];
        for name in ["PathsStage", "InsightPointStage"] {
            let forms = schemas[name]["oneOf"].as_array().unwrap();
            assert!(forms.iter().all(|form| form["additionalProperties"] == false), "{name}");
        }
    }

    /// Routes du routeur de l'API, lues dans `api::router` : (méthode, adresse, module, fonction).
    fn routes() -> Vec<(String, String, String, String)> {
        let source = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/api/mod.rs")).unwrap();
        let body = &source[source.find("pub fn router()").unwrap()..];
        let body = &body[..body.find("\n}\n").unwrap()];
        // Un morceau par appel à `.route(` : son adresse, puis ses gestionnaires.
        let path = regex::Regex::new(r#"^\s*"([^"]+)""#).unwrap();
        let handler = regex::Regex::new(r"\b(get|post|put|patch|delete)\((\w+)::(\w+)\)").unwrap();
        let mut out = Vec::new();
        for piece in body.split(".route(").skip(1) {
            let route = path.captures(piece).expect("adresse de la route")[1].to_string();
            for h in handler.captures_iter(piece) {
                out.push((h[1].to_string(), route.clone(), h[2].to_string(), h[3].to_string()));
            }
        }
        out
    }

    /// Opérations décrites : (méthode, adresse sans préfixe) → opération.
    fn operations(spec: &Value) -> BTreeMap<(String, String), Value> {
        let mut out = BTreeMap::new();
        for (path, item) in spec["paths"].as_object().unwrap() {
            let relative = path.strip_prefix(PREFIX).unwrap_or_else(|| panic!("{path} hors du préfixe {PREFIX}"));
            for (method, operation) in item.as_object().unwrap() {
                out.insert((method.clone(), relative.to_string()), operation.clone());
            }
        }
        out
    }

    /// Toute route du routeur de l'API est décrite, à son gestionnaire, et toute opération décrite
    /// est une route du routeur.
    #[test]
    fn every_route_is_described_and_every_description_is_a_route() {
        let routes = routes();
        assert!(routes.len() >= 44, "routes lues : {}", routes.len());
        let spec = spec();
        let operations = operations(&spec);
        let mut missing = Vec::new();
        let mut seen = BTreeSet::new();
        for (method, path, module, function) in &routes {
            let key = (method.clone(), path.clone());
            seen.insert(key.clone());
            match operations.get(&key) {
                None => missing.push(format!("{} {path} ({module}::{function})", method.to_uppercase())),
                Some(operation) => assert_eq!(
                    operation["operationId"],
                    format!("{module}_{function}"),
                    "{} {path} : la description n'est pas celle du gestionnaire {module}::{function}",
                    method.to_uppercase()
                ),
            }
        }
        assert!(missing.is_empty(), "routes non décrites : {missing:?}");
        let extra: Vec<_> = operations.keys().filter(|k| !seen.contains(*k)).collect();
        assert!(extra.is_empty(), "opérations décrites sans route : {extra:?}");
    }

    /// Les exigences de sécurité décrites sont celles que décide `authz::check` pour la permission
    /// que demande le gestionnaire : session seule au niveau du compte ; sur l'organisation, la
    /// session et chaque portée d'un jeton d'organisation qui l'ouvre ; sur un projet, la session et
    /// chaque portée de jeton qui l'ouvre.
    #[test]
    fn documented_security_matches_the_permission_checked() {
        let spec = spec();
        let operations = operations(&spec);
        let permission = regex::Regex::new(r"Permission::(\w+)").unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("api");
        let scopes = [
            (TokenScope::Read, "read"),
            (TokenScope::ReadPersonal, "read_personal"),
            (TokenScope::Ingest, "ingest"),
            (TokenScope::Erase, "erase"),
            (TokenScope::Admin, "admin"),
        ];
        for (method, path, module, function) in routes() {
            let source = std::fs::read_to_string(root.join(format!("{module}.rs"))).unwrap();
            let start = source.find(&format!("pub async fn {function}(")).unwrap();
            let rest = &source[start..];
            let body = &rest[..rest[1..].find("\npub ").map_or(rest.len(), |i| i + 1)];
            let documented: BTreeSet<String> = operations[&(method.clone(), path.clone())]["security"]
                .as_array()
                .unwrap_or_else(|| panic!("{method} {path} : sécurité non décrite"))
                .iter()
                .map(|r| {
                    let r = r.as_object().unwrap();
                    match r.iter().next() {
                        None => "public".to_string(),
                        Some((scheme, list)) => {
                            let list: Vec<&str> =
                                list.as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
                            format!("{scheme}:{}", list.join(","))
                        }
                    }
                })
                .collect();
            let names: BTreeSet<&str> = permission.captures_iter(body).map(|c| c.get(1).unwrap().as_str()).collect();
            let expected: BTreeSet<String> = match names.iter().next() {
                None => BTreeSet::from(["public".to_string()]),
                Some(name) => {
                    assert_eq!(names.len(), 1, "{module}::{function} : plusieurs permissions {names:?}");
                    let permission = *Permission::ALL.iter().find(|p| format!("{p:?}") == *name).unwrap();
                    let mut expected = BTreeSet::from(["session:".to_string()]);
                    for (scope, label) in scopes {
                        if authz::token_allows(scope, permission) {
                            expected.insert(format!("jeton:{label}"));
                        }
                        if authz::org_token_allows(scope, permission) {
                            expected.insert(format!("jeton_organisation:{label}"));
                        }
                    }
                    expected
                }
            };
            assert_eq!(documented, expected, "{} {path} ({module}::{function})", method.to_uppercase());
        }
    }

    /// Chaque opération a un identifiant unique, une étiquette connue, une réponse réussie
    /// décrite, et toutes ses erreurs ont la forme normalisée.
    #[test]
    fn operations_are_complete() {
        let spec = spec();
        assert_eq!(spec["openapi"], "3.1.0");
        let tags: BTreeSet<&str> =
            spec["tags"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        let mut ids = BTreeSet::new();
        for ((method, path), operation) in operations(&spec) {
            let id = operation["operationId"].as_str().unwrap().to_string();
            assert!(ids.insert(id.clone()), "operationId en double : {id}");
            let tag = operation["tags"][0].as_str().unwrap_or_else(|| panic!("{method} {path} sans étiquette"));
            assert!(tags.contains(tag), "{method} {path} : étiquette {tag} inconnue");
            assert!(operation["summary"].is_string(), "{method} {path} sans résumé");
            let responses = operation["responses"].as_object().unwrap();
            assert!(responses.keys().any(|s| s.starts_with('2')), "{method} {path} sans réponse réussie");
            for (status, response) in responses {
                if status.starts_with('4') || status.starts_with('5') {
                    assert_eq!(
                        response["content"]["application/json"]["schema"]["$ref"], "#/components/schemas/ErrorBody",
                        "{method} {path} {status}"
                    );
                }
            }
        }
        // Le code d'erreur est une énumération documentée, valeur par valeur.
        let codes: Vec<&str> = spec["components"]["schemas"]["ErrorCode"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_str().unwrap())
            .collect();
        assert_eq!(codes, ErrorCode::ALL.map(ErrorCode::as_str));
        for scheme in ["session", "jeton", "jeton_organisation"] {
            assert!(spec["components"]["securitySchemes"][scheme].is_object(), "{scheme}");
        }
    }

    /// Deux types décrits sous un même nom n'en feraient qu'un : le second effacerait le premier, sans rien dire.
    #[test]
    fn described_types_have_distinct_names() {
        fn sources(dir: &std::path::Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    sources(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(std::fs::read_to_string(&path).unwrap());
                }
            }
        }
        let mut files = Vec::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let described = regex::Regex::new(
            r"#\[derive\([^)]*ToSchema[^)]*\)\]((?:\s*(?:#\[[^\n]*\]|///[^\n]*))*)\s*(?:pub(?:\([a-z]+\))? )?(?:struct|enum) (\w+)",
        )
        .unwrap();
        let renamed = regex::Regex::new(r"#\[schema\([^\n]*\bas = (\w+)").unwrap();
        let mut names = BTreeSet::new();
        for text in &files {
            for one in described.captures_iter(text) {
                let name = renamed.captures(&one[1]).map_or_else(|| one[2].to_string(), |c| c[1].to_string());
                assert!(names.insert(name.clone()), "{name} décrit deux types : renommez-en un par #[schema(as = …)]");
            }
        }
        assert!(names.len() > 60, "types lus : {}", names.len());
    }

    /// `docs/openapi.json` est la description générée par ce code : la CI échoue sinon.
    #[test]
    fn the_versioned_description_is_up_to_date() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/openapi.json");
        let saved = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            saved == pretty(),
            "docs/openapi.json n'est pas à jour : régénérez-le par « bin/dev openapi » \
             (ou « synalyse openapi > docs/openapi.json »)"
        );
    }
}
