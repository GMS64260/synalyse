//! Ce que voit qui suit un lien de partage (`docs/partage.md`), sans compte.
//!
//! Tout passe par `authz::shared`. Les réponses ont leurs propres types, qui citent chaque champ : ce qui s'ajoute
//! ailleurs ne sort pas d'ici sans qu'on en décide. Un refus ne dit jamais pourquoi : ni qu'une analyse a été
//! supprimée, ni qu'un objectif manque, ni ce que le mode d'un site ferme.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tokio_postgres::GenericClient;
use utoipa::ToSchema;

use super::annotations::written;
use super::stats::project_scope;
use crate::analysis::board::{Height, Link, Settings, Tile};
use crate::analysis::insight;
use crate::analysis::period::Span;
use crate::auth::limiter;
use crate::authz::{self, Shared};
use crate::error::{AppError, ErrorBody};
use crate::insights::{Plan, SharedAnswer};
use crate::share::{self, Board, Cited, State as TileState};
use crate::{AppState, ids, ingest};

/// En-tête du laissez-passer.
const PASS: &str = "x-synalyse-pass";
/// Un mot de passe ouvre le lien pour une journée.
const PASS_HOURS: i32 = 24;
/// Laissez-passer vivants d'un mot de passe : au-delà, les plus anciens s'en vont.
const MAX_PASSES: i64 = 1000;
/// Notes rendues avec une analyse.
const MAX_NOTES: i64 = 200;

/// Ce qu'ouvre un lien.
#[derive(Serialize, ToSchema)]
pub struct SharedPage {
    /// Il demande un mot de passe : rien d'autre n'est rendu.
    locked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    board: Option<SharedBoard>,
}

/// Tableau partagé. Une analyse partagée seule en est un, d'une tuile.
#[derive(Serialize, ToSchema)]
pub struct SharedBoard {
    name: String,
    /// Montre un groupe à la fois, par onglets.
    tabs: bool,
    groups: Vec<SharedGroup>,
    /// Base qui donne le pays, la région et la ville des visites, si une analyse les montre.
    geoip: Option<crate::geoip::Credit>,
}

#[derive(Serialize, ToSchema)]
pub struct SharedGroup {
    id: String,
    name: String,
    tiles: Vec<SharedTile>,
}

/// Tuile : une analyse, un texte, un lien, ou rien si elle est fermée.
#[derive(Serialize, ToSchema)]
pub struct SharedTile {
    id: String,
    width: u8,
    height: Height,
    /// Ce qu'elle montre n'est pas ouvert à ce lien, ou n'existe plus.
    closed: bool,
    insight: Option<SharedInsight>,
    text: Option<String>,
    link: Option<Link>,
}

/// Analyse d'une tuile ouverte.
#[derive(Serialize, ToSchema)]
pub struct SharedInsight {
    name: String,
    /// Son site, si le tableau en montre plusieurs.
    site: Option<String>,
    /// De quoi nommer et dessiner ses courbes, sans aucune de ses conditions.
    query: insight::Query,
    /// Objectifs que ses séries comptent.
    goals: Vec<SharedGoal>,
    /// Cohortes par lesquelles elle se répartit.
    cohorts: Vec<SharedCohort>,
    /// Elle ne compte qu'une partie des visites : des conditions s'y appliquent, qui ne sont pas données.
    filtered: bool,
    /// Lettres des séries qui portent leurs propres conditions.
    partial: Vec<String>,
    /// Un parcours y passe des pages ou des événements sous silence, qui ne sont pas donnés.
    skips: bool,
}

#[derive(Serialize, ToSchema)]
pub struct SharedGoal {
    id: i64,
    name: String,
}

#[derive(Serialize, ToSchema)]
pub struct SharedCohort {
    id: i64,
    name: String,
}

/// Mot de passe tapé.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SharedUnlock {
    password: String,
}

/// Laissez-passer, à rendre dans l'en-tête `x-synalyse-pass`. Il ne vaut que pour ce lien.
#[derive(Serialize, ToSchema)]
pub struct SharedPass {
    pass: String,
    expires_at: DateTime<Utc>,
}

/// Réponse d'une tuile.
#[derive(Serialize, ToSchema)]
pub struct SharedReport {
    #[schema(value_type = SharedAnswer)]
    answer: Box<RawValue>,
    /// Notes de la période, de la plus récente à la plus ancienne, si le lien les montre.
    notes: Vec<SharedNote>,
}

#[derive(Serialize, ToSchema)]
pub struct SharedNote {
    /// `AAAA-MM-JJ` pour un jour entier, `AAAA-MM-JJTHH:MM` pour un instant, à l'heure du site.
    at: String,
    text: String,
}

/// Aucune réponse d'un lien ne reste dans un cache, ni ne donne son adresse à une autre page.
fn private(response: impl IntoResponse) -> Response {
    let mut response = response.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    response
}

/// Ramène les refus à une seule réponse, qui n'apprend rien ; une panne ou une attente reste ce qu'elle est.
fn quiet(error: AppError) -> AppError {
    match error {
        AppError::BadRequest(_) | AppError::Closed(_) | AppError::Conflict(_) | AppError::Forbidden => {
            AppError::NotFound
        }
        other => other,
    }
}

fn pass(headers: &HeaderMap) -> Option<&str> {
    headers.get(PASS)?.to_str().ok()
}

/// Une tuile, telle qu'elle sort.
async fn disclosed(
    client: &impl GenericClient,
    board: &Board,
    link: &Shared,
    tile: &Tile,
) -> Result<SharedTile, AppError> {
    let mut out = SharedTile {
        id: tile.id.clone(),
        width: tile.width,
        height: tile.height,
        closed: false,
        insight: None,
        text: tile.text.clone(),
        link: tile.link.clone(),
    };
    if tile.insight.is_none() {
        return Ok(out);
    }
    let open = matches!(board.state(tile, &link.approved), TileState::Open | TileState::Approved(_));
    let Some((cited, query)) = open.then(|| shown(board, tile)).flatten() else {
        out.closed = true;
        return Ok(out);
    };
    let goals: Vec<i64> = query.series().iter().filter_map(|one| one.goal).collect();
    let goals = if goals.is_empty() {
        Vec::new()
    } else {
        let text = "SELECT id, name FROM goals WHERE project_id = $1 AND id = ANY($2) ORDER BY id";
        let rows = client.query(text, &[&cited.project, &goals]).await?;
        rows.iter().map(|row| SharedGoal { id: row.get(0), name: row.get(1) }).collect()
    };
    let cohorts: Vec<i64> = query.split().0.iter().filter_map(insight::Property::cohort).collect();
    let cohorts = if cohorts.is_empty() {
        Vec::new()
    } else {
        let text = "SELECT id, name FROM cohorts WHERE project_id = $1 AND id = ANY($2) ORDER BY id";
        let rows = client.query(text, &[&cited.project, &cohorts]).await?;
        rows.iter().map(|row| SharedCohort { id: row.get(0), name: row.get(1) }).collect()
    };
    out.insight = Some(SharedInsight {
        name: cited.name.clone(),
        site: (board.sites().len() > 1).then(|| cited.site.clone()),
        goals,
        cohorts,
        filtered: !query.common().is_empty() || query.excludes() || !board.settings(tile).filters.is_empty(),
        partial: query.partial(),
        skips: query.skips(),
        query: query.clone().disclosed(),
    });
    Ok(out)
}

fn shown<'a>(board: &'a Board, tile: &Tile) -> Option<(&'a Cited, &'a insight::Query)> {
    let cited = board.cited(tile)?;
    Some((cited, cited.query.as_ref()?))
}

/// Notes que montre une analyse : celles de son site, et les siennes.
async fn notes(
    client: &impl GenericClient,
    project: i64,
    insight: i64,
    span: Span,
) -> Result<Vec<SharedNote>, AppError> {
    let rows = client
        .query(
            "SELECT at, whole_day, text FROM annotations
              WHERE project_id = $1 AND (insight_id IS NULL OR insight_id = $2)
                AND at >= $3 AND at < $4::timestamp + interval '1 day'
              ORDER BY at DESC, id DESC LIMIT $5",
            &[&project, &insight, &span.from.and_time(NaiveTime::MIN), &span.to.and_time(NaiveTime::MIN), &MAX_NOTES],
        )
        .await?;
    Ok(rows.iter().map(|row| SharedNote { at: written(row.get(0), row.get(1)), text: row.get(2) }).collect())
}

#[utoipa::path(
    get,
    path = "/shared/{token}",
    operation_id = "shared_get",
    tag = "partage",
    summary = "Lire ce que montre un lien",
    description = "Sans compte ni jeton : l'adresse du lien suffit. S'il demande un mot de passe, la réponse ne dit \
                   que cela, jusqu'à ce qu'un laissez-passer l'accompagne (en-tête `x-synalyse-pass`).",
    params(
        ("token" = String, Path, description = "Fin de l'adresse du lien"),
        ("x-synalyse-pass" = Option<String>, Header, description = "Laissez-passer remis contre un mot de passe"),
    ),
    responses(
        (status = 200, description = "Le tableau, ou `locked`.", body = SharedPage),
        (status = 404, description = "Lien inconnu, coupé, échu, ou dont l'objet n'existe plus (`not_found`).", body = ErrorBody),
    ),
    security(())
)]
pub async fn get(
    State(state): State<AppState>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let door = authz::shared(&**client, &token, pass(&headers)).await?;
    let Some(link) = door.open else { return Ok(private(Json(SharedPage { locked: true, board: None }))) };
    let board = Board::load(&**client, link.org, link.shown).await?;
    let mut groups = Vec::with_capacity(board.content.groups.len());
    for group in &board.content.groups {
        let mut tiles = Vec::with_capacity(group.tiles.len());
        for tile in &group.tiles {
            tiles.push(disclosed(&**client, &board, &link, tile).await?);
        }
        groups.push(SharedGroup { id: group.id.clone(), name: group.name.clone(), tiles });
    }
    client
        .execute(
            "UPDATE shares SET last_viewed_at = now()
              WHERE id = $1 AND (last_viewed_at IS NULL OR last_viewed_at < now() - interval '1 hour')",
            &[&link.id],
        )
        .await?;
    let tiles = || groups.iter().flat_map(|group: &SharedGroup| &group.tiles);
    let places = tiles().filter_map(|tile| tile.insight.as_ref()).any(|insight| insight.query.shows_places());
    let geoip = if places { state.geoip.credit() } else { None };
    let board = SharedBoard { name: board.name, tabs: board.content.tabs, groups, geoip };
    Ok(private(Json(SharedPage { locked: false, board: Some(board) })))
}

#[utoipa::path(
    post,
    path = "/shared/{token}/unlock",
    operation_id = "shared_unlock",
    tag = "partage",
    summary = "Ouvrir un lien par son mot de passe",
    params(("token" = String, Path, description = "Fin de l'adresse du lien")),
    request_body = SharedUnlock,
    responses(
        (status = 200, description = "Laissez-passer, valable vingt-quatre heures.", body = SharedPass),
        (status = 400, description = "Mot de passe incorrect (`bad_request`).", body = ErrorBody),
        (status = 404, description = "Lien inconnu, coupé ou échu (`not_found`).", body = ErrorBody),
        (status = 429, description = "Trop d'essais depuis cette adresse (`too_many_requests`).", body = ErrorBody),
    ),
    security(())
)]
pub async fn unlock(
    State(state): State<AppState>,
    Path(token): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    super::JsonBody(body): super::JsonBody<SharedUnlock>,
) -> Result<Response, AppError> {
    let ip = ingest::client_ip(&headers, peer, state.config.trusted_proxies);
    let salt = state.salts.today(&state.pool, Utc::now()).await?;
    let from = limiter::visitor_key(&salt, ip);
    let mut client = state.pool.get().await?;
    let door = authz::shared(&**client, &token, None).await?;
    if limiter::blocked(&**client, &from, limiter::MAX_FAILURES_PER_ADDRESS).await? {
        return Err(AppError::TooManyRequests);
    }
    let tx = client.transaction().await?;
    // Le mot de passe reste en place le temps d'écrire son laissez-passer.
    let known = "SELECT id FROM share_passwords WHERE share_id = $1 AND hash = $2 FOR KEY SHARE";
    let Some(row) = tx.query_opt(known, &[&door.id, &share::password_hash(&body.password).as_slice()]).await? else {
        tx.rollback().await?;
        limiter::record_failure(&**client, &from).await?;
        return Err(AppError::bad("Mot de passe incorrect."));
    };
    tx.execute("DELETE FROM share_passes WHERE expires_at <= now()", &[]).await?;
    let pass = ids::random_token();
    let expires_at = tx
        .query_one(
            "INSERT INTO share_passes (token_hash, password_id, expires_at)
             VALUES ($1, $2, now() + make_interval(hours => $3)) RETURNING expires_at",
            &[&ids::sha256(&[pass.as_bytes()]).as_slice(), &row.get::<_, i64>(0), &PASS_HOURS],
        )
        .await?
        .get(0);
    tx.execute(
        "DELETE FROM share_passes WHERE token_hash IN (
             SELECT token_hash FROM share_passes WHERE password_id = $1 ORDER BY expires_at DESC, token_hash OFFSET $2)",
        &[&row.get::<_, i64>(0), &MAX_PASSES],
    )
    .await?;
    tx.commit().await?;
    Ok(private(Json(SharedPass { pass, expires_at })))
}

#[utoipa::path(
    get,
    path = "/shared/{token}/tiles/{tile_id}/report",
    operation_id = "shared_report",
    tag = "partage",
    summary = "Lire l'analyse d'une tuile partagée",
    description = "Une réponse se garde trente minutes. Un site mesuré sans bandeau de consentement ne montre que des \
                   journées finies : la veille est le dernier jour compté.",
    params(
        ("token" = String, Path, description = "Fin de l'adresse du lien"),
        ("tile_id" = String, Path, description = "Identifiant de la tuile"),
        ("x-synalyse-pass" = Option<String>, Header, description = "Laissez-passer remis contre un mot de passe"),
    ),
    responses(
        (status = 200, description = "Les séries, et les bornes que le serveur a retenues.", body = SharedReport),
        (status = 401, description = "Le lien demande un mot de passe (`unauthorized`).", body = ErrorBody),
        (status = 404, description = "Lien ou tuile qui ne s'ouvre pas (`not_found`).", body = ErrorBody),
        (status = 503, description = "Calcul trop lourd (`too_heavy`), ou en attente (`unavailable`).", body = ErrorBody),
    ),
    security(())
)]
pub async fn report(
    State(state): State<AppState>,
    Path((token, tile)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let client = state.pool.get().await?;
    let link = authz::shared(&**client, &token, pass(&headers)).await?.open.ok_or(AppError::Unauthorized)?;
    let board = Board::load(&**client, link.org, link.shown).await?;
    let tile = board.content.tile(&tile).ok_or(AppError::NotFound)?;
    if !matches!(board.state(tile, &link.approved), TileState::Open | TileState::Approved(_)) {
        return Err(AppError::NotFound);
    }
    let ((cited, query), insight) = shown(&board, tile).zip(tile.insight).ok_or(AppError::NotFound)?;
    let scope = project_scope(&**client, cited.project).await?;
    let Settings { period, interval, filters: extra } = board.settings(tile);
    let finished = scope.exempt;
    let settings = crate::insights::Settings { period, interval, extra, finished, ..Default::default() };
    let plan = Plan::new(&**client, scope, query.clone(), settings, Utc::now()).await.map_err(quiet)?;
    let notes = if link.notes { notes(&**client, cited.project, insight, plan.span()).await? } else { Vec::new() };
    drop(client);
    let body = state
        .reports
        .publish(&state.pool, link.org, plan.key(), move |client| {
            Box::pin(async move { plan.compute(client).await.map(SharedAnswer::from) })
        })
        .await
        .map_err(quiet)?;
    let answer = serde_json::from_slice(&body).map_err(|error| AppError::Internal(error.to_string()))?;
    Ok(private(Json(SharedReport { answer, notes })))
}
