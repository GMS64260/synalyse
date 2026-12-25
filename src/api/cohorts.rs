//! Cohortes : des personnes réunies par des règles, ou rangées dans une liste.

use std::collections::{BTreeSet, HashMap};

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Utc};
use deadpool_postgres::Transaction;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::GenericClient;
use utoipa::ToSchema;

use super::doc;
use super::insights::{Behind, PeopleBehind, Work, people, planned};
use super::stats::project_scope;
use crate::AppState;
use crate::analysis::cohort::{Rule, Rules};
use crate::analysis::insight::What;
use crate::auth::Principal;
use crate::authz::{self, Access, On, Permission, Resource};
use crate::error::{AppError, ErrorBody};
use crate::ingest::{canonical, clip};
use crate::jobs::{self, Task};
use crate::meta::cohorts::{self as store, Draft};
use crate::meta::persons;
use crate::store::QueryContext;
use crate::store::pg::behind::{self, Crowd, Who};
use crate::store::pg::members;
use crate::{audit, exempt, share};

const MAX_NAME_CHARS: usize = 100;
const MAX_NOTE_CHARS: usize = 500;
/// Personnes ajoutées à une liste ou retirées en une demande.
const MAX_PEOPLE: usize = 10_000;
/// Personnes qu'une liste reçoit d'une analyse, au plus.
const MOST_TAKEN: i64 = 100_000;

#[derive(Serialize, ToSchema)]
pub struct CohortBody {
    id: i64,
    name: String,
    note: String,
    /// `rules` : ses personnes suivent ses règles. `list` : elles n'y entrent et n'en sortent qu'à la main.
    kind: &'static str,
    /// Null pour une liste, ou pour des règles écrites par une version plus récente de Synalyse.
    rules: Option<Rules>,
    /// Combien de personnes elle réunissait au dernier calcul.
    people: i64,
    /// Instant de ce calcul ; null tant qu'il n'a pas eu lieu.
    computed_at: Option<DateTime<Utc>>,
    /// Un calcul est demandé : il aboutit d'ordinaire en quelques secondes.
    pending: bool,
    /// Pourquoi le dernier calcul n'a pas abouti. Elle garde alors les personnes du précédent.
    error: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<store::Cohort> for CohortBody {
    fn from(one: store::Cohort) -> Self {
        let store::Cohort { id, name, note, rules, list, people, computed_at, pending, error, created_at, updated_at } =
            one;
        let kind = if list { "list" } else { "rules" };
        Self { id, name, note, kind, rules, people, computed_at, pending, error, created_at, updated_at }
    }
}

#[derive(Serialize, ToSchema)]
pub struct CohortList {
    cohorts: Vec<CohortBody>,
}

#[derive(Serialize, ToSchema)]
pub struct CohortDetail {
    #[serde(flatten)]
    cohort: CohortBody,
    /// Ce qui s'en sert.
    used_by: CohortUses,
}

#[derive(Serialize, ToSchema)]
pub struct CohortUses {
    /// Cohortes dont une règle la cite.
    cohorts: Vec<CohortName>,
    /// Analyses enregistrées du site qui la lisent.
    insights: i64,
    /// Tableaux de bord du site dont une condition la lit.
    dashboards: i64,
}

#[derive(Serialize, ToSchema)]
pub struct CohortName {
    id: i64,
    name: String,
}

/// Cohorte à créer : des règles, une liste de personnes, ou une copie.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CohortDraft {
    /// Cent caractères au plus.
    name: String,
    /// Cinq cents caractères au plus.
    #[serde(default)]
    note: String,
    /// Absent : une liste, qui prend ses personnes de `from`, ou commence vide.
    #[serde(default)]
    rules: Option<Rules>,
    #[serde(default)]
    from: Option<CohortSource>,
}

/// D'où une liste prend ses personnes.
#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CohortSource {
    /// Les personnes derrière un nombre d'une analyse, cent mille au plus.
    Insight(Box<Behind>),
    /// Celles d'une autre cohorte du site, telles qu'elles sont.
    Cohort(i64),
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CohortChanges {
    /// Absent : inchangé.
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    note: Option<String>,
    /// Refusées pour une liste.
    #[serde(default)]
    rules: Option<Rules>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CohortPreview {
    rules: Rules,
}

/// Personnes à ranger dans une liste ou à en retirer, dix mille au plus en tout.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CohortPeople {
    /// Numéros de fiches, en texte.
    #[serde(default)]
    add: Vec<String>,
    /// Identifiants que le site donne à ses utilisateurs.
    #[serde(default)]
    add_users: Vec<String>,
    /// Numéros de fiches, en texte.
    #[serde(default)]
    remove: Vec<String>,
}

#[derive(Serialize, ToSchema)]
pub struct CohortPeopleDone {
    added: i64,
    removed: i64,
    /// Identifiants ou numéros sans fiche sur ce site.
    unknown: usize,
    /// Personnes de la liste, désormais.
    people: i64,
}

fn named(name: &str) -> Result<String, AppError> {
    let name = clip(name, MAX_NAME_CHARS);
    if name.is_empty() { Err(AppError::bad("Donnez un nom à la cohorte.")) } else { Ok(name) }
}

/// Site qui suit des personnes ; le mode sans bandeau ne le permet pas.
async fn followed(client: &impl GenericClient, project: i64) -> Result<QueryContext, AppError> {
    let scope = project_scope(client, project).await?;
    if scope.exempt { Err(exempt::closed("les personnes n'y sont pas suivies.")) } else { Ok(scope) }
}

/// Règles reçues, prêtes à être calculées : leurs objectifs et leurs cohortes existent.
async fn accepted(client: &impl GenericClient, project: i64, id: Option<i64>, rules: Rules) -> Result<Rules, AppError> {
    let rules = rules.checked().map_err(AppError::BadRequest)?;
    let goals: Vec<i64> = rules.goals().into_iter().collect();
    let text = "SELECT COUNT(*) FROM goals WHERE project_id = $1 AND id = ANY($2) AND deleted_at IS NULL";
    let known: i64 = client.query_one(text, &[&project, &goals]).await?.get(0);
    if known < goals.len() as i64 {
        return Err(AppError::bad("Un objectif que comptent ces règles n'existe pas sur ce site."));
    }
    store::nest(client, project, id, &rules).await?;
    Ok(rules)
}

/// Ce que le journal d'audit garde d'une cohorte : ce que lisent ses règles, sans les valeurs ni la note, qui peuvent
/// nommer quelqu'un.
fn traced(draft: &Draft<'_>) -> Value {
    let what = |rule: &Rule| -> Value {
        let mut out = json!(rule);
        let kind = out["kind"].take();
        let deeds: Vec<Value> = rule
            .deeds()
            .map(|one| match one.what() {
                What::Everything => json!("*"),
                What::Events(names) => json!(names),
                What::Page(path) => json!(path),
                What::Goal(id) => json!({ "goal": id }),
            })
            .collect();
        match rule {
            Rule::Person(one) => json!({ "kind": kind, "key": one.filter.key }),
            Rule::Cohort(one) => json!({ "kind": kind, "cohort": one.cohort, "not": one.not }),
            _ => json!({ "kind": kind, "what": deeds, "not": out["not"].as_bool().unwrap_or(false) }),
        }
    };
    let rules = draft.rules.map(|rules| rules.rules().map(what).collect::<Vec<_>>());
    json!({ "name": draft.name, "kind": if rules.is_some() { "rules" } else { "list" }, "rules": rules })
}

/// Retient ce qui changerait ce que montre un lien de partage.
async fn kept(tx: &Transaction<'_>, principal: &Principal, access: &Access, id: i64) -> Result<(), AppError> {
    let project = access.project_id.ok_or(AppError::NotFound)?;
    if share::gathers(&**tx, project, id).await? { share::retain(&**tx, principal, access).await } else { Ok(()) }
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/cohorts",
    operation_id = "cohorts_list",
    tag = "cohortes",
    summary = "Lister les cohortes",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    responses((status = 200, description = "Cohortes du site, par nom.", body = CohortList)),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
) -> Result<Json<CohortList>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project), Permission::ViewPeople, Resource::None).await?;
    let cohorts = store::list(&**client, project).await?.into_iter().map(CohortBody::from).collect();
    Ok(Json(CohortList { cohorts }))
}

async fn detail(client: &impl GenericClient, project: i64, id: i64) -> Result<Json<CohortDetail>, AppError> {
    let cohort = store::get(client, project, id).await?.into();
    let store::Uses { cohorts, insights, dashboards } = store::uses(client, project, id).await?;
    let cohorts = cohorts.into_iter().map(|(id, name)| CohortName { id, name }).collect();
    Ok(Json(CohortDetail { cohort, used_by: CohortUses { cohorts, insights, dashboards } }))
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/cohorts/{cohort_id}",
    operation_id = "cohorts_get",
    tag = "cohortes",
    summary = "Lire une cohorte",
    description = "Ses personnes se lisent par `GET /projects/{project_id}/visitors?cohort=…`.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("cohort_id" = i64, Path, description = "Identifiant de la cohorte")),
    responses((status = 200, description = "La cohorte, et ce qui s'en sert.", body = CohortDetail)),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
) -> Result<Json<CohortDetail>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project), Permission::ViewPeople, Resource::Cohort(id)).await?;
    detail(&**client, project, id).await
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/cohorts",
    operation_id = "cohorts_create",
    tag = "cohortes",
    summary = "Créer une cohorte",
    description = "Avec `rules`, ses personnes se calculent en quelques secondes, puis chaque heure. Sans elles, c'est une \
                   liste. Demande aussi le droit de voir les personnes ; fermé sur un site mesuré sans bandeau (403).",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        super::insights::AnswerParams,
        doc::FilterParams,
    ),
    request_body = CohortDraft,
    responses(
        (status = 200, description = "La cohorte créée.", body = CohortDetail),
        (status = 400, description = "Nom vide, règles invalides, ou trop de cohortes (`bad_request`).", body = ErrorBody),
        (status = 503, description = "Calcul des personnes d'une analyse trop lourd (`too_heavy`) ; trop de calculs à la fois, ou cohorte à copier qui se calcule encore (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(params): Query<HashMap<String, String>>,
    super::JsonBody(CohortDraft { name, note, rules, from }): super::JsonBody<CohortDraft>,
) -> Result<Json<CohortDetail>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::None)
            .await?;
    people(&**client, &principal, project, Resource::None).await?;
    followed(&**client, project).await?;
    let (name, note) = (named(&name)?, clip(&note, MAX_NOTE_CHARS));
    if rules.is_some() && from.is_some() {
        return Err(AppError::bad("Donnez des règles, ou d'où prendre les personnes, pas les deux."));
    }
    if !params.is_empty() && !matches!(from, Some(CohortSource::Insight(_))) {
        return Err(AppError::bad("Une période ou un filtre ne vaut que pour les personnes d'une analyse."));
    }
    let copied = if let Some(CohortSource::Cohort(id)) = from { Some(id) } else { None };
    let taken = match from {
        None => None,
        Some(CohortSource::Cohort(id)) => Some(members::of(id)),
        Some(CohortSource::Insight(behind)) => {
            let Behind { query, point } = *behind;
            let query = query.checked().map_err(AppError::BadRequest)?;
            let (org, plan, _) = planned(client, access, query, &params).await?;
            let work: Work<Vec<i64>> =
                Box::new(move |client| Box::pin(async move { plan.actors(client, &point, MOST_TAKEN + 1).await }));
            let found = state.reports.once(&state.pool, org, work).await?;
            if found.len() as i64 > MOST_TAKEN {
                return Err(AppError::bad("Une liste prend cent mille personnes au plus. Raccourcissez la période."));
            }
            client = state.pool.get().await?;
            Some(Who::known(found))
        }
    };
    let tx = client.transaction().await?;
    store::lock(&*tx, project).await?;
    if let Some(id) = copied {
        store::hold(&*tx, project, id).await?;
    }
    let rules = match rules {
        Some(rules) => Some(accepted(&*tx, project, None, rules).await?),
        None => None,
    };
    let draft = Draft { name: &name, note: &note, rules: rules.as_ref() };
    let id = store::insert(&*tx, project, &draft, access.user_id()).await?;
    if rules.is_none() {
        let mut more = false;
        if let Some(who) = taken {
            members::note(&*tx, id, who, false).await?;
            more = members::settle(&*tx, project, id).await?.more;
        }
        // Une liste nombreuse finit de se remplir sans faire attendre.
        if more { store::fill(&*tx, id).await? } else { store::listed(&*tx, project, id).await? }
    } else {
        jobs::wake(&*tx, Task::Cohorts).await?;
    }
    audit::record(&*tx, access.audit("cohort.create").target("cohort", id).after(traced(&draft))).await?;
    tx.commit().await?;
    detail(&**client, project, id).await
}

#[utoipa::path(
    patch,
    path = "/projects/{project_id}/cohorts/{cohort_id}",
    operation_id = "cohorts_update",
    tag = "cohortes",
    summary = "Modifier une cohorte",
    description = "Son nom, sa note ou ses règles. D'autres règles la recalculent ; d'ici là, elle garde ses personnes.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("cohort_id" = i64, Path, description = "Identifiant de la cohorte")),
    request_body = CohortChanges,
    responses(
        (status = 200, description = "La cohorte modifiée.", body = CohortDetail),
        (status = 400, description = "Nom vide ou règles invalides (`bad_request`).", body = ErrorBody),
        (status = 409, description = "Règles écrites par une version plus récente de Synalyse (`conflict`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
    super::JsonBody(CohortChanges { name, note, rules }): super::JsonBody<CohortChanges>,
) -> Result<Json<CohortDetail>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::Cohort(id))
            .await?;
    people(&**client, &principal, project, Resource::Cohort(id)).await?;
    followed(&**client, project).await?;
    let name = name.as_deref().map(named).transpose()?;
    let tx = client.transaction().await?;
    store::lock(&*tx, project).await?;
    let before = store::get(&*tx, project, id).await?;
    if before.list && rules.is_some() {
        return Err(AppError::bad("Une liste n'a pas de règles : ses personnes s'y ajoutent à la main."));
    }
    if !before.list && before.rules.is_none() {
        return Err(AppError::Conflict("Ces règles ont été écrites par une version plus récente de Synalyse.".into()));
    }
    let rules = match rules {
        Some(rules) => Some(accepted(&*tx, project, Some(id), rules).await?),
        None => before.rules.clone(),
    };
    let (name, note) = (
        name.unwrap_or_else(|| before.name.clone()),
        note.map_or(before.note.clone(), |note| clip(&note, MAX_NOTE_CHARS)),
    );
    let old = Draft { name: &before.name, note: &before.note, rules: before.rules.as_ref() };
    let new = Draft { name: &name, note: &note, rules: rules.as_ref() };
    // Un enregistrement sans changement n'écrit rien, ni ici ni au journal.
    if (old.name, old.note, old.rules) != (new.name, new.note, new.rules) {
        kept(&tx, &principal, &access, id).await?;
        store::update(&*tx, id, &new).await?;
        jobs::wake(&*tx, Task::Cohorts).await?;
        let (was, mut is) = (traced(&old), traced(&new));
        for (what, changed) in [("definition", old.rules != new.rules), ("note", old.note != new.note)] {
            if changed {
                is[what] = json!({ "changed": true });
            }
        }
        audit::record(&*tx, access.audit("cohort.update").target("cohort", id).changes(&was, &is)).await?;
    }
    tx.commit().await?;
    detail(&**client, project, id).await
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/cohorts/{cohort_id}",
    operation_id = "cohorts_delete",
    tag = "cohortes",
    summary = "Supprimer une cohorte",
    description = "Ses personnes ne changent pas. Une analyse qui la lisait demande alors d'en choisir une autre.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("cohort_id" = i64, Path, description = "Identifiant de la cohorte")),
    responses(
        (status = 200, description = "Cohorte supprimée.", body = doc::Deleted),
        (status = 409, description = "Une autre cohorte la cite (`conflict`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn delete(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::Cohort(id))
            .await?;
    // Qui ne voit pas les personnes n'efface pas ce qui les réunit. Un site passé sans bandeau, lui, se range encore.
    match people(&**client, &principal, project, Resource::Cohort(id)).await {
        Ok(()) | Err(AppError::Closed(_)) => {}
        Err(other) => return Err(other),
    }
    let tx = client.transaction().await?;
    store::lock(&*tx, project).await?;
    let before = store::get(&*tx, project, id).await?;
    let uses = store::uses(&*tx, project, id).await?;
    if let Some((_, name)) = uses.cohorts.first() {
        return Err(AppError::Conflict(format!("La cohorte « {name} » s'en sert. Changez d'abord ses règles.")));
    }
    kept(&tx, &principal, &access, id).await?;
    tx.execute("DELETE FROM cohorts WHERE id = $1", &[&id]).await?;
    let draft = Draft { name: &before.name, note: &before.note, rules: before.rules.as_ref() };
    audit::record(&*tx, access.audit("cohort.delete").target("cohort", id).before(traced(&draft))).await?;
    tx.commit().await?;
    Ok(Json(json!({ "deleted": id })))
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/cohorts/{cohort_id}/refresh",
    operation_id = "cohorts_refresh",
    tag = "cohortes",
    summary = "Recalculer une cohorte",
    description = "Le calcul passe devant les autres ; `pending` devient faux quand il a eu lieu.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("cohort_id" = i64, Path, description = "Identifiant de la cohorte")),
    responses((status = 200, description = "La cohorte, en attente de son calcul.", body = CohortDetail)),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn refresh(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
) -> Result<Json<CohortDetail>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::Cohort(id))
        .await?;
    people(&**client, &principal, project, Resource::Cohort(id)).await?;
    followed(&**client, project).await?;
    store::get(&**client, project, id).await?;
    store::ask(&**client, id).await?;
    detail(&**client, project, id).await
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/cohorts/preview",
    operation_id = "cohorts_preview",
    tag = "cohortes",
    summary = "Essayer des règles",
    description = "Combien de personnes ces règles réunissent maintenant, et les dernières venues d'entre elles. Rien \
                   n'est enregistré.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    request_body = CohortPreview,
    responses(
        (status = 200, description = "Les dix dernières venues, et combien elles sont en tout.", body = PeopleBehind),
        (status = 400, description = "Règles invalides (`bad_request`).", body = ErrorBody),
        (status = 503, description = "Calcul trop lourd (`too_heavy`), ou trop de calculs à la fois (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn preview(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    super::JsonBody(CohortPreview { rules }): super::JsonBody<CohortPreview>,
) -> Result<Json<PeopleBehind>, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ViewPeople, Resource::None).await?;
    let org = access.org_id.ok_or(AppError::NotFound)?;
    let scope = followed(&**client, project).await?;
    let rules = accepted(&**client, project, None, rules).await?;
    drop(client);
    let work: Work<Crowd> = Box::new(move |client| {
        Box::pin(async move {
            let who = members::chosen(client, &scope, &rules, Utc::now()).await?;
            behind::read(client, project, who, false, None, 10).await
        })
    });
    Ok(Json(state.reports.once(&state.pool, org, work).await?.into()))
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/cohorts/{cohort_id}/people",
    operation_id = "cohorts_arrange",
    tag = "cohortes",
    summary = "Ranger des personnes dans une liste",
    description = "Ajoute puis retire. Un identifiant ou un numéro sans fiche est compté dans `unknown`. Refusé pour une \
                   cohorte qui suit des règles. Corps d'un Mio au plus : au-delà, envoyez en plusieurs fois.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("cohort_id" = i64, Path, description = "Identifiant de la cohorte")),
    request_body = CohortPeople,
    responses(
        (status = 200, description = "Ce qui a changé.", body = CohortPeopleDone),
        (status = 400, description = "Pas une liste, personne à ranger, ou trop de monde (`bad_request`).", body = ErrorBody),
        (status = 413, description = "Corps de plus d'un Mio (`payload_too_large`).", body = ErrorBody),
        (status = 503, description = "La liste se remplit encore, ou serveur saturé (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn arrange(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
    super::JsonBody(CohortPeople { add, add_users, remove }): super::JsonBody<CohortPeople>,
) -> Result<Json<CohortPeopleDone>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::Cohort(id))
            .await?;
    people(&**client, &principal, project, Resource::Cohort(id)).await?;
    followed(&**client, project).await?;
    let asked = add.len() + add_users.len() + remove.len();
    if asked == 0 || asked > MAX_PEOPLE {
        return Err(AppError::bad(format!("De une à {MAX_PEOPLE} personnes par demande.")));
    }
    // Un numéro mal écrit n'est celui de personne.
    let number = |text: &String| text.trim().parse::<i64>().ok();
    let numbers = |list: &[String]| list.iter().filter_map(number).collect::<BTreeSet<i64>>();
    let unread = add.iter().filter(|text| number(text).is_none()).count();
    let users: BTreeSet<String> = add_users.iter().map(|text| canonical(&clip(text, 200)).0).collect();
    let (wanted, gone) = (numbers(&add), numbers(&remove));
    let tx = client.transaction().await?;
    store::lock(&*tx, project).await?;
    let before = store::get(&*tx, project, id).await?;
    if !before.list {
        return Err(AppError::bad("Cette cohorte suit des règles. Copiez-la en liste pour choisir ses personnes."));
    }
    if before.pending {
        return Err(store::filling("Cette liste se remplit encore"));
    }
    let found = persons::users(&*tx, project, &users.iter().cloned().collect::<Vec<_>>()).await?;
    let known = persons::present(&*tx, project, &wanted.iter().copied().collect::<Vec<_>>()).await?;
    let unknown = unread + (wanted.len() - known.len()) + (users.len() - found.len());
    let mut people: Vec<i64> = found.into_iter().chain(known).collect();
    people.sort_unstable();
    people.dedup();
    members::note(&*tx, id, Who::known(people), false).await?;
    let mut added = 0;
    loop {
        let pack = members::settle(&*tx, project, id).await?;
        added += pack.came;
        if !pack.more {
            break;
        }
    }
    let removed = tx
        .execute(
            "DELETE FROM cohort_people WHERE cohort_id = $1 AND person_id = ANY($2)",
            &[&id, &gone.into_iter().collect::<Vec<_>>()],
        )
        .await? as i64;
    if added + removed > 0 {
        kept(&tx, &principal, &access, id).await?;
        store::listed(&*tx, project, id).await?;
        let entry = access.audit("cohort.people").target("cohort", id);
        audit::record(&*tx, entry.after(json!({ "added": added, "removed": removed }))).await?;
    }
    let people = members::count(&*tx, id).await?;
    tx.commit().await?;
    Ok(Json(CohortPeopleDone { added, removed, unknown, people }))
}
