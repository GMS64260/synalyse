//! Analyses : les enregistrer, les calculer, et proposer les noms que le site connaît.
//!
//! Une analyse se décrit par une définition (`crate::analysis::insight`, `docs/analyses.md`) et se calcule par
//! `crate::insights::Plan`, une place à la fois (`crate::report`). Aucune route ne garde de connexion pendant
//! qu'elle attend sa place.
//!
//! Une définition qui lit une propriété choisie par le site peut nommer quelqu'un : la calculer, la lire ou
//! l'enregistrer demande aussi le droit de voir les personnes ([`people`]).

use std::collections::{BTreeSet, HashMap};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDate, Utc};
use deadpool_postgres::Client;
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::{GenericClient, Row, Transaction};
use utoipa::{IntoParams, ToSchema};

use super::cursor::{self, Cursor, List};
use super::doc;
use super::groups::GroupBody;
use super::stats::project_scope;
use crate::AppState;
use crate::analysis::contrast::{Among, Contrast};
use crate::analysis::insight::{self, Property, What};
use crate::analysis::period::{Period, Preset, Span};
use crate::analysis::point::Point;
use crate::audit;
use crate::auth::Principal;
use crate::authz::{self, Access, On, Permission, Resource, Shown};
use crate::error::{AppError, ErrorBody};
use crate::exempt;
use crate::ingest::clip;
use crate::insights::{Answer, Plan, Settings};
use crate::report::{self, Asked};
use crate::share::{self, Cut};
use crate::store::pg::behind::{Crowd, Seen};
use crate::store::pg::catalog;
use crate::store::pg::journeys::Next;
use crate::store::{Filters, QueryContext};

const COLUMNS: &str = "i.id, i.name, i.kind, i.query, i.created_at, i.updated_at, NULLIF(u.name, '')";
const TABLE: &str = "insights i LEFT JOIN users u ON u.id = i.created_by";
const MAX_NAME_CHARS: usize = 100;

/// Analyse enregistrée, sans sa définition.
#[derive(Serialize, ToSchema)]
pub struct InsightSummary {
    id: i64,
    name: String,
    /// `trends`, `stickiness`, `lifecycle` ou `funnel`.
    kind: String,
    /// Nom de qui l'a créée ; null si un jeton l'a fait, si son compte n'existe plus, ou si l'appelant est un
    /// jeton : il ne voit pas les membres de l'organisation.
    created_by: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

/// Page d'analyses, de la dernière modifiée à la plus ancienne.
#[derive(Serialize, ToSchema)]
pub struct InsightList {
    insights: Vec<InsightSummary>,
    /// Curseur de la page suivante ; null à la dernière.
    next_cursor: Option<String>,
}

/// Analyse enregistrée.
#[derive(Serialize, ToSchema)]
pub struct Insight {
    #[serde(flatten)]
    summary: InsightSummary,
    /// Sa définition ; null si `restricted`.
    query: Option<insight::Query>,
    /// Vrai si elle lit des propriétés qui peuvent nommer quelqu'un, et que l'appelant n'a pas le droit de voir
    /// les personnes : ni sa définition ni son résultat ne lui sont ouverts.
    restricted: bool,
    /// Tableaux de bord qui la montrent, dans toute l'organisation.
    dashboards: i64,
    /// Vrai si un lien de partage la montre au public, seule ou dans un tableau.
    shared: bool,
}

/// Analyse à enregistrer.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewInsight {
    /// Nom (100 caractères au plus).
    name: String,
    query: insight::Query,
}

/// Ce qui change dans une analyse ; un champ absent reste tel quel.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct InsightChanges {
    /// Nom (100 caractères au plus).
    name: Option<String>,
    query: Option<insight::Query>,
}

/// Paramètres d'un calcul. Un paramètre inconnu est refusé : un filtre mal écrit ne passe pas inaperçu.
#[derive(IntoParams)]
#[into_params(parameter_in = Query)]
#[allow(dead_code)]
pub struct AnswerParams {
    /// Période, à la place de celle de la définition.
    period: Option<Preset>,
    /// Ou premier jour (AAAA-MM-JJ), dans le fuseau du projet, avec `to`.
    from: Option<NaiveDate>,
    /// Dernier jour, compris ; trois ans au plus après `from`.
    to: Option<NaiveDate>,
    /// `true` : refait le calcul au lieu de rendre une réponse gardée (une minute, ou dix si la période est finie).
    refresh: Option<bool>,
}

/// Événements connus du site.
#[derive(Serialize, ToSchema)]
pub struct EventCatalog {
    events: Vec<catalog::Event>,
    /// Site mesuré sans bandeau : nombres à la dizaine, événements de moins de cinq visiteurs tus.
    rounded: bool,
}

/// Propriétés connues du site.
#[derive(Serialize, ToSchema)]
pub struct PropertyCatalog {
    properties: Vec<catalog::Key>,
}

/// Les personnes derrière un nombre d'une analyse.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Behind {
    /// Définition de l'analyse.
    pub(super) query: insight::Query,
    /// Le nombre dont on veut les personnes.
    #[serde(default)]
    pub(super) point: Point,
}

/// Entonnoir dont on veut savoir ce qui distingue ceux qui vont au bout.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Contrasted {
    query: insight::Query,
    #[serde(default)]
    among: Among,
    /// Nom de l'événement dont on compare les propriétés, avec `among` à `event`.
    #[serde(default)]
    event: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct PeopleBehind {
    /// De la plus récemment vue à la plus ancienne ; vide quand ce nombre compte des groupes.
    people: Vec<PersonBehind>,
    /// Les groupes que compte ce nombre, du plus récemment vu au plus ancien ; null quand il compte des personnes.
    groups: Option<Vec<GroupBody>>,
    /// Personnes reconnues, ou groupes, sur toutes les pages.
    total: i64,
    /// Visiteurs anonymes que compte aussi ce nombre, et personnes effacées depuis : ils ne se consultent pas un à un. Pour des
    /// groupes : ceux dont la fiche a été supprimée.
    anonymous: i64,
    /// Premier jour dont les visites sont encore détaillées, si la période commence avant : personne n'est connu d'avant.
    detailed_from: Option<NaiveDate>,
    /// Curseur de la page suivante ; null à la dernière.
    next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct PersonBehind {
    /// Identifiant interne, en texte : il dépasse la précision des nombres JavaScript.
    id: String,
    /// Identifiant d'utilisateur donné par le site, pour une personne identifiée.
    user: Option<String>,
    first_seen: DateTime<Utc>,
    last_seen: DateTime<Utc>,
    /// Visites détaillées (une visite archivée n'y figure plus).
    sessions: i64,
    recordings: i64,
    /// Propriétés de la personne.
    traits: Value,
}

impl From<Crowd> for PeopleBehind {
    fn from(found: Crowd) -> Self {
        let person = found.people.last().map(|one| (one.person.last_seen, one.person.id));
        let group = found.groups.as_ref().and_then(|groups| groups.last()).map(|one| (one.last_seen, one.id));
        let last = person.or(group).filter(|_| found.more);
        Self {
            next_cursor: last.map(|(at, id)| Cursor::encode(List::Behind, at, id)),
            groups: found.groups.map(|groups| groups.into_iter().map(GroupBody::from).collect()),
            total: found.known,
            anonymous: found.others,
            detailed_from: found.detailed_from,
            people: (found.people.into_iter())
                .map(|Seen { person, sessions, recordings }| PersonBehind {
                    id: person.id.to_string(),
                    user: person.user,
                    first_seen: person.first_seen,
                    last_seen: person.last_seen,
                    sessions,
                    recordings,
                    traits: person.properties,
                })
                .collect(),
        }
    }
}

/// Valeurs connues d'une propriété.
#[derive(Serialize, ToSchema)]
pub struct ValueCatalog {
    values: Vec<catalog::Value>,
}

pub(super) fn named(name: &str) -> Result<String, AppError> {
    let name = clip(name, MAX_NAME_CHARS);
    if name.is_empty() { Err(AppError::bad("Donnez un nom à l'analyse.")) } else { Ok(name) }
}

fn summary(principal: &Principal, row: &Row) -> InsightSummary {
    let member = matches!(principal, Principal::User { .. });
    InsightSummary {
        id: row.get(0),
        name: row.get(1),
        kind: row.get(2),
        created_at: row.get(4),
        updated_at: row.get(5),
        created_by: row.get::<_, Option<String>>(6).filter(|_| member),
    }
}

/// Définition gardée en base. Une version plus récente de Synalyse a pu y écrire une option que celle-ci ne connaît
/// pas : la calculer sans elle donnerait un autre chiffre.
fn definition(row: &Row) -> Result<insight::Query, AppError> {
    readable(row.get(3)).ok_or_else(newer)
}

pub(super) fn newer() -> AppError {
    AppError::Conflict("Cette analyse a été enregistrée par une version plus récente de Synalyse.".into())
}

/// Définition telle que la base la garde ; None si une version plus récente l'a écrite.
pub(super) fn readable(query: Value) -> Option<insight::Query> {
    serde_json::from_value(query).ok()
}

/// Ce que le journal d'audit garde d'une analyse : ce qu'elle lit, sans les valeurs de ses conditions, qui peuvent
/// nommer quelqu'un. Une empreinte de la définition les donnerait à qui en essaierait une liste.
fn traced(name: &str, query: &insight::Query) -> Value {
    let read = |on: insight::On, key: &str| format!("{}.{key}", json!(on).as_str().unwrap_or_default());
    let what = |one: &insight::Series| match one.what() {
        What::Everything => json!("*"),
        What::Events(names) => json!(names),
        What::Page(path) => json!(path),
        What::Goal(id) => json!({ "goal": id }),
    };
    let series: Vec<Value> = query.series().iter().map(what).collect();
    let exclude: Vec<Value> = query.counted().skip(series.len()).map(what).collect();
    let conditions: BTreeSet<String> = query.conditions().map(|one| read(one.on, &one.key)).collect();
    let by: Vec<String> = query.split().0.iter().map(|one| read(one.on, &one.key)).collect();
    let mut out = json!({
        "name": name,
        "kind": query.kind(),
        "series": series,
        "conditions": conditions,
        "breakdown": by,
    });
    if !exclude.is_empty() {
        out["exclude"] = json!(exclude);
    }
    let properties: BTreeSet<String> =
        query.counted().filter_map(|one| one.property.as_ref()).map(|one| read(one.on, &one.key)).collect();
    if !properties.is_empty() {
        out["properties"] = json!(properties);
    }
    if let insight::Query::Trends(one) = query
        && one.shape != insight::Shape::Series
    {
        out["shape"] = json!(one.shape);
    }
    if let insight::Query::Paths(paths) = query {
        out["through"] = json!({
            "of": paths.through, "start": paths.start, "end": paths.end, "exclude": paths.exclude, "groups": paths.groups,
            "funnel": paths.funnel.as_ref().map(|one| json!({ "step": one.step, "side": one.side })),
        });
    }
    out
}

/// Avant et après une modification, pour le journal ; None si rien ne change. Une valeur de condition qui change ne
/// s'y lit pas, mais la modification se voit.
fn edited(before: (&str, &insight::Query), after: (&str, &insight::Query)) -> Option<(Value, Value)> {
    if before == after {
        return None;
    }
    let (old, mut new) = (traced(before.0, before.1), traced(after.0, after.1));
    if before.1 != after.1 {
        new["definition"] = json!({ "changed": true });
    }
    Some((old, new))
}

/// Enregistre une analyse déjà vérifiée ([`accepted`]), et l'écrit au journal.
pub(super) async fn insert(
    tx: &Transaction<'_>,
    access: &Access,
    project: i64,
    name: &str,
    query: &insight::Query,
) -> Result<i64, AppError> {
    let id: i64 = tx
        .query_one(
            "INSERT INTO insights (project_id, name, kind, query, created_by) VALUES ($1, $2, $3, $4, $5) RETURNING id",
            &[&project, &name, &query.kind(), &json!(query), &access.user_id()],
        )
        .await?
        .get(0);
    audit::record(tx, access.audit("insight.create").target("insight", id).after(traced(name, query))).await?;
    Ok(id)
}

/// Écrit au journal une analyse supprimée ; `row` : son nom et son type.
pub(super) async fn deleted(tx: &Transaction<'_>, access: &Access, id: i64, row: &Row) -> Result<(), AppError> {
    let before = json!({ "name": row.get::<_, String>(0), "kind": row.get::<_, String>(1) });
    // Une note de cette seule analyse n'a plus d'endroit où se montrer.
    tx.execute("DELETE FROM annotations WHERE insight_id = $1", &[&id]).await?;
    audit::record(tx, access.audit("insight.delete").target("insight", id).before(before)).await?;
    share::cut(tx, access, Cut::Gone(Shown::Insight(id))).await
}

/// Retient ce qui changerait ce que montre un lien de partage, s'il y en a un.
pub(super) async fn kept(
    client: &impl GenericClient,
    principal: &Principal,
    access: &Access,
    id: i64,
) -> Result<(), AppError> {
    match share::live(client, Shown::Insight(id)).await? {
        Some(_) => share::retain(client, principal, access).await,
        None => Ok(()),
    }
}

/// Nombre de tableaux de bord qui montrent une analyse.
async fn boards(client: &impl GenericClient, id: i64) -> Result<i64, AppError> {
    let count = "SELECT count(*) FROM dashboard_insights o JOIN dashboards d ON d.id = o.dashboard_id
                  WHERE o.insight_id = $1 AND d.deleted_at IS NULL";
    Ok(client.query_one(count, &[&id]).await?.get(0))
}

/// Vérifie le droit de voir les personnes.
pub(super) async fn people(
    client: &impl GenericClient,
    principal: &Principal,
    project: i64,
    resource: Resource<'_>,
) -> Result<(), AppError> {
    authz::check(client, principal, On::Project(project), Permission::ViewPeople, resource).await?;
    Ok(())
}

/// L'analyse telle que l'appelant peut la lire.
async fn shown(
    client: &impl GenericClient,
    principal: &Principal,
    project: i64,
    row: &Row,
) -> Result<Insight, AppError> {
    let (summary, query) = (summary(principal, row), definition(row)?);
    let restricted = query.reads_people()
        && match people(client, principal, project, Resource::Insight(summary.id)).await {
            // Le droit y est, mais le mode sans bandeau ferme les personnes : la définition reste corrigeable.
            Ok(()) | Err(AppError::Closed(_)) => false,
            Err(AppError::Forbidden) => true,
            Err(other) => return Err(other),
        };
    let dashboards = boards(client, summary.id).await?;
    let shared = share::live(client, Shown::Insight(summary.id)).await?.is_some();
    Ok(Insight { summary, query: (!restricted).then_some(query), restricted, dashboards, shared })
}

/// Définition reçue, prête à être enregistrée : elle se calcule, et l'appelant a le droit de la lire.
pub(super) async fn accepted(
    client: &impl GenericClient,
    principal: &Principal,
    project: i64,
    query: insight::Query,
) -> Result<insight::Query, AppError> {
    let query = query.checked().map_err(AppError::BadRequest)?;
    let scope = project_scope(client, project).await?;
    Plan::new(client, scope, query.clone(), Settings::default(), Utc::now()).await?;
    if query.reads_people() {
        people(client, principal, project, Resource::None).await?;
    }
    Ok(query)
}

/// Période et rafraîchissement que demande l'adresse d'un calcul.
fn asked(params: &HashMap<String, String>) -> Result<(Option<Period>, bool), AppError> {
    let known = |param: &str| matches!(param, "period" | "from" | "to" | "refresh") || Filters::knows(param);
    if let Some(param) = params.keys().find(|param| !known(param)) {
        return Err(AppError::bad(format!("Paramètre « {} » inconnu.", clip(param, 40))));
    }
    let day = |key: &str| {
        let text = params.get(key)?;
        Some(text.parse::<NaiveDate>().map_err(|_| AppError::bad(format!("« {key} » attendu au format AAAA-MM-JJ."))))
    };
    let period = match (params.get("period"), day("from").transpose()?, day("to").transpose()?) {
        (None, None, None) => None,
        (Some(name), None, None) => {
            Some(Period::Named(serde_json::from_value(json!(name)).map_err(|_| AppError::bad("Période inconnue."))?))
        }
        (None, Some(from), Some(to)) => Some(Period::Days(Span { from, to })),
        _ => return Err(AppError::bad("Donnez « period », ou « from » et « to ».")),
    };
    let period = period.map(Period::checked).transpose().map_err(AppError::BadRequest)?;
    let refresh = match params.get("refresh").map(String::as_str) {
        None | Some("false") => false,
        Some("true") => true,
        Some(_) => return Err(AppError::bad("« refresh » vaut true ou false.")),
    };
    Ok((period, refresh))
}

/// Rend la réponse d'une définition, gardée ou calculée. `client` a servi à vérifier l'accès : il est rendu avant
/// d'attendre une place.
async fn answered(
    state: &AppState,
    client: Client,
    access: Access,
    query: insight::Query,
    params: &HashMap<String, String>,
) -> Result<Response, AppError> {
    let (org, plan, refresh) = planned(client, access, query, params).await?;
    computed(state, org, plan, refresh).await
}

/// Calcul prêt à faire d'une définition, sur la période et avec les filtres que donne l'adresse. `client` est rendu.
pub(super) async fn planned(
    client: Client,
    access: Access,
    query: insight::Query,
    params: &HashMap<String, String>,
) -> Result<(i64, Plan, bool), AppError> {
    let (org, project) = access.org_id.zip(access.project_id).ok_or(AppError::NotFound)?;
    let (period, refresh) = asked(params)?;
    let scope = project_scope(&**client, project).await?;
    let filters = scope.filters(params)?;
    let settings = Settings { period, filters, ..Settings::default() };
    let plan = Plan::new(&**client, scope, query, settings, Utc::now()).await?;
    Ok((org, plan, refresh))
}

/// Réponse d'une analyse prête à calculer, gardée ou calculée.
pub(super) async fn computed(state: &AppState, org: i64, plan: Plan, refresh: bool) -> Result<Response, AppError> {
    let asked = Asked { key: plan.key(), refresh, settled: plan.settled() };
    let body = state
        .reports
        .answer(&state.pool, org, asked, move |client| Box::pin(async move { plan.compute(client).await }))
        .await?;
    Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

/// Demande du catalogue : quelles propriétés, pour quel événement.
struct Wanted {
    on: insight::On,
    key: Option<String>,
    event: Option<String>,
    group: Option<String>,
    search: Option<String>,
}

impl Wanted {
    /// Lit `on`, `event`, et `key` et `q` pour des valeurs, `group` pour des propriétés.
    fn parse(params: &HashMap<String, String>, values: bool) -> Result<Self, AppError> {
        let known = |param: &str| match param {
            "on" | "event" => true,
            "key" | "q" => values,
            "group" => !values,
            _ => false,
        };
        if let Some(param) = params.keys().find(|param| !known(param)) {
            return Err(AppError::bad(format!("Paramètre « {} » inconnu.", clip(param, 40))));
        }
        let text = |key: &str| params.get(key).map(|text| clip(text, 200)).filter(|text| !text.is_empty());
        let on = serde_json::from_value(json!(params.get("on")))
            .map_err(|_| AppError::bad("« on » vaut event, page, session, person ou group."))?;
        Ok(Self { on, key: params.get("key").cloned(), event: text("event"), group: text("group"), search: text("q") })
    }
}

/// Lecture du catalogue, à faire quand sa place est libre.
pub(super) type Work<T> =
    Box<dyn for<'a> FnOnce(&'a tokio_postgres::Client) -> BoxFuture<'a, Result<T, AppError>> + Send>;

/// Rend une page du catalogue, gardée une minute.
async fn suggested<T: Serialize>(
    state: &AppState,
    access: Access,
    key: report::Key,
    work: Work<T>,
) -> Result<Response, AppError> {
    let org = access.org_id.ok_or(AppError::NotFound)?;
    let body = state.reports.answer(&state.pool, org, Asked { key, refresh: false, settled: false }, work).await?;
    Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

/// Le mode sans bandeau n'ouvre ni condition ni répartition : leur catalogue n'y sert à rien.
fn described(scope: &QueryContext) -> Result<(), AppError> {
    if scope.exempt {
        return Err(exempt::closed("les propriétés et leurs valeurs n'y sont pas lues."));
    }
    Ok(())
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/insights",
    operation_id = "insights_list",
    tag = "analyses",
    summary = "Lister les analyses enregistrées",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("q" = Option<String>, Query, description = "Celles dont le nom contient ce texte."),
        ("kind" = Option<String>, Query, description = "Celles d'un type : `trends`, `stickiness`, `lifecycle`, `funnel`, `retention` ou `paths`."),
        ("limit" = Option<i64>, Query, description = "Analyses par page, de 1 à 200 (50 par défaut)."),
        ("cursor" = Option<String>, Query, description = "`next_cursor` de la page précédente."),
    ),
    responses(
        (status = 200, description = "Analyses, de la dernière modifiée à la plus ancienne.", body = InsightList),
        (status = 400, description = "Curseur invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<InsightList>, AppError> {
    let limit = cursor::limit(params.get("limit").and_then(|limit| limit.parse().ok()), 50, 200);
    let after = match Cursor::decode(List::Insights, params.get("cursor").map(String::as_str))? {
        Some(cursor) => Some((cursor.at, cursor.int_id()?)),
        None => None,
    };
    let search = params.get("q").map(|text| clip(text, MAX_NAME_CHARS)).filter(|text| !text.is_empty());
    let kind = params.get("kind");
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    let mut rows = client
        .query(
            &format!(
                "SELECT {COLUMNS} FROM {TABLE}
                  WHERE i.project_id = $1 AND i.deleted_at IS NULL
                    AND ($2::text IS NULL OR strpos(lower(i.name), lower($2)) > 0)
                    AND ($3::timestamptz IS NULL OR (i.updated_at, i.id) < ($3, $4))
                    AND ($6::text IS NULL OR i.kind = $6)
                  ORDER BY i.updated_at DESC, i.id DESC LIMIT $5"
            ),
            &[&project, &search, &after.map(|(at, _)| at), &after.map(|(_, id)| id), &(limit + 1), &kind],
        )
        .await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let insights: Vec<InsightSummary> = rows.iter().map(|row| summary(&principal, row)).collect();
    let next_cursor =
        insights.last().filter(|_| more).map(|last| Cursor::encode(List::Insights, last.updated_at, last.id));
    Ok(Json(InsightList { insights, next_cursor }))
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/insights",
    operation_id = "insights_create",
    tag = "analyses",
    summary = "Enregistrer une analyse",
    description = "Enregistre une définition (`docs/analyses.md`), avec les droits de lire ce qu'elle lit.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    request_body = NewInsight,
    responses(
        (status = 200, description = "L'analyse enregistrée.", body = Insight),
        (status = 400, description = "Nom vide ou définition invalide (`bad_request`).", body = ErrorBody),
        (status = 503, description = "Trop de points à calculer (`too_heavy`) : la définition n'est pas enregistrée.", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    super::JsonBody(body): super::JsonBody<NewInsight>,
) -> Result<Json<Insight>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::None)
            .await?;
    let name = named(&body.name)?;
    let query = accepted(&**client, &principal, project, body.query).await?;
    let tx = client.transaction().await?;
    let id = insert(&tx, &access, project, &name, &query).await?;
    let row = tx.query_one(&format!("SELECT {COLUMNS} FROM {TABLE} WHERE i.id = $1"), &[&id]).await?;
    tx.commit().await?;
    Ok(Json(Insight {
        summary: summary(&principal, &row),
        query: Some(query),
        restricted: false,
        dashboards: 0,
        shared: false,
    }))
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/insights/{insight_id}",
    operation_id = "insights_get",
    tag = "analyses",
    summary = "Lire une analyse enregistrée",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("insight_id" = i64, Path, description = "Identifiant de l'analyse")),
    responses(
        (status = 200, description = "L'analyse et sa définition.", body = Insight),
        (status = 409, description = "Enregistrée par une version plus récente de Synalyse (`conflict`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
) -> Result<Json<Insight>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::Insight(id)).await?;
    let row = saved(&**client, project, id, "").await?;
    Ok(Json(shown(&**client, &principal, project, &row).await?))
}

/// Analyse du projet, telle qu'en base. `lock` : `FOR UPDATE OF i`, avant de la modifier.
async fn saved(client: &impl GenericClient, project: i64, id: i64, lock: &str) -> Result<Row, AppError> {
    let text =
        format!("SELECT {COLUMNS} FROM {TABLE} WHERE i.id = $1 AND i.project_id = $2 AND i.deleted_at IS NULL {lock}");
    client.query_opt(&text, &[&id, &project]).await?.ok_or(AppError::NotFound)
}

#[utoipa::path(
    patch,
    path = "/projects/{project_id}/insights/{insight_id}",
    operation_id = "insights_update",
    tag = "analyses",
    summary = "Modifier une analyse enregistrée",
    description = "Change son nom, sa définition, ou les deux.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("insight_id" = i64, Path, description = "Identifiant de l'analyse")),
    request_body = InsightChanges,
    responses(
        (status = 200, description = "L'analyse modifiée.", body = Insight),
        (status = 400, description = "Nom vide ou définition invalide (`bad_request`).", body = ErrorBody),
        (status = 409, description = "Enregistrée par une version plus récente de Synalyse (`conflict`).", body = ErrorBody),
        (status = 503, description = "Trop de points à calculer (`too_heavy`) : la définition n'est pas enregistrée.", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
    super::JsonBody(body): super::JsonBody<InsightChanges>,
) -> Result<Json<Insight>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::Insight(id))
            .await?;
    let name = body.name.as_deref().map(named).transpose()?;
    let query = match body.query {
        Some(query) => Some(accepted(&**client, &principal, project, query).await?),
        None => None,
    };
    let tx = client.transaction().await?;
    let row = saved(&*tx, project, id, "FOR UPDATE OF i").await?;
    let before = definition(&row)?;
    let (old, name) = (row.get::<_, String>(1), name.unwrap_or_else(|| row.get(1)));
    let query = query.unwrap_or_else(|| before.clone());
    // Un enregistrement sans changement n'écrit rien, ni ici ni au journal.
    if let Some((before, after)) = edited((&old, &before), (&name, &query)) {
        kept(&*tx, &principal, &access, id).await?;
        tx.execute(
            "UPDATE insights SET name = $2, kind = $3, query = $4, updated_at = now() WHERE id = $1",
            &[&id, &name, &query.kind(), &json!(query)],
        )
        .await?;
        audit::record(&*tx, access.audit("insight.update").target("insight", id).changes(&before, &after)).await?;
    }
    let row = saved(&*tx, project, id, "").await?;
    tx.commit().await?;
    Ok(Json(shown(&**client, &principal, project, &row).await?))
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/insights/{insight_id}",
    operation_id = "insights_delete",
    tag = "analyses",
    summary = "Supprimer une analyse enregistrée",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("insight_id" = i64, Path, description = "Identifiant de l'analyse")),
    responses((status = 200, description = "Analyse supprimée.", body = doc::Deleted)),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn delete(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::Insight(id))
            .await?;
    let tx = client.transaction().await?;
    // Une analyse d'un autre site n'existe pas, qu'un lien la montre ou non.
    saved(&*tx, project, id, "FOR UPDATE OF i").await?;
    kept(&*tx, &principal, &access, id).await?;
    let row = tx
        .query_opt(
            "UPDATE insights SET deleted_at = now() WHERE id = $1 AND project_id = $2 AND deleted_at IS NULL
             RETURNING name, kind",
            &[&id, &project],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    deleted(&tx, &access, id, &row).await?;
    tx.commit().await?;
    Ok(Json(json!({ "deleted": id })))
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/insights/{insight_id}/report",
    operation_id = "insights_report",
    tag = "analyses",
    summary = "Calculer une analyse enregistrée",
    description = "Calcule la définition sur sa période, ou sur celle que donne l'adresse. Les filtres s'ajoutent \
                   aux conditions de la définition.",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("insight_id" = i64, Path, description = "Identifiant de l'analyse"),
        AnswerParams,
        doc::FilterParams,
    ),
    responses(
        (status = 200, description = "Une courbe par série, par formule et par valeur de la répartition.", body = Answer),
        (status = 400, description = "Période ou filtre invalide, objectif disparu (`bad_request`).", body = ErrorBody),
        (status = 409, description = "Enregistrée par une version plus récente de Synalyse (`conflict`).", body = ErrorBody),
        (status = 503, description = "Calcul trop lourd (`too_heavy`), ou trop de calculs à la fois (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn report(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::Insight(id))
            .await?;
    let query = definition(&saved(&**client, project, id, "").await?)?;
    if query.reads_people() {
        people(&**client, &principal, project, Resource::Insight(id)).await?;
    }
    answered(&state, client, access, query, &params).await
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/insights/preview",
    operation_id = "insights_preview",
    tag = "analyses",
    summary = "Calculer une définition sans l'enregistrer",
    description = "Lecture seule : la portée `read` suffit, sauf si la définition lit une propriété d'événement ou \
                   de personne, ou le titre d'une page (`read_personal`).",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), AnswerParams, doc::FilterParams),
    request_body = insight::Query,
    responses(
        (status = 200, description = "Une courbe par série, par formule et par valeur de la répartition.", body = Answer),
        (status = 400, description = "Définition, période ou filtre invalide (`bad_request`).", body = ErrorBody),
        (status = 503, description = "Calcul trop lourd (`too_heavy`), ou trop de calculs à la fois (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn preview(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(params): Query<HashMap<String, String>>,
    super::JsonBody(query): super::JsonBody<insight::Query>,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    let query = query.checked().map_err(AppError::BadRequest)?;
    if query.reads_people() {
        people(&**client, &principal, project, Resource::None).await?;
    }
    answered(&state, client, access, query, &params).await
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/insights/next",
    operation_id = "insights_next",
    tag = "analyses",
    summary = "Où vont ceux qui s'arrêtent à une étape",
    description = "La page que voient ensuite, dans la même visite, ceux qui franchissent cette étape d'un entonnoir et \
                   pas la suivante ; sans ordre, ceux qui ont fait autant d'étapes que la lettre a de rang. La répartition de \
                   l'entonnoir n'y compte pas. Fermé sur un site mesuré sans bandeau (403).",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("step" = String, Query, description = "Lettre de l'étape, sauf la dernière."),
        AnswerParams,
        doc::FilterParams,
    ),
    request_body = insight::Query,
    responses(
        (status = 200, description = "Les cinq pages les plus suivies, et ceux qui quittent le site.", body = Next),
        (status = 400, description = "Définition, étape, période ou filtre invalide (`bad_request`).", body = ErrorBody),
        (status = 503, description = "Calcul trop lourd (`too_heavy`), ou trop de calculs à la fois (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn next(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(mut params): Query<HashMap<String, String>>,
    super::JsonBody(query): super::JsonBody<insight::Query>,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    let query = query.checked().map_err(AppError::BadRequest)?;
    if query.reads_people() {
        people(&**client, &principal, project, Resource::None).await?;
    }
    let step = params.remove("step").unwrap_or_default();
    let steps = if query.kind() == "funnel" { query.series() } else { &[] };
    let rank = (steps.iter().position(|one| one.id == step).filter(|rank| rank + 1 < steps.len()))
        .ok_or_else(|| AppError::bad("« step » attendu : la lettre d'une étape d'entonnoir, sauf la dernière."))?;
    let (org, plan, refresh) = planned(client, access, query, &params).await?;
    let key = report::key(&("next", plan.key(), rank));
    let asked = Asked { key, refresh, settled: plan.settled() };
    let work: Work<Option<Next>> = Box::new(move |client| Box::pin(async move { plan.next(client, rank).await }));
    let body = state.reports.answer(&state.pool, org, asked, work).await?;
    Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/insights/contrast",
    operation_id = "insights_contrast",
    tag = "analyses",
    summary = "Ce qui distingue ceux qui vont au bout",
    description = "Compare ceux qui vont au bout d'un entonnoir à ceux qui s'arrêtent en chemin : pages vues et événements \
                   faits entre l'entrée et la dernière étape, traits de la visite, propriétés de la personne ou d'un \
                   événement. Ne rend que les écarts d'au moins deux points que le hasard ne donnerait pas une fois sur \
                   mille. La répartition de l'entonnoir n'y compte pas. Lire des propriétés demande le droit de voir les \
                   personnes. Fermé sur un site mesuré sans bandeau (403).",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        AnswerParams,
        doc::FilterParams,
    ),
    request_body = Contrasted,
    responses(
        (status = 200, description = "Les écarts, du plus grand au plus petit.", body = Contrast),
        (status = 400, description = "Définition, événement, période ou filtre invalide (`bad_request`).", body = ErrorBody),
        (status = 503, description = "Calcul trop lourd (`too_heavy`), ou trop de calculs à la fois (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn contrast(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(params): Query<HashMap<String, String>>,
    super::JsonBody(Contrasted { query, among, event }): super::JsonBody<Contrasted>,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    let query = query.checked().map_err(AppError::BadRequest)?;
    if query.reads_people() || matches!(among, Among::Person | Among::Event) {
        people(&**client, &principal, project, Resource::None).await?;
    }
    if query.kind() != "funnel" {
        return Err(AppError::bad("« query » attendu : la définition d'un entonnoir."));
    }
    let event = event.unwrap_or_default();
    if (among == Among::Event) == event.is_empty()
        || event.contains('\0')
        || event.chars().count() > insight::MAX_NAME_CHARS
    {
        return Err(AppError::bad("« event » attendu : le nom d'un événement, avec « among » à « event » seulement."));
    }
    let (org, plan, refresh) = planned(client, access, query, &params).await?;
    let key = report::key(&("contrast", plan.key(), among, &event));
    let asked = Asked { key, refresh, settled: plan.settled() };
    let work: Work<Option<Contrast>> =
        Box::new(move |client| Box::pin(async move { plan.contrast(client, among, &event).await }));
    let body = state.reports.answer(&state.pool, org, asked, work).await?;
    Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/insights/people",
    operation_id = "insights_behind",
    tag = "analyses",
    summary = "Les personnes derrière un nombre",
    description = "Les personnes que compte un nombre d'une analyse : une série à une date, une étape d'un entonnoir ou \
                   ceux qui s'y arrêtent, une case d'une rétention, une étape du cycle de vie ou d'un parcours. Les visiteurs anonymes sont \
                   comptés, pas listés. Demande le droit de voir les personnes ; fermé sur un site mesuré sans bandeau (403).",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("limit" = Option<i64>, Query, description = "Personnes par page, de 1 à 1 000 (50 par défaut)."),
        ("cursor" = Option<String>, Query, description = "`next_cursor` de la page précédente."),
        AnswerParams,
        doc::FilterParams,
    ),
    request_body = Behind,
    responses(
        (status = 200, description = "Une page de personnes, et combien elles sont en tout.", body = PeopleBehind),
        (status = 400, description = "Définition, nombre, période, filtre ou curseur invalide (`bad_request`).", body = ErrorBody),
        (status = 503, description = "Calcul trop lourd (`too_heavy`), ou trop de calculs à la fois (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn behind(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(mut params): Query<HashMap<String, String>>,
    super::JsonBody(Behind { query, point }): super::JsonBody<Behind>,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ViewPeople, Resource::None).await?;
    let query = query.checked().map_err(AppError::BadRequest)?;
    let limit = cursor::limit(params.remove("limit").and_then(|limit| limit.parse().ok()), 50, 1000);
    let after = match Cursor::decode(List::Behind, params.remove("cursor").as_deref())? {
        Some(cursor) => Some((cursor.at, cursor.int_id()?)),
        None => None,
    };
    let (org, plan, _) = planned(client, access, query, &params).await?;
    let work: Work<Crowd> =
        Box::new(move |client| Box::pin(async move { plan.people(client, &point, after, limit).await }));
    let found = state.reports.once(&state.pool, org, work).await?;
    Ok(Json(PeopleBehind::from(found)).into_response())
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/insights/catalog/events",
    operation_id = "insights_events",
    tag = "analyses",
    summary = "Événements connus du site",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    responses((status = 200, description = "Noms des événements des trente derniers jours, du plus fréquent au plus rare.", body = EventCatalog)),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn events(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    let scope = project_scope(&**client, project).await?;
    drop(client);
    let work: Work<EventCatalog> = Box::new(move |client| {
        Box::pin(async move {
            Ok(EventCatalog { events: catalog::events(client, &scope, Utc::now()).await?, rounded: scope.exempt })
        })
    });
    suggested(&state, access, report::key(&("events", project, scope.exempt)), work).await
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/insights/catalog/properties",
    operation_id = "insights_properties",
    tag = "analyses",
    summary = "Propriétés connues du site",
    description = "Lues sur les 5 000 derniers événements, personnes ou groupes : des suggestions, pas une mesure. Les \
                   propriétés des personnes et des groupes demandent la portée `read_personal`. Fermé (403) pour un site \
                   mesuré sans bandeau.",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("on" = String, Query, description = "`event`, `person` ou `group`."),
        ("event" = Option<String>, Query, description = "Seulement celles de cet événement."),
        ("group" = Option<String>, Query, description = "Avec `group` : la clé du type de groupe."),
    ),
    responses(
        (status = 200, description = "Propriétés, de la plus fréquente à la plus rare.", body = PropertyCatalog),
        (status = 400, description = "Paramètre invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn properties(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    let Wanted { on, event, group, .. } = Wanted::parse(&params, false)?;
    let scope = project_scope(&**client, project).await?;
    described(&scope)?;
    if matches!(on, insight::On::Person | insight::On::Group) {
        people(&**client, &principal, project, Resource::None).await?;
    }
    drop(client);
    let key = report::key(&("properties", project, on, &event, &group));
    let work: Work<PropertyCatalog> = Box::new(move |client| {
        Box::pin(async move {
            let (event, group) = (event.as_deref(), group.as_deref());
            let properties = catalog::properties(client, &scope, on, event, group, Utc::now()).await?;
            Ok(PropertyCatalog { properties })
        })
    });
    suggested(&state, access, key, work).await
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/insights/catalog/values",
    operation_id = "insights_values",
    tag = "analyses",
    summary = "Valeurs connues d'une propriété",
    description = "Lues sur les 5 000 derniers événements, visites, personnes ou groupes. Les valeurs d'une propriété \
                   d'événement, de personne ou de groupe, et les titres de page, demandent la portée `read_personal`. Fermé (403) pour un \
                   site mesuré sans bandeau.",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("on" = String, Query, description = "`event`, `page`, `session`, `person` ou `group`."),
        ("key" = String, Query, description = "Propriété, ou trait de la page ou de la visite. D'un groupe : `type:propriété`."),
        ("event" = Option<String>, Query, description = "Seulement celles de cet événement."),
        ("q" = Option<String>, Query, description = "Seulement celles qui contiennent ce texte."),
    ),
    responses(
        (status = 200, description = "Cinquante valeurs au plus, de la plus fréquente à la plus rare.", body = ValueCatalog),
        (status = 400, description = "Paramètre invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn values(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    let Wanted { on, key, event, search, .. } = Wanted::parse(&params, true)?;
    let property = Property { on, key: key.unwrap_or_default() }.checked().map_err(AppError::BadRequest)?;
    let scope = project_scope(&**client, project).await?;
    described(&scope)?;
    if insight::names_people(property.on, &property.key) {
        people(&**client, &principal, project, Resource::None).await?;
    }
    drop(client);
    let key = report::key(&("values", project, &property, &event, &search));
    let work: Work<ValueCatalog> = Box::new(move |client| {
        Box::pin(async move {
            let (event, search) = (event.as_deref(), search.as_deref());
            Ok(ValueCatalog { values: catalog::values(client, &scope, &property, event, search, Utc::now()).await? })
        })
    });
    suggested(&state, access, key, work).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
    }

    #[test]
    fn the_address_gives_a_period_or_nothing() {
        let read = |pairs: &[(&str, &str)]| asked(&params(pairs));
        assert_eq!(read(&[("browser", "Firefox")]).unwrap(), (None, false));
        assert_eq!(read(&[("period", "7d"), ("refresh", "true")]).unwrap(), (Some(Period::Named(Preset::Days7)), true));
        let days = Span { from: "2026-12-01".parse().unwrap(), to: "2026-12-07".parse().unwrap() };
        assert_eq!(read(&[("from", "2026-12-01"), ("to", "2026-12-07")]).unwrap().0, Some(Period::Days(days)));
        for wrong in [
            &[("from", "2026-12-01")][..],
            &[("from", "2026-12-07"), ("to", "2026-12-01")],
            &[("from", "2026-12-01"), ("to", "2026-12-07"), ("period", "7d")],
            &[("period", "6w")],
            &[("refresh", "1")],
            &[("navigateur", "Firefox")],
        ] {
            assert!(matches!(read(wrong), Err(AppError::BadRequest(_))), "{wrong:?}");
        }
    }

    /// Le journal dit ce que lit une analyse, jamais la valeur d'une condition, et tout changement s'y voit.
    #[test]
    fn the_audit_trail_names_no_one() {
        let query = |email: &str, chart: &str| -> insight::Query {
            serde_json::from_value(json!({
                "kind": "trends", "look": { "chart": chart },
                "series": [{ "events": ["Commande"], "filters": [
                    { "on": "person", "key": "email", "op": "is", "values": [email] }] }, { "goal": 3 }, {}],
                "breakdown": { "by": [{ "on": "session", "key": "device" }] },
            }))
            .unwrap()
        };
        let one = traced("Ventes", &query("a@exemple.fr", "line"));
        assert!(!one.to_string().contains("exemple"), "{one}");
        assert_eq!(one["series"], json!([["Commande"], { "goal": 3 }, "*"]));
        assert_eq!((&one["conditions"], &one["breakdown"]), (&json!(["person.email"]), &json!(["session.device"])));
        let before = query("a@exemple.fr", "line");
        assert_eq!(edited(("Ventes", &before), ("Ventes", &before.clone())), None);
        for (name, after, seen) in [
            ("Ventes", query("b@exemple.fr", "line"), json!({ "definition": { "changed": true } })),
            ("Ventes", query("a@exemple.fr", "bars"), json!({ "definition": { "changed": true } })),
            ("Achats", before.clone(), json!({ "name": "Achats" })),
        ] {
            let (old, new) = edited(("Ventes", &before), (name, &after)).unwrap();
            assert_eq!(audit::diff(&old, &new).1, seen);
        }
    }
}
