//! Tableaux de bord : les enregistrer, et calculer leurs tuiles.
//!
//! Un tableau appartient à un site, et ses tuiles montrent les analyses enregistrées de tous les sites de la même
//! organisation (`crate::analysis::board`, `docs/tableaux.md`). Chaque lecteur n'y voit que ce que ses droits lui
//! ouvrent : la tuile d'un site qu'il ne lit pas lui arrive fermée, et une condition qui peut nommer quelqu'un ne
//! lui est pas donnée s'il n'a pas le droit de voir les personnes. L'enregistrer ne lui fait donc rien perdre de
//! ce qu'il n'a pas vu.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::{GenericClient, Row, Transaction};
use utoipa::ToSchema;

use super::cursor::{self, Cursor, List};
use super::insights::{self, accepted, computed, people, readable};
use super::stats::project_scope;
use crate::AppState;
use crate::analysis::board::{self, Content, Settings, Tile};
use crate::analysis::insight;
use crate::audit;
use crate::auth::Principal;
use crate::authz::{self, Access, On, Permission, Resource, Rights, Shown};
use crate::error::{AppError, ErrorBody};
use crate::ingest::clip;
use crate::insights::{Answer, Plan};
use crate::share;

const COLUMNS: &str = "d.id, d.project_id, d.name, d.created_at, d.updated_at, NULLIF(u.name, ''),
    (SELECT count(*) FROM jsonb_path_query(d.content, '$.groups[*].tiles[*]')), d.version, d.content";
const TABLE: &str = "dashboards d LEFT JOIN users u ON u.id = d.created_by";
const MAX_NAME_CHARS: usize = 100;
/// Tableaux d'autres sites rappelés dans la liste d'un site.
const MAX_ELSEWHERE: i64 = 50;

/// Tableau de bord, sans son contenu.
#[derive(Serialize, ToSchema)]
pub struct DashboardSummary {
    id: i64,
    /// Site auquel il appartient.
    project_id: i64,
    name: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    /// Nom de qui l'a créé ; null si un jeton l'a fait, si son compte n'existe plus, ou si l'appelant est un jeton.
    created_by: Option<String>,
    /// Nombre de tuiles.
    tiles: i64,
}

/// Page de tableaux, du dernier modifié au plus ancien.
#[derive(Serialize, ToSchema)]
pub struct DashboardList {
    dashboards: Vec<DashboardSummary>,
    /// Tableaux d'autres sites qui montrent une analyse de celui-ci ; sur la première page seulement.
    elsewhere: Vec<DashboardElsewhere>,
    /// Curseur de la page suivante ; null à la dernière.
    next_cursor: Option<String>,
}

/// Tableau d'un autre site.
#[derive(Serialize, ToSchema)]
pub struct DashboardElsewhere {
    id: i64,
    name: String,
    project_id: i64,
    /// Nom de ce site.
    project: String,
}

/// Tableau de bord, tel que l'appelant peut le lire.
#[derive(Serialize, ToSchema)]
pub struct Dashboard {
    #[serde(flatten)]
    summary: DashboardSummary,
    /// À rendre avec une modification : elle est refusée si le tableau a changé depuis.
    version: i64,
    content: Content,
    /// Analyses de ses tuiles ouvertes. Une tuile dont l'analyse n'y est pas en montrait une qui a été supprimée.
    insights: Vec<TileInsight>,
    /// Vrai s'il porte des conditions qui peuvent nommer quelqu'un, et que l'appelant n'a pas le droit de voir les
    /// personnes. Elles manquent ici, et le contenu ne se modifie pas.
    restricted: bool,
    /// Vrai si un lien de partage le montre au public.
    shared: bool,
}

/// Analyse que montre une tuile.
#[derive(Serialize, ToSchema)]
pub struct TileInsight {
    id: i64,
    project_id: i64,
    /// Nom de son site.
    project: String,
    name: String,
    /// Sa définition ; null si elle n'est pas `open`.
    query: Option<insight::Query>,
    state: TileState,
    /// Vrai si un autre tableau la montre aussi.
    elsewhere: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TileState {
    Open,
    /// Elle lit des propriétés qui peuvent nommer quelqu'un, et l'appelant n'a pas le droit de voir les personnes.
    Restricted,
    /// Une version plus récente de Synalyse l'a enregistrée.
    Newer,
}

/// Tableau à créer.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewDashboard {
    /// Nom (100 caractères au plus).
    name: String,
    #[serde(default)]
    content: Content,
    /// Analyses à enregistrer avec lui : tout est enregistré, ou rien.
    #[serde(default)]
    insights: Vec<NewTileInsight>,
}

/// Analyse à enregistrer pour une tuile.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewTileInsight {
    /// Identifiant de la tuile qui la montrera, vide jusque-là.
    tile: String,
    /// Site de l'analyse ; absent : celui du tableau.
    project_id: Option<i64>,
    name: String,
    query: insight::Query,
}

/// Ce qui change dans un tableau ; un champ absent reste tel quel.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DashboardChanges {
    /// Celle du tableau qu'on modifie.
    version: i64,
    /// Nom (100 caractères au plus).
    name: Option<String>,
    content: Option<Content>,
}

/// Calcul d'une tuile.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TileQuestion {
    /// Réglages communs à essayer, à la place de ceux du tableau, tous ensemble. Rien n'est enregistré.
    settings: Option<Settings>,
    /// `true` : refait le calcul au lieu de rendre une réponse gardée.
    #[serde(default)]
    refresh: bool,
}

/// Tableau supprimé.
#[derive(Serialize, ToSchema)]
pub struct DashboardDeleted {
    deleted: i64,
    /// Analyses supprimées avec lui.
    insights: Vec<i64>,
}

fn named(name: &str) -> Result<String, AppError> {
    let name = clip(name, MAX_NAME_CHARS);
    if name.is_empty() { Err(AppError::bad("Donnez un nom au tableau.")) } else { Ok(name) }
}

fn summary(principal: &Principal, row: &Row) -> DashboardSummary {
    let member = matches!(principal, Principal::User { .. });
    DashboardSummary {
        id: row.get(0),
        project_id: row.get(1),
        name: row.get(2),
        created_at: row.get(3),
        updated_at: row.get(4),
        created_by: row.get::<_, Option<String>>(5).filter(|_| member),
        tiles: row.get(6),
    }
}

fn content(row: &Row) -> Result<Content, AppError> {
    serde_json::from_value(row.get(8))
        .map_err(|_| AppError::Conflict("Ce tableau a été enregistré par une version plus récente de Synalyse.".into()))
}

/// Tableau du projet, tel qu'en base. `lock` : `FOR UPDATE OF d`, avant de le modifier.
async fn saved(client: &impl GenericClient, project: i64, id: i64, lock: &str) -> Result<Row, AppError> {
    let text =
        format!("SELECT {COLUMNS} FROM {TABLE} WHERE d.id = $1 AND d.project_id = $2 AND d.deleted_at IS NULL {lock}");
    client.query_opt(&text, &[&id, &project]).await?.ok_or(AppError::NotFound)
}

/// Analyse citée par une tuile, telle qu'en base.
struct Cited {
    project: i64,
    name: String,
    /// None : écrite par une version plus récente.
    query: Option<insight::Query>,
    elsewhere: bool,
    /// Son site est mesuré sans bandeau de consentement.
    exempt: bool,
}

/// Ce que l'appelant voit des analyses et des sites d'un tableau.
struct View {
    project: i64,
    cited: BTreeMap<i64, Cited>,
    rights: HashMap<i64, Rights>,
}

impl View {
    /// `ids` : les analyses dont il est question. `dashboard` : ce tableau, qui ne compte pas parmi les autres.
    async fn load(
        client: &impl GenericClient,
        principal: &Principal,
        (org, project): (i64, i64),
        dashboard: Option<i64>,
        ids: BTreeSet<i64>,
    ) -> Result<Self, AppError> {
        let rows = client
            .query(
                "SELECT i.id, i.project_id, i.name, i.query,
                        EXISTS (SELECT 1 FROM dashboard_insights o JOIN dashboards d ON d.id = o.dashboard_id
                                 WHERE o.insight_id = i.id AND d.deleted_at IS NULL AND d.id IS DISTINCT FROM $3),
                        p.exempt_mode
                   FROM insights i JOIN projects p ON p.id = i.project_id
                  WHERE i.id = ANY($1) AND i.deleted_at IS NULL AND p.org_id = $2 AND p.archived_at IS NULL",
                &[&ids.into_iter().collect::<Vec<_>>(), &org, &dashboard],
            )
            .await?;
        let cited: BTreeMap<i64, Cited> = rows
            .iter()
            .map(|row| {
                let query = readable(row.get(3));
                let (project, name) = (row.get(1), row.get(2));
                (row.get(0), Cited { project, name, query, elsewhere: row.get(4), exempt: row.get(5) })
            })
            .collect();
        let mut projects: Vec<i64> = cited.values().map(|one| one.project).chain([project]).collect();
        projects.sort_unstable();
        projects.dedup();
        let rights = authz::rights(client, principal, org, &projects).await?;
        Ok(Self { project, cited, rights })
    }

    fn sees_people(&self, project: i64) -> bool {
        self.rights.get(&project).is_some_and(|rights| rights.people)
    }

    /// Site d'une tuile : celui de son analyse, ou celui du tableau si elle a été supprimée.
    fn site(&self, tile: &Tile) -> i64 {
        tile.insight.and_then(|id| self.cited.get(&id)).map_or(self.project, |one| one.project)
    }

    fn is_closed(&self, tile: &Tile) -> bool {
        tile.insight.is_some() && !self.rights.contains_key(&self.site(tile))
    }

    /// Vrai si une condition du tableau n'est pas donnée à l'appelant.
    fn hides(&self, content: &Content) -> bool {
        let own = |tile: &Tile| board::personal(&tile.own.filters) && !self.sees_people(self.site(tile));
        (board::personal(&content.settings.filters) && !self.sees_people(self.project))
            || content.tiles().any(|tile| !self.is_closed(tile) && own(tile))
    }

    /// Le contenu tel que l'appelant peut le lire.
    fn shown(&self, mut content: Content) -> Content {
        let open = |one: &insight::Condition| !insight::names_people(one.on, &one.key);
        if !self.sees_people(self.project) {
            content.settings.filters.retain(open);
        }
        for tile in content.tiles_mut() {
            if self.is_closed(tile) {
                let Tile { id, width, height, .. } = std::mem::take(tile);
                *tile = Tile { id, width, height, closed: true, ..Tile::default() };
            } else if !self.sees_people(self.site(tile)) {
                tile.own.filters.retain(open);
            }
        }
        content
    }

    /// Refuse un contenu qui montre, ou lit, ce que l'appelant ne voit pas. Ce qu'il n'a pas changé n'est pas revu :
    /// le tableau d'une collègue reste modifiable quand l'une de ses analyses a été supprimée.
    fn accepts(&self, content: &Content, saved: Option<&Content>) -> Result<(), AppError> {
        let settings = &content.settings;
        if saved.is_none_or(|saved| saved.settings.filters != settings.filters)
            && board::personal(&settings.filters)
            && !self.sees_people(self.project)
        {
            return Err(AppError::Forbidden);
        }
        for tile in content.changed(saved) {
            let known = tile.insight.is_some_and(|id| self.cited.contains_key(&id));
            if !known || self.is_closed(tile) {
                return Err(AppError::bad("L'analyse d'une tuile a été supprimée, ou ne vous est pas ouverte."));
            }
            if board::personal(&tile.own.filters) && !self.sees_people(self.site(tile)) {
                return Err(AppError::Forbidden);
            }
        }
        Ok(())
    }

    /// Le tableau tel que l'appelant peut le lire.
    fn dashboard(&self, principal: &Principal, row: &Row, content: Content, shared: bool) -> Dashboard {
        let restricted = self.hides(&content);
        let shown = content.insights();
        let insights = self
            .cited
            .iter()
            .filter(|(id, _)| shown.contains(id))
            .filter_map(|(id, one)| {
                let rights = self.rights.get(&one.project)?;
                let state = match &one.query {
                    None => TileState::Newer,
                    Some(query) if query.reads_people() && !rights.people => TileState::Restricted,
                    Some(_) => TileState::Open,
                };
                Some(TileInsight {
                    id: *id,
                    project_id: one.project,
                    project: rights.name.clone(),
                    name: one.name.clone(),
                    query: one.query.clone().filter(|_| state == TileState::Open),
                    state,
                    elsewhere: one.elsewhere,
                })
            })
            .collect();
        let content = self.shown(content);
        Dashboard { summary: summary(principal, row), version: row.get(7), content, insights, restricted, shared }
    }
}

/// Écrit quelles analyses un tableau montre.
async fn cite(tx: &Transaction<'_>, id: i64, content: &Content) -> Result<(), AppError> {
    let ids: Vec<i64> = content.insights().into_iter().collect();
    tx.execute("DELETE FROM dashboard_insights WHERE dashboard_id = $1 AND insight_id <> ALL($2)", &[&id, &ids])
        .await?;
    tx.execute(
        "INSERT INTO dashboard_insights (dashboard_id, insight_id) SELECT $1, id FROM insights WHERE id = ANY($2)
         ON CONFLICT DO NOTHING",
        &[&id, &ids],
    )
    .await?;
    Ok(())
}

/// Ce que le journal d'audit garde d'un tableau : ses analyses et ce que lisent ses conditions, sans leurs valeurs.
fn traced(name: &str, content: &Content) -> Value {
    let read = |one: &insight::Condition| format!("{}.{}", json!(one.on).as_str().unwrap_or_default(), one.key);
    let own = content.tiles().flat_map(|tile| &tile.own.filters);
    let conditions: BTreeSet<String> = content.settings.filters.iter().chain(own).map(read).collect();
    json!({ "name": name, "insights": content.insights(), "conditions": conditions })
}

/// Avant et après, pour le journal ; None si le tableau donne à lire la même chose : une tuile déplacée, un texte ou
/// une période n'y laissent rien.
fn edited(before: (&str, &Content), after: (&str, &Content)) -> Option<(Value, Value)> {
    let same = before.1.reads_like(after.1);
    if same && before.0 == after.0 {
        return None;
    }
    let (old, mut new) = (traced(before.0, before.1), traced(after.0, after.1));
    if !same {
        new["content"] = json!({ "changed": true });
    }
    Some((old, new))
}

/// Vérifie le droit d'enregistrer une analyse sur un autre site que celui du tableau.
async fn writes(client: &impl GenericClient, principal: &Principal, project: i64) -> Result<Access, AppError> {
    let access =
        authz::check(client, principal, On::Project(project), Permission::ManageDefinitions, Resource::None).await?;
    Ok(access)
}

/// Vérifie le droit de lire une analyse d'un autre site que celui du tableau.
async fn reads(client: &impl GenericClient, principal: &Principal, project: i64, id: i64) -> Result<(), AppError> {
    authz::check(client, principal, On::Project(project), Permission::ReadAnalytics, Resource::Insight(id)).await?;
    Ok(())
}

/// Retient ce qui changerait ce que montre un lien de partage : gérer les liens du site du tableau y suffit pour une
/// mise en page ou un texte ; pour ce qu'il donne à lire, ceux de chaque site montré.
async fn kept(
    client: &impl GenericClient,
    view: &View,
    (project, id): (i64, i64),
    (before, after): (&Content, &Content),
) -> Result<(), AppError> {
    let Some(live) = share::live(client, Shown::Dashboard(id)).await? else { return Ok(()) };
    let shown = after.insights();
    let cited = || view.cited.iter().filter(|(id, _)| shown.contains(id)).map(|(_, one)| one);
    let read = cited().map(|one| one.project).filter(|_| !before.reads_like(after));
    share::may_change(&view.rights, read.chain([project]))?;
    if live.open && cited().any(|one| one.exempt) {
        return Err(AppError::bad(
            "Ce tableau s'ouvre par un lien sans mot de passe : une analyse d'un site mesuré sans bandeau de \
             consentement ne peut pas s'y ajouter.",
        ));
    }
    Ok(())
}

fn org_of(access: &Access) -> Result<i64, AppError> {
    access.org_id.ok_or(AppError::NotFound)
}

/// Tableaux d'autres sites que l'appelant lit, et qui montrent une analyse de celui-ci.
async fn elsewhere(
    client: &impl GenericClient,
    principal: &Principal,
    (org, project): (i64, i64),
    search: &Option<String>,
) -> Result<Vec<DashboardElsewhere>, AppError> {
    let rows = client
        .query(
            "SELECT d.id, d.name, d.project_id FROM dashboards d JOIN projects p ON p.id = d.project_id
              WHERE d.project_id <> $1 AND d.deleted_at IS NULL AND p.org_id = $2 AND p.archived_at IS NULL
                AND ($3::text IS NULL OR strpos(lower(d.name), lower($3)) > 0)
                AND EXISTS (SELECT 1 FROM dashboard_insights o JOIN insights i ON i.id = o.insight_id
                             WHERE o.dashboard_id = d.id AND i.project_id = $1 AND i.deleted_at IS NULL)
              ORDER BY d.updated_at DESC, d.id DESC LIMIT $4",
            &[&project, &org, search, &MAX_ELSEWHERE],
        )
        .await?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let projects: Vec<i64> = rows.iter().map(|row| row.get(2)).collect();
    let rights = authz::rights(client, principal, org, &projects).await?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            let project_id = row.get(2);
            let project = rights.get(&project_id)?.name.clone();
            Some(DashboardElsewhere { id: row.get(0), name: row.get(1), project_id, project })
        })
        .collect())
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/dashboards",
    operation_id = "dashboards_list",
    tag = "tableaux de bord",
    summary = "Lister les tableaux de bord",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("q" = Option<String>, Query, description = "Ceux dont le nom contient ce texte."),
        ("limit" = Option<i64>, Query, description = "Tableaux par page, de 1 à 200 (50 par défaut)."),
        ("cursor" = Option<String>, Query, description = "`next_cursor` de la page précédente."),
    ),
    responses(
        (status = 200, description = "Tableaux, du dernier modifié au plus ancien.", body = DashboardList),
        (status = 400, description = "Curseur invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<DashboardList>, AppError> {
    let limit = cursor::limit(params.get("limit").and_then(|limit| limit.parse().ok()), 50, 200);
    let after = match Cursor::decode(List::Dashboards, params.get("cursor").map(String::as_str))? {
        Some(cursor) => Some((cursor.at, cursor.int_id()?)),
        None => None,
    };
    let search = params.get("q").map(|text| clip(text, MAX_NAME_CHARS)).filter(|text| !text.is_empty());
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await?;
    let mut rows = client
        .query(
            &format!(
                "SELECT {COLUMNS} FROM {TABLE}
                  WHERE d.project_id = $1 AND d.deleted_at IS NULL
                    AND ($2::text IS NULL OR strpos(lower(d.name), lower($2)) > 0)
                    AND ($3::timestamptz IS NULL OR (d.updated_at, d.id) < ($3, $4))
                  ORDER BY d.updated_at DESC, d.id DESC LIMIT $5"
            ),
            &[&project, &search, &after.map(|(at, _)| at), &after.map(|(_, id)| id), &(limit + 1)],
        )
        .await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let dashboards: Vec<DashboardSummary> = rows.iter().map(|row| summary(&principal, row)).collect();
    let next_cursor =
        dashboards.last().filter(|_| more).map(|last| Cursor::encode(List::Dashboards, last.updated_at, last.id));
    let elsewhere = match after {
        None => elsewhere(&**client, &principal, (org_of(&access)?, project), &search).await?,
        Some(_) => Vec::new(),
    };
    Ok(Json(DashboardList { dashboards, elsewhere, next_cursor }))
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/dashboards",
    operation_id = "dashboards_create",
    tag = "tableaux de bord",
    summary = "Créer un tableau de bord",
    description = "Crée un tableau (`docs/tableaux.md`) et, au besoin, les analyses de ses tuiles : tout est \
                   enregistré, ou rien.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    request_body = NewDashboard,
    responses(
        (status = 200, description = "Le tableau créé.", body = Dashboard),
        (status = 400, description = "Nom vide, contenu ou analyse invalide (`bad_request`).", body = ErrorBody),
        (status = 503, description = "Trop de points à calculer (`too_heavy`) : la définition n'est pas enregistrée.", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    super::JsonBody(body): super::JsonBody<NewDashboard>,
) -> Result<Json<Dashboard>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageDefinitions, Resource::None)
            .await?;
    let org = org_of(&access)?;
    let name = named(&body.name)?;
    let NewDashboard { mut content, insights: wanted, .. } = body;
    // Les tuiles à remplir citent une analyse qui n'existe pas, le temps de vérifier le reste.
    for (place, new) in wanted.iter().enumerate() {
        let free = |tile: &&mut Tile| {
            tile.id == new.tile && (&tile.insight, &tile.text, &tile.link, tile.closed) == (&None, &None, &None, false)
        };
        let tile = content.tiles_mut().find(free).ok_or_else(|| {
            AppError::bad("Chaque analyse à enregistrer remplit une tuile vide, désignée par son identifiant.")
        })?;
        tile.insight = Some(-1 - place as i64);
    }
    let mut content = content.checked().map_err(AppError::BadRequest)?;
    let mut sites = HashMap::from([(project, access)]);
    let mut fresh = Vec::with_capacity(wanted.len());
    for (place, new) in wanted.into_iter().enumerate() {
        let site = new.project_id.unwrap_or(project);
        if let std::collections::hash_map::Entry::Vacant(entry) = sites.entry(site) {
            let access = writes(&**client, &principal, site).await?;
            if access.org_id != Some(org) {
                return Err(AppError::bad("Un tableau réunit des sites de la même organisation."));
            }
            entry.insert(access);
        }
        let query = accepted(&**client, &principal, site, new.query).await?;
        let name = insights::named(&new.name)?;
        let cited = Cited { project: site, name, query: Some(query), elsewhere: false, exempt: false };
        fresh.push((-1 - place as i64, cited));
    }
    let mut view = View::load(&**client, &principal, (org, project), None, content.insights()).await?;
    let missing: Vec<i64> = sites.keys().copied().filter(|site| !view.rights.contains_key(site)).collect();
    view.rights.extend(authz::rights(&**client, &principal, org, &missing).await?);
    view.cited.extend(fresh);
    view.accepts(&content, None)?;

    let tx = client.transaction().await?;
    for tile in content.tiles_mut() {
        let Some(cited) = tile.insight.filter(|id| *id < 0).and_then(|id| view.cited.remove(&id)) else { continue };
        let query = cited.query.as_ref().ok_or(AppError::NotFound)?;
        let access = sites.get(&cited.project).ok_or(AppError::NotFound)?;
        let id = insights::insert(&tx, access, cited.project, &cited.name, query).await?;
        tile.insight = Some(id);
        view.cited.insert(id, cited);
    }
    let access = sites.get(&project).ok_or(AppError::NotFound)?;
    let id: i64 = tx
        .query_one(
            "INSERT INTO dashboards (project_id, name, content, created_by) VALUES ($1, $2, $3, $4) RETURNING id",
            &[&project, &name, &json!(content), &access.user_id()],
        )
        .await?
        .get(0);
    cite(&tx, id, &content).await?;
    let entry = access.audit("dashboard.create").target("dashboard", id).after(traced(&name, &content));
    audit::record(&*tx, entry).await?;
    let row = saved(&*tx, project, id, "").await?;
    tx.commit().await?;
    Ok(Json(view.dashboard(&principal, &row, content, false)))
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/dashboards/{dashboard_id}",
    operation_id = "dashboards_get",
    tag = "tableaux de bord",
    summary = "Lire un tableau de bord",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("dashboard_id" = i64, Path, description = "Identifiant du tableau")),
    responses(
        (status = 200, description = "Le tableau, son contenu et la définition de ses analyses.", body = Dashboard),
        (status = 409, description = "Enregistré par une version plus récente de Synalyse (`conflict`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
) -> Result<Json<Dashboard>, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::Dashboard(id))
            .await?;
    let row = saved(&**client, project, id, "").await?;
    let content = content(&row)?;
    let view = View::load(&**client, &principal, (org_of(&access)?, project), Some(id), content.insights()).await?;
    let shared = share::live(&**client, Shown::Dashboard(id)).await?.is_some();
    Ok(Json(view.dashboard(&principal, &row, content, shared)))
}

#[utoipa::path(
    patch,
    path = "/projects/{project_id}/dashboards/{dashboard_id}",
    operation_id = "dashboards_update",
    tag = "tableaux de bord",
    summary = "Modifier un tableau de bord",
    description = "Change son nom, son contenu, ou les deux. Le contenu se renvoie en entier, les tuiles fermées \
                   telles qu'elles ont été lues.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("dashboard_id" = i64, Path, description = "Identifiant du tableau")),
    request_body = DashboardChanges,
    responses(
        (status = 200, description = "Le tableau modifié.", body = Dashboard),
        (status = 400, description = "Nom vide ou contenu invalide (`bad_request`).", body = ErrorBody),
        (status = 409, description = "Modifié depuis la version donnée, ou enregistré par une version plus récente de Synalyse (`conflict`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
    super::JsonBody(body): super::JsonBody<DashboardChanges>,
) -> Result<Json<Dashboard>, AppError> {
    let mut client = state.pool.get().await?;
    let access = authz::check(
        &**client,
        &principal,
        On::Project(project),
        Permission::ManageDefinitions,
        Resource::Dashboard(id),
    )
    .await?;
    let name = body.name.as_deref().map(named).transpose()?;
    let tx = client.transaction().await?;
    let row = saved(&*tx, project, id, "FOR UPDATE OF d").await?;
    if row.get::<_, i64>(7) != body.version {
        return Err(AppError::Conflict("Ce tableau a changé entre-temps. Rechargez-le avant de le modifier.".into()));
    }
    let before = content(&row)?;
    let sent = body.content.is_some();
    let after = match body.content {
        Some(content) => content.restored(&before).and_then(Content::checked).map_err(AppError::BadRequest)?,
        None => before.clone(),
    };
    let ids = before.insights().into_iter().chain(after.insights()).collect();
    let view = View::load(&*tx, &principal, (org_of(&access)?, project), Some(id), ids).await?;
    if sent {
        if view.hides(&before) {
            return Err(AppError::Forbidden);
        }
        view.accepts(&after, Some(&before))?;
    }
    let (old, name) = (row.get::<_, String>(2), name.unwrap_or_else(|| row.get(2)));
    if (&old, &before) != (&name, &after) {
        kept(&*tx, &view, (project, id), (&before, &after)).await?;
        tx.execute(
            "UPDATE dashboards SET name = $2, content = $3, version = version + 1, updated_at = now() WHERE id = $1",
            &[&id, &name, &json!(after)],
        )
        .await?;
        cite(&tx, id, &after).await?;
    }
    if let Some((before, after)) = edited((&old, &before), (&name, &after)) {
        audit::record(&*tx, access.audit("dashboard.update").target("dashboard", id).changes(&before, &after)).await?;
    }
    let row = saved(&*tx, project, id, "").await?;
    let shared = share::live(&*tx, Shown::Dashboard(id)).await?.is_some();
    tx.commit().await?;
    Ok(Json(view.dashboard(&principal, &row, after, shared)))
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/dashboards/{dashboard_id}",
    operation_id = "dashboards_delete",
    tag = "tableaux de bord",
    summary = "Supprimer un tableau de bord",
    description = "Ses analyses restent, sauf avec `insights=true` : celles qu'aucun autre tableau ne montre, et que \
                   l'appelant peut supprimer, partent avec lui.",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("dashboard_id" = i64, Path, description = "Identifiant du tableau"),
        ("insights" = Option<bool>, Query, description = "Supprime aussi les analyses que seul ce tableau montre."),
    ),
    responses((status = 200, description = "Tableau supprimé.", body = DashboardDeleted)),
    security(("session" = []), ("jeton" = ["admin"]))
)]
pub async fn delete(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<DashboardDeleted>, AppError> {
    let mut client = state.pool.get().await?;
    let access = authz::check(
        &**client,
        &principal,
        On::Project(project),
        Permission::ManageDefinitions,
        Resource::Dashboard(id),
    )
    .await?;
    let too = match params.get("insights").map(String::as_str) {
        None | Some("false") => false,
        Some("true") => true,
        Some(_) => return Err(AppError::bad("« insights » vaut true ou false.")),
    };
    let row = saved(&**client, project, id, "").await?;
    // Un tableau illisible se supprime quand même : ses analyses, elles, restent.
    let cited = content(&row).map(|content| content.insights()).unwrap_or_default();
    let mut alone = Vec::new();
    if too {
        let view = View::load(&**client, &principal, (org_of(&access)?, project), Some(id), cited).await?;
        let mut sites = HashMap::from([(project, access)]);
        for (insight, one) in view.cited {
            if one.elsewhere || !view.rights.get(&one.project).is_some_and(|rights| rights.write) {
                continue;
            }
            let access = match sites.get(&one.project) {
                Some(access) => *access,
                None => writes(&**client, &principal, one.project).await?,
            };
            sites.insert(one.project, access);
            alone.push((insight, access));
        }
    }
    let tx = client.transaction().await?;
    if share::live(&*tx, Shown::Dashboard(id)).await?.is_some() {
        share::retain(&*tx, &principal, &access).await?;
    }
    let gone =
        tx.execute("UPDATE dashboards SET deleted_at = now() WHERE id = $1 AND deleted_at IS NULL", &[&id]).await?;
    if gone == 0 {
        return Err(AppError::NotFound);
    }
    let before = json!({ "name": row.get::<_, String>(2) });
    audit::record(&*tx, access.audit("dashboard.delete").target("dashboard", id).before(before)).await?;
    share::cut(&*tx, &access, share::Cut::Gone(Shown::Dashboard(id))).await?;
    let mut insights = Vec::new();
    for (insight, access) in alone {
        // Celle qu'un lien montre au public reste, pour qui n'en gère pas les liens.
        match insights::kept(&*tx, &principal, &access, insight).await {
            Err(AppError::Closed(_)) => continue,
            kept => kept?,
        }
        let row = tx
            .query_opt(
                "UPDATE insights i SET deleted_at = now()
                  WHERE i.id = $1 AND i.deleted_at IS NULL
                    AND NOT EXISTS (SELECT 1 FROM dashboard_insights o JOIN dashboards d ON d.id = o.dashboard_id
                                     WHERE o.insight_id = i.id AND d.deleted_at IS NULL)
                 RETURNING i.name, i.kind",
                &[&insight],
            )
            .await?;
        let Some(row) = row else { continue };
        insights::deleted(&tx, &access, insight, &row).await?;
        insights.push(insight);
    }
    tx.commit().await?;
    Ok(Json(DashboardDeleted { deleted: id, insights }))
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/dashboards/{dashboard_id}/tiles/{tile_id}/report",
    operation_id = "dashboards_report",
    tag = "tableaux de bord",
    summary = "Calculer l'analyse d'une tuile",
    description = "Calcule l'analyse avec les réglages de la tuile et du tableau, ou ceux qu'on essaie. Demande le \
                   droit de lire les analyses du site du tableau et de celui de l'analyse.",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("dashboard_id" = i64, Path, description = "Identifiant du tableau"),
        ("tile_id" = String, Path, description = "Identifiant de la tuile"),
    ),
    request_body = TileQuestion,
    responses(
        (status = 200, description = "Les séries, et les bornes que le serveur a retenues.", body = Answer),
        (status = 400, description = "Réglage invalide (`bad_request`).", body = ErrorBody),
        (status = 409, description = "Enregistrée par une version plus récente de Synalyse (`conflict`).", body = ErrorBody),
        (status = 503, description = "Calcul trop lourd (`too_heavy`), ou trop de calculs à la fois (`unavailable`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn report(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id, tile)): Path<(i64, i64, String)>,
    super::JsonBody(body): super::JsonBody<TileQuestion>,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::Dashboard(id))
            .await?;
    let org = org_of(&access)?;
    let row = saved(&**client, project, id, "").await?;
    let content = content(&row)?;
    let tile = content.tile(&tile).ok_or(AppError::NotFound)?;
    let insight = tile.insight.ok_or(AppError::NotFound)?;
    let common = match body.settings {
        Some(settings) => settings.checked().map_err(AppError::BadRequest)?,
        None => content.settings.clone(),
    };
    let settings = board::compose(&common, &tile.own);
    let row = client
        .query_opt(
            "SELECT i.project_id, i.query FROM insights i JOIN projects p ON p.id = i.project_id
              WHERE i.id = $1 AND i.deleted_at IS NULL AND p.org_id = $2 AND p.archived_at IS NULL",
            &[&insight, &org],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let site: i64 = row.get(0);
    if site != project {
        reads(&**client, &principal, site, insight).await?;
    }
    let query = readable(row.get(1)).ok_or_else(insights::newer)?;
    if query.reads_people() || board::personal(&settings.filters) {
        people(&**client, &principal, site, Resource::Insight(insight)).await?;
    }
    let Settings { period, interval, filters: extra } = settings;
    let settings = crate::insights::Settings { period, interval, extra, ..Default::default() };
    let scope = project_scope(&**client, site).await?;
    let plan = Plan::new(&**client, scope, query, settings, Utc::now()).await?;
    drop(client);
    computed(&state, org, plan, body.refresh).await
}
