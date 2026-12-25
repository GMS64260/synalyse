//! Groupes : ce que les personnes d'un site ont en commun, une entreprise ou un club, et ce qu'on en sait.
//!
//! Le site donne un type (« entreprise ») et une clé à chacun ; un type se crée au premier groupe reçu. Un site mesuré sans
//! bandeau n'en garde aucun : ses droits sur les personnes y sont fermés, et ceux-ci avec.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::GenericClient;
use utoipa::{IntoParams, ToSchema};

use super::cursor::{self, Cursor, List};
use super::people::{EventsQuery, feed_after, feed_json, like_pattern, parse_visitor};
use super::person::{PersonChange, busy};
use super::stats::project_scope;
use super::{JsonBody, doc};
use crate::AppState;
use crate::audit;
use crate::auth::Principal;
use crate::authz::{self, On, Permission, Resource};
use crate::error::{AppError, ErrorBody};
use crate::ingest::clip;
use crate::meta::groups::{self as store, File, Kind};
use crate::meta::persons;
use crate::store::pg::people;

const MAX_NAME_CHARS: usize = 60;
/// Jours d'activité que montre la fiche d'un groupe.
const RECENT_DAYS: i64 = 90;
/// Personnes que montre la fiche d'un groupe.
const PEOPLE: i64 = 50;
/// Groupes que montre la fiche d'une personne.
const GROUPS: usize = 20;

#[derive(Serialize, ToSchema)]
pub struct GroupType {
    /// Clé que le site envoie.
    key: String,
    /// Nom affiché ; vide : la clé.
    name: String,
    /// Combien de groupes de ce type ont une fiche ; null pour un site mesuré sans bandeau.
    groups: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct GroupTypes {
    /// Cinq au plus, dans l'ordre où le site les a envoyés.
    types: Vec<GroupType>,
    /// Combien le site peut en avoir.
    most: usize,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupTypeChanges {
    /// Soixante caractères au plus ; vide : sa clé sert de nom.
    name: String,
}

#[derive(Serialize, ToSchema)]
pub struct GroupBody {
    /// Identifiant interne, en texte : il dépasse la précision des nombres JavaScript.
    id: String,
    /// Clé que le site lui donne.
    key: String,
    /// Sa propriété `name`, ou à défaut sa clé.
    name: String,
    /// Son premier événement ; null tant que le site n'a fait que parler de lui.
    first_seen: Option<DateTime<Utc>>,
    last_seen: DateTime<Utc>,
    /// Propriétés du groupe.
    #[schema(value_type = Object)]
    traits: Value,
}

impl From<File> for GroupBody {
    fn from(file: File) -> Self {
        let name = file.name();
        let File { id, place: _, key, properties, first_seen, last_seen } = file;
        Self { id: id.to_string(), key, name, first_seen, last_seen, traits: properties }
    }
}

#[derive(Serialize, ToSchema)]
pub struct GroupList {
    groups: Vec<GroupBody>,
    /// Curseur de la page suivante ; null à la dernière.
    next_cursor: Option<String>,
}

/// Une personne passée dans ce groupe.
#[derive(Serialize, ToSchema)]
pub struct GroupMember {
    /// Identifiant interne, en texte.
    id: String,
    /// Identifiant d'utilisateur donné par le site, pour une personne identifiée.
    user: Option<String>,
    /// Son dernier événement dans ce groupe.
    last_seen: DateTime<Utc>,
    /// Propriétés de la personne.
    #[schema(value_type = Object)]
    traits: Value,
}

#[derive(Serialize, ToSchema)]
pub struct GroupDetail {
    #[serde(flatten)]
    group: GroupBody,
    /// Clé de son type.
    r#type: String,
    /// Activité des quatre-vingt-dix derniers jours, lue sur ses 20 000 derniers événements au plus.
    recent: GroupRecent,
}

#[derive(Serialize, ToSchema)]
pub struct GroupRecent {
    sessions: i64,
    /// Personnes et visiteurs anonymes.
    visitors: i64,
    /// Le groupe a eu plus d'événements que ceux qui sont lus : ces nombres sont des minimums.
    partial: bool,
    /// Cinquante personnes reconnues au plus, de la plus récemment vue à la plus ancienne.
    people: Vec<GroupMember>,
}

/// Un groupe où une personne a agi dernièrement.
#[derive(Serialize, ToSchema)]
pub struct GroupOfPerson {
    /// Identifiant interne, en texte.
    id: String,
    /// Clé de son type.
    r#type: String,
    /// Nom affiché de ce type, ou à défaut sa clé.
    type_name: String,
    /// Sa propriété `name`, ou à défaut sa clé.
    name: String,
    /// Dernier événement de cette personne dans ce groupe.
    last_seen: DateTime<Utc>,
}

/// Groupes où cette personne a agi depuis quatre-vingt-dix jours, du plus récent au plus ancien, vingt au plus.
pub(super) async fn of_person(
    client: &impl GenericClient,
    project: i64,
    person: i64,
) -> Result<Vec<GroupOfPerson>, AppError> {
    let kinds = store::kinds(client, project).await?;
    if kinds.is_empty() {
        return Ok(Vec::new());
    }
    let set = persons::actor_set(client, project, person).await?;
    let last = people::groups_of(client, project, &set, Utc::now() - Duration::days(RECENT_DAYS)).await?;
    let ids: Vec<i64> = last.keys().copied().collect();
    let mut files = store::several(client, project, &ids).await?;
    files.sort_by_key(|file| (Reverse(last[&file.id]), file.id));
    files.truncate(GROUPS);
    let shown = |file: File| {
        let Kind { key, name, .. } = kinds.iter().find(|kind| kind.place == file.place)?;
        Some(GroupOfPerson {
            id: file.id.to_string(),
            r#type: key.clone(),
            type_name: if name.is_empty() { key.clone() } else { name.clone() },
            name: file.name(),
            last_seen: last[&file.id],
        })
    };
    Ok(files.into_iter().filter_map(shown).collect())
}

/// Type du site, par sa clé.
async fn kind(client: &impl GenericClient, project: i64, key: &str) -> Result<Kind, AppError> {
    store::kinds(client, project).await?.into_iter().find(|kind| kind.key == key).ok_or(AppError::NotFound)
}

/// Fiche d'un groupe, et son type.
async fn found(client: &impl GenericClient, project: i64, id: i64) -> Result<(File, Kind), AppError> {
    let file = store::get(client, project, id).await?.ok_or(AppError::NotFound)?;
    let kinds = store::kinds(client, project).await?;
    let kind = kinds.into_iter().find(|kind| kind.place == file.place).ok_or(AppError::NotFound)?;
    Ok((file, kind))
}

async fn held(client: &impl GenericClient, project: i64) -> Result<GroupTypes, AppError> {
    // Passé sans bandeau, un site ne montre plus de nombre exact ; ses types restent, pour les retirer.
    let exempt = project_scope(client, project).await?.exempt;
    let totals = store::totals(client, project).await?;
    let count = |kind: &Kind| (!exempt).then(|| totals.get(&kind.place).copied().unwrap_or_default());
    let types = store::kinds(client, project).await?.into_iter();
    let types = types.map(|kind| GroupType { groups: count(&kind), key: kind.key, name: kind.name }).collect();
    Ok(GroupTypes { types, most: store::TYPES })
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/groups/types",
    operation_id = "groups_types",
    tag = "groupes",
    summary = "Types de groupes d'un site",
    description = "Ce que le site a envoyé avec `synalyse('group', type, clé)`, cinq types au plus.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    responses((status = 200, description = "Les types, et combien de groupes chacun réunit.", body = GroupTypes)),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn types(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
) -> Result<Json<GroupTypes>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    Ok(Json(held(&**client, project).await?))
}

#[utoipa::path(
    patch,
    path = "/projects/{project_id}/groups/types/{type_key}",
    operation_id = "groups_rename",
    tag = "groupes",
    summary = "Nommer un type de groupe",
    description = "Le nom que montre l'interface. La clé, que le site envoie, ne change pas.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("type_key" = String, Path, description = "Clé du type")),
    request_body = GroupTypeChanges,
    responses((status = 200, description = "Les types du site.", body = GroupTypes)),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn rename(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, key)): Path<(i64, String)>,
    JsonBody(GroupTypeChanges { name }): JsonBody<GroupTypeChanges>,
) -> Result<Json<GroupTypes>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::None)
            .await?;
    let name = clip(&name, MAX_NAME_CHARS);
    let tx = client.transaction().await?;
    let before = store::rename(&tx, project, &key, &name).await?;
    if before != name {
        let entry = access.audit("group_type.update").target("group_type", &key);
        audit::record(&*tx, entry.changes(&json!({ "name": before }), &json!({ "name": name }))).await?;
    }
    tx.commit().await?;
    Ok(Json(held(&**client, project).await?))
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/groups/types/{type_key}",
    operation_id = "groups_retire",
    tag = "groupes",
    summary = "Retirer un type de groupe",
    description = "Efface toutes ses fiches et libère sa place, sans retour possible. Les visites restent ; une analyse qui \
                   le citait demande alors d'en choisir un autre. Si le site l'envoie encore, il se recrée, vide.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("type_key" = String, Path, description = "Clé du type")),
    responses(
        (status = 200, description = "Les types qui restent.", body = GroupTypes),
        (status = 503, description = "Des visites de ce type s'écrivent au même moment : réessayer (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn retire(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, key)): Path<(i64, String)>,
) -> Result<Json<GroupTypes>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::AdminProject, Resource::None).await?;
    let tx = client.transaction().await?;
    let groups = store::retire(&tx, project, &key).await.map_err(busy)?;
    let entry = access.audit("group_type.delete").target("group_type", &key).before(json!({ "groups": groups }));
    audit::record(&*tx, entry).await?;
    tx.commit().await?;
    Ok(Json(held(&**client, project).await?))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GroupsQuery {
    /// Clé du type de groupe.
    r#type: String,
    /// Groupes par page, de 1 à 200 (50 par défaut).
    #[serde(default)]
    limit: Option<i64>,
    /// Curseur rendu par la page précédente (`next_cursor`) ; absent pour la première.
    #[serde(default)]
    cursor: Option<String>,
    /// Texte cherché dans la clé et le nom.
    #[serde(default)]
    q: Option<String>,
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/groups",
    operation_id = "groups_list",
    tag = "groupes",
    summary = "Lister les groupes d'un type",
    description = "Du plus récemment vu au plus ancien, par pages. Fermé (403) pour un site mesuré sans bandeau.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), GroupsQuery),
    responses(
        (status = 200, description = "Une page de groupes.", body = GroupList),
        (status = 400, description = "Paramètre manquant ou curseur illisible (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(query): Query<GroupsQuery>,
) -> Result<Json<GroupList>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project), Permission::ViewPeople, Resource::None).await?;
    let limit = cursor::limit(query.limit, 50, 200);
    let after = match Cursor::decode(List::Groups, query.cursor.as_deref())? {
        Some(cursor) => Some((cursor.at, cursor.int_id()?)),
        None => None,
    };
    let kind = kind(&**client, project, &query.r#type).await?;
    let search = query.q.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(like_pattern);
    let mut found = store::list(&**client, project, kind.place, after, search.as_deref(), limit + 1).await?;
    let more = found.len() as i64 > limit;
    found.truncate(limit as usize);
    let last = found.last().filter(|_| more);
    let next_cursor = last.map(|one| Cursor::encode(List::Groups, one.last_seen, one.id));
    Ok(Json(GroupList { groups: found.into_iter().map(GroupBody::from).collect(), next_cursor }))
}

async fn detail(client: &impl GenericClient, project: i64, id: i64) -> Result<GroupDetail, AppError> {
    let (file, kind) = found(client, project, id).await?;
    let since = Utc::now() - Duration::days(RECENT_DAYS);
    let activity = people::group_activity(client, project, (kind.place, id), since, PEOPLE).await?;
    let ids: Vec<i64> = activity.people.iter().map(|(person, _)| *person).collect();
    let mut persons = persons::several(client, project, &ids).await?;
    let member = |(person, last_seen): (i64, DateTime<Utc>)| {
        let person = persons.swap_remove(persons.iter().position(|one| one.id == person)?);
        Some(GroupMember { id: person.id.to_string(), user: person.user, last_seen, traits: person.properties })
    };
    let recent = GroupRecent {
        sessions: activity.sessions,
        visitors: activity.visitors,
        partial: activity.partial,
        people: activity.people.into_iter().filter_map(member).collect(),
    };
    Ok(GroupDetail { group: file.into(), r#type: kind.key, recent })
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/groups/{group_id}",
    operation_id = "groups_get",
    tag = "groupes",
    summary = "Fiche d'un groupe",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("group_id" = String, Path, description = "Identifiant interne du groupe, en texte")),
    responses((status = 200, description = "Le groupe, ses propriétés et qui y est passé dernièrement.", body = GroupDetail)),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, group)): Path<(i64, String)>,
) -> Result<Json<GroupDetail>, AppError> {
    let client = state.pool.get().await?;
    let id = parse_visitor(&group)?;
    authz::check(&**client, &principal, On::Project(project), Permission::ViewPeople, Resource::Group(id)).await?;
    Ok(Json(detail(&**client, project, id).await?))
}

#[utoipa::path(
    patch,
    path = "/projects/{project_id}/groups/{group_id}",
    operation_id = "groups_update",
    tag = "groupes",
    summary = "Corriger les propriétés d'un groupe",
    description = "Pose ou retire des propriétés, cent au plus et huit Kio. Le site peut les changer à son tour. Le journal \
                   garde les noms des propriétés changées, jamais leurs valeurs.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("group_id" = String, Path, description = "Identifiant interne du groupe, en texte")),
    request_body = PersonChange,
    responses(
        (status = 200, description = "La fiche après le changement.", body = GroupDetail),
        (status = 400, description = "Propriété refusée, ou trop de propriétés (`bad_request`).", body = ErrorBody),
        (status = 503, description = "La fiche change au même moment : réessayer (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, group)): Path<(i64, String)>,
    JsonBody(body): JsonBody<PersonChange>,
) -> Result<Json<GroupDetail>, AppError> {
    let mut client = state.pool.get().await?;
    let id = parse_visitor(&group)?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManagePeople, Resource::Group(id))
            .await?;
    let change = body.checked()?;
    let tx = client.transaction().await?;
    let changed = store::change(&tx, project, id, change).await.map_err(busy)?;
    if !changed.is_empty() {
        let entry = access.audit("group.update").target("group", id).after(json!({ "properties": changed }));
        audit::record(&*tx, entry).await?;
    }
    tx.commit().await?;
    Ok(Json(detail(&**client, project, id).await?))
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/groups/{group_id}",
    operation_id = "groups_delete",
    tag = "groupes",
    summary = "Supprimer la fiche d'un groupe",
    description = "Sa clé et ses propriétés disparaissent, sans retour possible. Les visites restent et le groupe compte \
                   toujours dans les analyses, sans nom. Si le site l'envoie encore, une fiche vide se recrée.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("group_id" = String, Path, description = "Identifiant interne du groupe, en texte")),
    responses((status = 200, description = "Fiche supprimée.", body = GroupDeleted)),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn delete(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, group)): Path<(i64, String)>,
) -> Result<Json<GroupDeleted>, AppError> {
    let mut client = state.pool.get().await?;
    let id = parse_visitor(&group)?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::AdminProject, Resource::Group(id))
            .await?;
    let tx = client.transaction().await?;
    if !store::forget(&tx, project, id).await? {
        return Err(AppError::NotFound);
    }
    audit::record(&*tx, access.audit("group.delete").target("group", id)).await?;
    tx.commit().await?;
    Ok(Json(GroupDeleted { deleted: id.to_string() }))
}

#[derive(Serialize, ToSchema)]
pub struct GroupDeleted {
    /// Identifiant du groupe supprimé, en texte.
    deleted: String,
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/groups/{group_id}/events",
    operation_id = "groups_events",
    tag = "groupes",
    summary = "Fil d'un groupe",
    description = "Pages vues et événements faits dans ce groupe, du plus récent au plus ancien, par pages, avec la personne \
                   qui les a faits quand elle est reconnue.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("group_id" = String, Path, description = "Identifiant interne du groupe, en texte"), EventsQuery),
    responses(
        (status = 200, description = "Une page du fil.", body = doc::GroupFeed),
        (status = 400, description = "Curseur illisible (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn events(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, group)): Path<(i64, String)>,
    Query(query): Query<EventsQuery>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    let id = parse_visitor(&group)?;
    authz::check(&**client, &principal, On::Project(project), Permission::ViewPeople, Resource::Group(id)).await?;
    let (limit, after) = feed_after(query)?;
    let (_, kind) = found(&**client, project, id).await?;
    let mut rows = people::group_feed(&**client, project, (kind.place, id), after, limit + 1).await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let who: BTreeSet<i64> = rows.iter().filter_map(|(_, actor)| *actor).collect();
    let known = persons::several(&**client, project, &who.into_iter().collect::<Vec<_>>()).await?;
    let next = rows.last().filter(|_| more).map(|(event, _)| Cursor::encode(List::Feed, event.ts, &event.uuid));
    let line = |(event, actor): &(people::FeedEvent, Option<i64>)| {
        let mut line = feed_json(event);
        let person = known.iter().find(|one| Some(one.id) == *actor);
        line["visitor"] = json!(person.map(|one| one.id.to_string()));
        line["user"] = json!(person.and_then(|one| one.user.as_ref()));
        line
    };
    Ok(Json(json!({ "events": rows.iter().map(line).collect::<Vec<_>>(), "next_cursor": next })))
}
