//! Liens de partage (`docs/partage.md`) : les ouvrir, les régler, les couper. Ce qu'ils montrent est rendu par
//! `super::shared`.
//!
//! Créer ou régler un lien demande de gérer les liens de chaque site qu'il montre ; gérer ceux d'un seul suffit pour
//! le couper. Un lien n'est donné en entier (adresse, mots de passe) qu'à qui peut le régler.

use std::collections::{BTreeMap, HashMap};

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_postgres::{GenericClient, Row};
use utoipa::ToSchema;

use super::doc;
use crate::auth::Principal;
use crate::authz::{self, Access, On, Permission, Resource, Rights, Shown};
use crate::error::{AppError, ErrorBody};
use crate::ingest::clip;
use crate::share::{self, Board, Cut, State as TileState};
use crate::{AppState, audit, ids};

/// Liens vivants d'un site.
const MAX_LINKS: i64 = 100;
const MAX_PASSWORDS: i64 = 20;
const MAX_NOTE_CHARS: usize = 100;
/// Liens rendus en une fois, ceux d'autres sites compris.
const MAX_LISTED: i64 = 200;

/// Lien de partage.
#[derive(Serialize, ToSchema)]
pub struct Share {
    id: i64,
    /// Site du tableau, ou de l'analyse.
    project_id: i64,
    /// Ce qu'il montre : un tableau, ou une analyse.
    dashboard_id: Option<i64>,
    insight_id: Option<i64>,
    /// Nom du tableau ou de l'analyse ; null si l'appelant ne lit pas son site.
    name: Option<String>,
    /// Vrai si l'appelant gère les liens de tous les sites montrés : il peut le régler. Sinon il ne peut que le
    /// couper, et son adresse ne lui est pas donnée.
    managed: bool,
    /// Fin de son adresse : `/partage/{token}`.
    token: Option<String>,
    /// Demande un mot de passe. Sans aucun mot de passe, il ne s'ouvre à personne.
    locked: bool,
    /// Peut s'afficher dans une page d'un autre site.
    embed: bool,
    /// Montre les notes datées, celles à venir comprises.
    notes: bool,
    /// Montre un site mesuré sans bandeau : il garde son mot de passe.
    exempt: bool,
    /// Dernier jour, compris, à l'heure du site.
    until: Option<NaiveDate>,
    /// Ce jour est passé.
    expired: bool,
    created_at: DateTime<Utc>,
    created_by: Option<String>,
    /// Dernière ouverture, à une heure près.
    last_viewed_at: Option<DateTime<Utc>>,
    passwords: Vec<SharePassword>,
    /// Analyses qu'il ne montre pas sans l'accord d'un administrateur, ou qui l'ont eu.
    sensitive: Vec<ShareSensitive>,
}

/// Mot de passe d'un lien. Sa valeur n'est pas gardée.
#[derive(Serialize, ToSchema)]
pub struct SharePassword {
    id: i64,
    /// À qui il a été donné, par exemple.
    note: String,
    created_at: DateTime<Utc>,
    created_by: Option<String>,
}

/// Analyse qui pourrait nommer quelqu'un, ou qui se répartit par page, par campagne ou par propriété.
#[derive(Serialize, ToSchema)]
pub struct ShareSensitive {
    /// Empreinte de ce qu'elle lit, à rendre pour l'accepter. Modifiée, l'analyse en a une autre, et se referme.
    seal: String,
    insight_id: i64,
    project_id: i64,
    name: String,
    approved: bool,
    /// Vrai si l'appelant peut l'accepter : il est administrateur de son site.
    approvable: bool,
}

/// Liens du site, et ceux des tableaux d'autres sites qui montrent une de ses analyses.
#[derive(Serialize, ToSchema)]
pub struct ShareList {
    /// Du plus récent au plus ancien, 200 au plus.
    shares: Vec<Share>,
}

/// Lien à ouvrir, sur un tableau ou sur une analyse du site.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewShare {
    dashboard_id: Option<i64>,
    insight_id: Option<i64>,
    /// Demande un mot de passe : un premier est tiré avec lui. Obligatoire si un site montré est mesuré sans bandeau.
    locked: bool,
    #[serde(default)]
    embed: bool,
    #[serde(default)]
    notes: bool,
    /// Dernier jour, compris, à l'heure du site ; absent : sans fin.
    until: Option<NaiveDate>,
}

/// Lien ouvert.
#[derive(Serialize, ToSchema)]
pub struct ShareCreated {
    share: Share,
    /// Son premier mot de passe : il ne sera plus jamais rendu.
    password: Option<String>,
}

/// Ce qui change dans un lien ; un champ absent reste tel quel.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ShareChanges {
    /// Faux est refusé si un site montré est mesuré sans bandeau.
    locked: Option<bool>,
    embed: Option<bool>,
    notes: Option<bool>,
    /// Dernier jour, compris ; null : sans fin.
    #[serde(default, deserialize_with = "given")]
    #[schema(value_type = Option<NaiveDate>)]
    until: Option<Option<NaiveDate>>,
}

fn given<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Option<NaiveDate>>, D::Error> {
    Option::deserialize(input).map(Some)
}

/// Mot de passe à tirer.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewSharePassword {
    /// À qui il est destiné, 100 caractères au plus.
    #[serde(default)]
    note: String,
}

/// Mot de passe tiré.
#[derive(Serialize, ToSchema)]
pub struct SharePasswordCreated {
    id: i64,
    /// Il ne sera plus jamais rendu.
    password: String,
}

/// Lien tel qu'en base.
struct Link {
    id: i64,
    project: i64,
    shown: Shown,
    token: String,
    locked: bool,
    embed: bool,
    notes: bool,
    approved: Vec<String>,
    until: Option<NaiveDate>,
    expired: bool,
    name: String,
    created_at: DateTime<Utc>,
    created_by: Option<String>,
    last_viewed_at: Option<DateTime<Utc>>,
}

const COLUMNS: &str =
    "s.id, s.project_id, s.dashboard_id, s.insight_id, s.token, s.locked, s.embed, s.notes, s.approved,
    s.until, COALESCE(s.until < (now() AT TIME ZONE p.timezone)::date, false), COALESCE(d.name, i.name),
    s.created_at, NULLIF(u.name, ''), s.last_viewed_at";
/// Liens vivants d'une organisation ($1) qui montrent un site ($2).
const SHOWING: &str = "FROM shares s
    JOIN projects p ON p.id = s.project_id
    LEFT JOIN dashboards d ON d.id = s.dashboard_id
    LEFT JOIN insights i ON i.id = s.insight_id
    LEFT JOIN users u ON u.id = s.created_by
   WHERE p.org_id = $1 AND p.archived_at IS NULL AND s.revoked_at IS NULL AND COALESCE(d.deleted_at, i.deleted_at) IS NULL
     AND (s.project_id = $2 OR EXISTS (
             SELECT 1 FROM dashboard_insights o JOIN insights n ON n.id = o.insight_id
              WHERE o.dashboard_id = s.dashboard_id AND n.project_id = $2 AND n.deleted_at IS NULL))";

impl Link {
    fn read(row: &Row) -> Result<Self, AppError> {
        let shown = match (row.get::<_, Option<i64>>(2), row.get::<_, Option<i64>>(3)) {
            (Some(dashboard), _) => Shown::Dashboard(dashboard),
            (None, Some(insight)) => Shown::Insight(insight),
            (None, None) => return Err(AppError::NotFound),
        };
        Ok(Self {
            id: row.get(0),
            project: row.get(1),
            shown,
            token: row.get(4),
            locked: row.get(5),
            embed: row.get(6),
            notes: row.get(7),
            approved: row.get(8),
            until: row.get(9),
            expired: row.get(10),
            name: row.get(11),
            created_at: row.get(12),
            created_by: row.get(13),
            last_viewed_at: row.get(14),
        })
    }

    /// Lien qui montre ce site, verrouillé jusqu'à la fin de la transaction.
    async fn find(client: &impl GenericClient, access: &Access, id: i64) -> Result<Self, AppError> {
        let (org, project) = access.org_id.zip(access.project_id).ok_or(AppError::NotFound)?;
        let text = format!("SELECT {COLUMNS} {SHOWING} AND s.id = $3 FOR UPDATE OF s");
        Self::read(&client.query_opt(&text, &[&org, &project, &id]).await?.ok_or(AppError::NotFound)?)
    }

    fn traced(&self) -> Value {
        json!({ "locked": self.locked, "embed": self.embed, "notes": self.notes, "until": self.until })
    }
}

/// Ce que montre un lien, et ce que l'appelant peut en faire.
struct Seen {
    /// None : une version plus récente de Synalyse a écrit le tableau.
    board: Option<Board>,
    /// Le tableau ou l'analyse est d'un site mesuré sans bandeau.
    home_exempt: bool,
    rights: HashMap<i64, Rights>,
}

impl Seen {
    async fn load(
        client: &impl GenericClient,
        principal: &Principal,
        org: i64,
        (project, shown): (i64, Shown),
    ) -> Result<Self, AppError> {
        let board = match Board::load(client, org, shown).await {
            Ok(board) => Some(board),
            Err(AppError::NotFound) => None,
            Err(other) => return Err(other),
        };
        let row = client.query_one("SELECT exempt_mode FROM projects WHERE id = $1", &[&project]).await?;
        let mut sites = board.as_ref().map(Board::sites).unwrap_or_default();
        sites.insert(project);
        let rights = authz::rights(client, principal, org, &sites.into_iter().collect::<Vec<_>>()).await?;
        Ok(Self { board, home_exempt: row.get(0), rights })
    }

    fn exempt(&self) -> bool {
        self.home_exempt || self.board.iter().flat_map(|board| board.cited.values()).any(|one| one.exempt)
    }

    /// Vrai si l'appelant gère les liens de tous les sites montrés.
    fn managed(&self, project: i64) -> bool {
        let mut sites = self.board.as_ref().map(Board::sites).unwrap_or_default();
        sites.insert(project);
        sites.iter().all(|site| self.rights.get(site).is_some_and(|rights| rights.share))
    }

    /// Analyses qui attendent un accord, ou l'ont : chacune une fois.
    fn sensitive(&self, approved: &[String]) -> Vec<ShareSensitive> {
        let Some(board) = &self.board else { return Vec::new() };
        let mut out: BTreeMap<String, ShareSensitive> = BTreeMap::new();
        for tile in board.content.tiles() {
            let (seal, approved) = match board.state(tile, approved) {
                TileState::Sensitive(seal) => (seal, false),
                TileState::Approved(seal) => (seal, true),
                TileState::Open | TileState::Gone => continue,
            };
            let Some((insight_id, one)) = tile.insight.zip(board.cited(tile)) else { continue };
            let Some(rights) = self.rights.get(&one.project) else { continue };
            out.entry(seal.clone()).or_insert_with(|| ShareSensitive {
                seal,
                insight_id,
                project_id: one.project,
                name: one.name.clone(),
                approved,
                approvable: rights.approve,
            });
        }
        out.into_values().collect()
    }

    async fn share(&self, client: &impl GenericClient, link: Link) -> Result<Share, AppError> {
        let managed = self.managed(link.project);
        let passwords = if managed {
            client
                .query(
                    "SELECT w.id, w.note, w.created_at, NULLIF(u.name, '')
                       FROM share_passwords w LEFT JOIN users u ON u.id = w.created_by
                      WHERE w.share_id = $1 ORDER BY w.id",
                    &[&link.id],
                )
                .await?
                .iter()
                .map(|row| SharePassword {
                    id: row.get(0),
                    note: row.get(1),
                    created_at: row.get(2),
                    created_by: row.get(3),
                })
                .collect()
        } else {
            Vec::new()
        };
        let (dashboard_id, insight_id) = match link.shown {
            Shown::Dashboard(id) => (Some(id), None),
            Shown::Insight(id) => (None, Some(id)),
        };
        Ok(Share {
            id: link.id,
            project_id: link.project,
            dashboard_id,
            insight_id,
            name: self.rights.contains_key(&link.project).then_some(link.name),
            managed,
            token: managed.then_some(link.token),
            locked: link.locked,
            embed: link.embed,
            notes: link.notes,
            exempt: self.exempt(),
            until: link.until,
            expired: link.expired,
            created_at: link.created_at,
            created_by: link.created_by,
            last_viewed_at: link.last_viewed_at,
            passwords,
            sensitive: self.sensitive(&link.approved),
        })
    }
}

/// Lien que l'appelant peut régler ; 404 s'il ne montre pas ce site, 403 s'il montre aussi un site dont l'appelant
/// ne gère pas les liens.
async fn managed(
    client: &impl GenericClient,
    principal: &Principal,
    access: &Access,
    id: i64,
) -> Result<(Link, Seen), AppError> {
    let link = Link::find(client, access, id).await?;
    let org = access.org_id.ok_or(AppError::NotFound)?;
    let seen = Seen::load(client, principal, org, (link.project, link.shown)).await?;
    if seen.managed(link.project) { Ok((link, seen)) } else { Err(AppError::Forbidden) }
}

/// Le lien tel qu'il est maintenant.
async fn reread(
    client: &impl GenericClient,
    principal: &Principal,
    access: &Access,
    id: i64,
) -> Result<Share, AppError> {
    let link = Link::find(client, access, id).await?;
    let org = access.org_id.ok_or(AppError::NotFound)?;
    let seen = Seen::load(client, principal, org, (link.project, link.shown)).await?;
    seen.share(client, link).await
}

/// Tire un mot de passe pour un lien, et l'écrit au journal.
async fn draw(
    client: &impl GenericClient,
    access: &Access,
    share: i64,
    note: &str,
) -> Result<SharePasswordCreated, AppError> {
    let password = share::password();
    let id: i64 = client
        .query_one(
            "INSERT INTO share_passwords (share_id, note, hash, created_by) VALUES ($1, $2, $3, $4) RETURNING id",
            &[&share, &note, &share::password_hash(&password).as_slice(), &access.user_id()],
        )
        .await?
        .get(0);
    let entry = access.audit("share.password_create").target("share", share).after(json!({ "password": id }));
    audit::record(client, entry).await?;
    Ok(SharePasswordCreated { id, password })
}

/// Ce que doit montrer un nouveau lien. La ligne reste verrouillée : son contenu ne change pas pendant ce temps.
async fn target(client: &impl GenericClient, project: i64, body: &NewShare) -> Result<Shown, AppError> {
    let (text, id, shown) = match (body.dashboard_id, body.insight_id) {
        (Some(id), None) => ("dashboards", id, Shown::Dashboard(id)),
        (None, Some(id)) => ("insights", id, Shown::Insight(id)),
        _ => {
            return Err(AppError::bad("Un lien montre un tableau (« dashboard_id ») ou une analyse (« insight_id »)."));
        }
    };
    let text = format!("SELECT 1 FROM {text} WHERE id = $1 AND project_id = $2 AND deleted_at IS NULL FOR UPDATE");
    client.query_opt(&text, &[&id, &project]).await?.ok_or(AppError::NotFound)?;
    Ok(shown)
}

/// Refuse un dernier jour que le calendrier de l'interface ne connaît pas.
fn last_day(until: Option<NaiveDate>) -> Result<(), AppError> {
    match until {
        Some(day) if !(2000..=2100).contains(&day.year()) => {
            Err(AppError::bad("Dernier jour attendu entre les années 2000 et 2100."))
        }
        _ => Ok(()),
    }
}

/// Empreintes acceptées qui valent encore, y compris sur les sites que l'appelant ne lit pas.
fn still(seen: &Seen, approved: &[String]) -> Vec<String> {
    seen.board.as_ref().map(|board| board.still(approved)).unwrap_or_default()
}

#[utoipa::path(
    get,
    path = "/projects/{project_id}/shares",
    operation_id = "shares_list",
    tag = "partage",
    summary = "Lister les liens de partage",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("dashboard" = Option<i64>, Query, description = "Ceux de ce seul tableau."),
        ("insight" = Option<i64>, Query, description = "Ceux de cette seule analyse."),
    ),
    responses(
        (status = 200, description = "Liens en service ou échus ; ceux qui ont été coupés n'y sont plus.", body = ShareList),
        (status = 400, description = "Identifiant invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []))
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<ShareList>, AppError> {
    let only = |key: &str| match params.get(key).map(|text| text.parse::<i64>()) {
        None => Ok(None),
        Some(Ok(id)) => Ok(Some(id)),
        Some(Err(_)) => Err(AppError::bad(format!("« {key} » attend un identifiant."))),
    };
    let (dashboard, insight) = (only("dashboard")?, only("insight")?);
    let client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageShares, Resource::None).await?;
    let org = access.org_id.ok_or(AppError::NotFound)?;
    let text = format!(
        "SELECT {COLUMNS} {SHOWING} AND ($3::bigint IS NULL OR s.dashboard_id = $3)
            AND ($4::bigint IS NULL OR s.insight_id = $4) ORDER BY s.id DESC LIMIT $5"
    );
    let rows = client.query(&text, &[&org, &project, &dashboard, &insight, &MAX_LISTED]).await?;
    let mut shares = Vec::with_capacity(rows.len());
    for row in &rows {
        let link = Link::read(row)?;
        let seen = Seen::load(&**client, &principal, org, (link.project, link.shown)).await?;
        shares.push(seen.share(&**client, link).await?);
    }
    Ok(Json(ShareList { shares }))
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/shares",
    operation_id = "shares_create",
    tag = "partage",
    summary = "Ouvrir un lien de partage",
    description = "Ouvre un tableau de bord ou une analyse à qui a l'adresse du lien, sans compte (`docs/partage.md`). \
                   Demande de gérer les liens de chaque site montré.",
    params(("project_id" = i64, Path, description = "Identifiant du projet")),
    request_body = NewShare,
    responses(
        (status = 200, description = "Le lien, et son premier mot de passe.", body = ShareCreated),
        (status = 400, description = "Rien à montrer, ou mot de passe obligatoire (`bad_request`).", body = ErrorBody),
        (status = 409, description = "Trop de liens sur ce site (`conflict`).", body = ErrorBody),
    ),
    security(("session" = []))
)]
pub async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Path(project): Path<i64>,
    super::JsonBody(body): super::JsonBody<NewShare>,
) -> Result<Json<ShareCreated>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageShares, Resource::None).await?;
    let org = access.org_id.ok_or(AppError::NotFound)?;
    last_day(body.until)?;
    let tx = client.transaction().await?;
    let shown = target(&*tx, project, &body).await?;
    let seen = Seen::load(&*tx, &principal, org, (project, shown)).await?;
    let Some(board) = &seen.board else {
        return Err(AppError::Conflict("Ce tableau a été enregistré par une version plus récente de Synalyse.".into()));
    };
    if !seen.managed(project) {
        return Err(AppError::Closed(
            "Ce tableau montre un site dont vous ne gérez pas les liens : quelqu'un qui les gère tous peut le partager.".into(),
        ));
    }
    // Leur mode de mesure ne change pas pendant ce temps : il couperait un lien qui n'existe pas encore.
    let mut sites = board.sites();
    sites.insert(project);
    let sites: Vec<i64> = sites.into_iter().collect();
    let exempt = tx
        .query("SELECT exempt_mode FROM projects WHERE id = ANY($1) ORDER BY id FOR SHARE", &[&sites])
        .await?
        .iter()
        .any(|row| row.get(0));
    if exempt && !body.locked {
        return Err(share::needs_password());
    }
    let count = "SELECT count(*) FROM shares WHERE project_id = $1 AND revoked_at IS NULL";
    if tx.query_one(count, &[&project]).await?.get::<_, i64>(0) >= MAX_LINKS {
        return Err(AppError::Conflict(format!("Un site a {MAX_LINKS} liens de partage au plus : coupez-en un.")));
    }
    let (dashboard, insight) = (body.dashboard_id, body.insight_id);
    let id: i64 = tx
        .query_one(
            "INSERT INTO shares (project_id, dashboard_id, insight_id, token, locked, embed, notes, until, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
            &[
                &project,
                &dashboard,
                &insight,
                &ids::random_token(),
                &body.locked,
                &body.embed,
                &body.notes,
                &body.until,
                &access.user_id(),
            ],
        )
        .await?
        .get(0);
    let mut after = json!({ "locked": body.locked, "embed": body.embed, "notes": body.notes, "until": body.until });
    after["projects"] = json!(sites);
    match shown {
        Shown::Dashboard(id) => after["dashboard"] = json!(id),
        Shown::Insight(id) => after["insight"] = json!(id),
    }
    audit::record(&*tx, access.audit("share.create").target("share", id).after(after)).await?;
    let password = if body.locked { Some(draw(&*tx, &access, id, "").await?.password) } else { None };
    let share = reread(&*tx, &principal, &access, id).await?;
    tx.commit().await?;
    Ok(Json(ShareCreated { share, password }))
}

#[utoipa::path(
    patch,
    path = "/projects/{project_id}/shares/{share_id}",
    operation_id = "shares_update",
    tag = "partage",
    summary = "Régler un lien de partage",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("share_id" = i64, Path, description = "Identifiant du lien")),
    request_body = ShareChanges,
    responses(
        (status = 200, description = "Le lien réglé.", body = Share),
        (status = 400, description = "Mot de passe obligatoire (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []))
)]
pub async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
    super::JsonBody(body): super::JsonBody<ShareChanges>,
) -> Result<Json<Share>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageShares, Resource::Share(id))
            .await?;
    last_day(body.until.flatten())?;
    let tx = client.transaction().await?;
    let (mut link, seen) = managed(&*tx, &principal, &access, id).await?;
    let before = link.traced();
    link.locked = body.locked.unwrap_or(link.locked);
    link.embed = body.embed.unwrap_or(link.embed);
    link.notes = body.notes.unwrap_or(link.notes);
    link.until = body.until.unwrap_or(link.until);
    if !link.locked && seen.exempt() {
        return Err(share::needs_password());
    }
    let after = link.traced();
    if before != after {
        tx.execute(
            "UPDATE shares SET locked = $2, embed = $3, notes = $4, until = $5 WHERE id = $1",
            &[&id, &link.locked, &link.embed, &link.notes, &link.until],
        )
        .await?;
        audit::record(&*tx, access.audit("share.update").target("share", id).changes(&before, &after)).await?;
    }
    let share = reread(&*tx, &principal, &access, id).await?;
    tx.commit().await?;
    Ok(Json(share))
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/shares/{share_id}",
    operation_id = "shares_delete",
    tag = "partage",
    summary = "Couper un lien de partage",
    description = "Son adresse ne s'ouvre plus, et ne servira plus jamais. Gérer les liens d'un seul des sites montrés \
                   suffit.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("share_id" = i64, Path, description = "Identifiant du lien")),
    responses((status = 200, description = "Lien coupé.", body = doc::Deleted)),
    security(("session" = []))
)]
pub async fn delete(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageShares, Resource::Share(id))
            .await?;
    let tx = client.transaction().await?;
    Link::find(&*tx, &access, id).await?;
    share::cut(&*tx, &access, Cut::One(id)).await?;
    tx.commit().await?;
    Ok(Json(json!({ "deleted": id })))
}

#[utoipa::path(
    post,
    path = "/projects/{project_id}/shares/{share_id}/passwords",
    operation_id = "shares_create_password",
    tag = "partage",
    summary = "Tirer un mot de passe pour un lien",
    description = "Vingt signes tirés au hasard, rendus une seule fois. Un lien en a vingt au plus : un par \
                   destinataire permet d'en retirer un sans déranger les autres.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("share_id" = i64, Path, description = "Identifiant du lien")),
    request_body = NewSharePassword,
    responses(
        (status = 200, description = "Le mot de passe.", body = SharePasswordCreated),
        (status = 409, description = "Trop de mots de passe (`conflict`).", body = ErrorBody),
    ),
    security(("session" = []))
)]
pub async fn create_password(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id)): Path<(i64, i64)>,
    super::JsonBody(body): super::JsonBody<NewSharePassword>,
) -> Result<Json<SharePasswordCreated>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageShares, Resource::Share(id))
            .await?;
    let tx = client.transaction().await?;
    managed(&*tx, &principal, &access, id).await?;
    let count = "SELECT count(*) FROM share_passwords WHERE share_id = $1";
    if tx.query_one(count, &[&id]).await?.get::<_, i64>(0) >= MAX_PASSWORDS {
        return Err(AppError::Conflict(format!("Un lien a {MAX_PASSWORDS} mots de passe au plus : retirez-en un.")));
    }
    let created = draw(&*tx, &access, id, &clip(&body.note, MAX_NOTE_CHARS)).await?;
    tx.commit().await?;
    Ok(Json(created))
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/shares/{share_id}/passwords/{password_id}",
    operation_id = "shares_delete_password",
    tag = "partage",
    summary = "Retirer un mot de passe d'un lien",
    description = "Ceux qui étaient entrés avec lui n'y ont plus accès. Le lien reste fermé, même sans mot de passe.",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        ("share_id" = i64, Path, description = "Identifiant du lien"),
        ("password_id" = i64, Path, description = "Identifiant du mot de passe"),
    ),
    responses((status = 200, description = "Mot de passe retiré.", body = doc::Deleted)),
    security(("session" = []))
)]
pub async fn delete_password(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id, password)): Path<(i64, i64, i64)>,
) -> Result<Json<Value>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageShares, Resource::Share(id))
            .await?;
    let tx = client.transaction().await?;
    managed(&*tx, &principal, &access, id).await?;
    let text = "DELETE FROM share_passwords WHERE id = $1 AND share_id = $2";
    if tx.execute(text, &[&password, &id]).await? == 0 {
        return Err(AppError::NotFound);
    }
    let entry = access.audit("share.password_delete").target("share", id).before(json!({ "password": password }));
    audit::record(&*tx, entry).await?;
    tx.commit().await?;
    Ok(Json(json!({ "deleted": password })))
}

#[utoipa::path(
    put,
    path = "/projects/{project_id}/shares/{share_id}/approvals/{seal}",
    operation_id = "shares_approve",
    tag = "partage",
    summary = "Laisser sortir une analyse sensible",
    description = "Réservé aux administrateurs du site de l'analyse, qui est celui de l'adresse. L'accord vise ce \
                   qu'elle lit en ce moment : sa définition ou les conditions du tableau changées, elle se referme.",
    params(
        ("project_id" = i64, Path, description = "Identifiant du site de l'analyse"),
        ("share_id" = i64, Path, description = "Identifiant du lien"),
        ("seal" = String, Path, description = "Empreinte de l'analyse, lue dans `sensitive`"),
    ),
    responses((status = 200, description = "Le lien, qui la montre.", body = Share)),
    security(("session" = []))
)]
pub async fn approve(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id, seal)): Path<(i64, i64, String)>,
) -> Result<Json<Share>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ApproveShares, Resource::Share(id))
            .await?;
    let org = access.org_id.ok_or(AppError::NotFound)?;
    let tx = client.transaction().await?;
    let link = Link::find(&*tx, &access, id).await?;
    let seen = Seen::load(&*tx, &principal, org, (link.project, link.shown)).await?;
    let mut listed = seen.sensitive(&link.approved).into_iter();
    let one = listed.find(|one| one.seal == seal && one.project_id == project).ok_or(AppError::NotFound)?;
    if !one.approved {
        let mut approved = still(&seen, &link.approved);
        approved.push(seal);
        tx.execute("UPDATE shares SET approved = $2 WHERE id = $1", &[&id, &approved]).await?;
        let entry = access.audit("share.approve").target("share", id).after(json!({ "insight": one.insight_id }));
        audit::record(&*tx, entry).await?;
    }
    let share = reread(&*tx, &principal, &access, id).await?;
    tx.commit().await?;
    Ok(Json(share))
}

#[utoipa::path(
    delete,
    path = "/projects/{project_id}/shares/{share_id}/approvals/{seal}",
    operation_id = "shares_disapprove",
    tag = "partage",
    summary = "Refermer une analyse sensible",
    params(
        ("project_id" = i64, Path, description = "Identifiant du site de l'analyse"),
        ("share_id" = i64, Path, description = "Identifiant du lien"),
        ("seal" = String, Path, description = "Empreinte de l'analyse, lue dans `sensitive`"),
    ),
    responses((status = 200, description = "Le lien, qui ne la montre plus.", body = Share)),
    security(("session" = []))
)]
pub async fn disapprove(
    State(state): State<AppState>,
    principal: Principal,
    Path((project, id, seal)): Path<(i64, i64, String)>,
) -> Result<Json<Share>, AppError> {
    let mut client = state.pool.get().await?;
    let access =
        authz::check(&**client, &principal, On::Project(project), Permission::ManageShares, Resource::Share(id))
            .await?;
    let org = access.org_id.ok_or(AppError::NotFound)?;
    let tx = client.transaction().await?;
    let link = Link::find(&*tx, &access, id).await?;
    let seen = Seen::load(&*tx, &principal, org, (link.project, link.shown)).await?;
    let mut listed = seen.sensitive(&link.approved).into_iter();
    let one = listed.find(|one| one.seal == seal && one.project_id == project).ok_or(AppError::NotFound)?;
    if one.approved {
        let approved: Vec<String> = still(&seen, &link.approved).into_iter().filter(|kept| *kept != seal).collect();
        tx.execute("UPDATE shares SET approved = $2 WHERE id = $1", &[&id, &approved]).await?;
        let entry = access.audit("share.disapprove").target("share", id).before(json!({ "insight": one.insight_id }));
        audit::record(&*tx, entry).await?;
    }
    let share = reread(&*tx, &principal, &access, id).await?;
    tx.commit().await?;
    Ok(Json(share))
}
