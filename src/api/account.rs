//! Connexion, déconnexion et profil de l'utilisateur courant.
//!
//! Chaque connexion réussie, refusée ou bloquée et chaque déconnexion est écrite au journal
//! d'audit de chaque organisation du compte, avec l'adresse IP de l'utilisateur selon le réglage
//! de l'organisation (décision 7). L'adresse saisie d'un compte inconnu n'est pas gardée : ce
//! pourrait être un mot de passe tapé dans le mauvais champ.

use std::net::SocketAddr;

use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;
use utoipa::ToSchema;

use crate::AppState;
use crate::audit;
use crate::auth::{self, Principal, SESSION_COOKIE, SESSION_DAYS, limiter};
use crate::authz::{self, On, Permission, Resource};
use crate::error::{AppError, ErrorBody};
use crate::{ids, ingest};

/// Identifiants de connexion.
#[derive(Deserialize, ToSchema)]
pub struct Login {
    email: String,
    password: String,
}

/// Vérifications de mot de passe en cours à la fois (`SYNALYSE_PASSWORD_CHECKS`, 19 Mio chacune),
/// fixées au premier appel, et attente d'un tour au plus.
static PASSWORD_TURNS: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
const PASSWORD_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

fn session_cookie(state: &AppState, value: &str, max_age: i64) -> HeaderValue {
    let secure = if state.config.secure_cookies() { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    ))
    .expect("cookie ASCII")
}

/// Ouvre une session : la réponse pose le cookie `synalyse_session` (HttpOnly, 30 jours). Huit
/// échecs en quinze minutes pour une même adresse électronique, ou cinquante depuis une même
/// adresse IP (son /64 en IPv6), bloquent les essais suivants (429), sur tous les serveurs. Deux
/// mots de passe au plus sont vérifiés à la fois par serveur (Argon2 prend 19 Mio chacun) ; au-delà
/// de deux secondes d'attente, 503.
#[utoipa::path(
    post,
    path = "/auth/login",
    operation_id = "account_login",
    tag = "compte",
    summary = "Connexion",
    request_body = Login,
    responses(
        (status = 200, description = "Session ouverte ; cookie `synalyse_session` posé.", body = super::doc::Done),
        (status = 400, description = "Adresse ou mot de passe manquant ou incorrect (`bad_request`).", body = ErrorBody),
        (status = 429, description = "Trop d'échecs récents pour cette adresse électronique ou IP \
                                      (`too_many_requests`).", body = ErrorBody),
        (status = 503, description = "Trop de connexions en cours de vérification : réessayer après \
                                      `Retry-After` (`unavailable`).", body = ErrorBody),
    ),
    security(())
)]
pub async fn login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    super::JsonBody(body): super::JsonBody<Login>,
) -> Result<Response, AppError> {
    authz::public();
    let email = body.email.trim().to_lowercase();
    if email.is_empty() || body.password.is_empty() {
        return Err(AppError::bad("Adresse e-mail et mot de passe requis."));
    }
    let ip = ingest::client_ip(&headers, peer, state.config.trusted_proxies);
    let salt = state.salts.today(&state.pool, chrono::Utc::now()).await?;
    let (by_email, by_address) = (limiter::email_key(&salt, &email), limiter::address_key(&salt, ip));
    // Le tour de vérification d'abord, le limiteur ensuite : des essais simultanés passent un à
    // un (`SYNALYSE_PASSWORD_CHECKS` au plus) entre la lecture du compteur et l'échec compté, et
    // la mémoire d'Argon2 reste bornée.
    let _turn = tokio::time::timeout(
        PASSWORD_WAIT,
        PASSWORD_TURNS.get_or_init(|| tokio::sync::Semaphore::new(state.config.password_checks)).acquire(),
    )
    .await
    .map_err(|_| AppError::Unavailable {
        message: "Trop de connexions en cours : réessayez.".into(),
        retry_after: PASSWORD_WAIT.as_secs(),
    })?
    .map_err(|e| AppError::Internal(e.to_string()))?;
    let mut client = state.pool.get().await?;
    let blocked = if limiter::blocked(&**client, &by_email, limiter::MAX_FAILURES).await? {
        Some((&by_email, "account"))
    } else if limiter::blocked(&**client, &by_address, limiter::MAX_FAILURES_PER_ADDRESS).await? {
        Some((&by_address, "address"))
    } else {
        None
    };
    if let Some((key, limit)) = blocked {
        // Une entrée par fenêtre de blocage : les essais suivants ne remplissent pas le journal.
        if limiter::first_block(&**client, key).await? {
            let user = client
                .query_opt("SELECT id FROM users WHERE lower(email) = $1", &[&email])
                .await?
                .map(|r| r.get::<_, i64>(0));
            let after = (limit == "address").then(|| json!({ "limit": limit }));
            audit::record_auth(&**client, "auth.login_blocked", user, ip, after).await?;
        }
        return Err(AppError::TooManyRequests);
    }
    let row = client
        .query_opt("SELECT id, password_hash FROM users WHERE lower(email) = $1 AND disabled_at IS NULL", &[&email])
        .await?;
    let (user_id, stored): (Option<i64>, String) = match row {
        Some(row) => (Some(row.get(0)), row.get(1)),
        // Compte inconnu : on hache quand même, pour que le temps de réponse ne le révèle pas.
        None => (None, String::new()),
    };
    let password = body.password;
    let valid = tokio::task::spawn_blocking(move || {
        if stored.is_empty() {
            ids::hash_password(&password);
            false
        } else {
            ids::verify_password(&password, &stored)
        }
    })
    .await
    .map_err(|e| AppError::Internal(e.to_string()))?;
    let Some(user_id) = user_id.filter(|_| valid) else {
        limiter::record_failure(&**client, &by_email).await?;
        limiter::record_failure(&**client, &by_address).await?;
        let reason = if user_id.is_some() { "password" } else { "unknown_account" };
        audit::record_auth(&**client, "auth.login_failed", user_id, ip, Some(json!({ "reason": reason }))).await?;
        return Err(AppError::bad("Adresse e-mail ou mot de passe incorrect."));
    };
    limiter::reset(&**client, &by_email).await?;
    drop(_turn);

    let token = ids::random_token();
    let hash = auth::token_hash(&token);
    let tx = client.transaction().await?;
    tx.execute(
        "INSERT INTO user_sessions (token_hash, user_id, expires_at) VALUES ($1, $2, now() + make_interval(days => $3))",
        &[&hash.as_slice(), &user_id, &(SESSION_DAYS as i32)],
    )
    .await?;
    audit::record_auth(&*tx, "auth.login", Some(user_id), ip, None).await?;
    tx.commit().await?;
    client.execute("DELETE FROM user_sessions WHERE expires_at < now()", &[]).await?;

    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().insert(header::SET_COOKIE, session_cookie(&state, &token, SESSION_DAYS * 86400));
    Ok(response)
}

/// Déconnexion : la session est révoquée, et la révocation journalisée.
#[utoipa::path(
    post,
    path = "/auth/logout",
    operation_id = "account_logout",
    tag = "compte",
    summary = "Déconnexion",
    responses((status = 200, description = "Session révoquée, cookie effacé.", body = super::doc::Done)),
    security(())
)]
pub async fn logout(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    authz::public();
    if let Some(token) = auth::cookie_value(&headers, SESSION_COOKIE) {
        let hash = auth::token_hash(token);
        let mut client = state.pool.get().await?;
        let tx = client.transaction().await?;
        let ended = tx
            .query_opt("DELETE FROM user_sessions WHERE token_hash = $1 RETURNING user_id", &[&hash.as_slice()])
            .await?;
        if let Some(row) = ended {
            let ip = ingest::client_ip(&headers, peer, state.config.trusted_proxies);
            audit::record_auth(&*tx, "auth.logout", Some(row.get(0)), ip, None).await?;
        }
        tx.commit().await?;
    }
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().insert(header::SET_COOKIE, session_cookie(&state, "", 0));
    Ok(response)
}

/// Compte, organisations et projets ouverts à l'utilisateur : son rôle effectif sur chacun, ou
/// l'accès du support qui le lui ouvre.
#[utoipa::path(
    get,
    path = "/me",
    operation_id = "account_me",
    tag = "compte",
    summary = "Compte courant",
    responses((status = 200, description = "Compte, organisations et projets ouverts.", body = super::doc::Me)),
    security(("session" = []))
)]
pub async fn me(State(state): State<AppState>, principal: Principal) -> Result<Json<serde_json::Value>, AppError> {
    let client = state.pool.get().await?;
    let access = authz::check(&**client, &principal, On::Account, Permission::ReadAccount, Resource::None).await?;
    let user_id = access.user_id().ok_or(AppError::Forbidden)?;
    let staff = matches!(principal, Principal::User { staff: true, .. });
    let user = client.query_one("SELECT id, email, name FROM users WHERE id = $1", &[&user_id]).await?;
    let orgs = client
        .query(
            "SELECT o.id, o.name, m.role FROM organizations o JOIN memberships m ON m.org_id = o.id
              WHERE m.user_id = $1 ORDER BY o.name, o.id",
            &[&user_id],
        )
        .await?;
    let projects = authz::visible_projects(&**client, user_id, staff).await?;
    Ok(Json(json!({
        "user": {
            "id": user.get::<_, i64>(0),
            "email": user.get::<_, String>(1),
            "name": user.get::<_, String>(2),
            "support_staff": staff,
        },
        "organizations": orgs.iter().map(|r| json!({
            "id": r.get::<_, i64>(0), "name": r.get::<_, String>(1), "role": r.get::<_, String>(2),
        })).collect::<Vec<_>>(),
        "projects": projects,
        "geoip": state.geoip.credit(),
    })))
}
