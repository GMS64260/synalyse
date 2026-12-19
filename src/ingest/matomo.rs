//! Pont limité aux commandes de suivi utilisées par les sites déjà équipés.

use std::borrow::Cow;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono_tz::Tz;
use serde_json::json;

use super::{Browser, LiveHit, Project, RawEvent, clip, write_live};
use crate::metrics::{self, Rejection};
use crate::{AppState, error::AppError, referrer};

pub(super) type Fields<'a> = HashMap<Cow<'a, str>, Cow<'a, str>>;

const PIXEL: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff\x21\xf9\x04\x01\x00\x00\x00\x00\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00\x3b";

fn field<'a>(fields: &'a Fields<'_>, name: &str) -> Option<&'a str> {
    fields.get(name).map(Cow::as_ref).map(str::trim).filter(|value| !value.is_empty())
}

pub(super) fn event(fields: &Fields<'_>) -> Option<RawEvent> {
    let url = field(fields, "url")?;
    let (name, props) = if let Some(action) = field(fields, "e_a") {
        let category = field(fields, "e_c")?;
        let label = field(fields, "e_n").map(|v| clip(v, 300));
        let value = field(fields, "e_v").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
        (Some(action.to_owned()), Some(json!({"category": clip(category, 100), "label": label, "value": value})))
    } else if field(fields, "e_c").is_some() {
        return None;
    } else if let Some(target) = field(fields, "download").or_else(|| field(fields, "link")) {
        let host = referrer::parse_url(target)?.host;
        let name = if field(fields, "download").is_some() { "download" } else { "outlink" };
        (Some(name.into()), Some(json!({"target_host": clip(&host, 255)})))
    } else if let Some(goal) = field(fields, "idgoal") {
        let id = goal.parse::<i32>().ok().filter(|id| *id > 0)?;
        let revenue = field(fields, "revenue").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
        (Some("matomo_goal".into()), Some(json!({"goal_id": id, "revenue": revenue})))
    } else if ["ca", "ping", "search", "c_n", "ec_id", "bots"].iter().any(|key| field(fields, key).is_some()) {
        return None;
    } else {
        (None, None)
    };
    Some(RawEvent {
        t: name.as_ref().map(|_| "event".into()),
        n: name,
        u: url.into(),
        r: field(fields, "urlref").map(str::to_owned),
        ti: field(fields, "action_name").map(str::to_owned),
        p: props,
        o: None,
    })
}

async fn receive(state: &AppState, peer: SocketAddr, headers: &HeaderMap, fields: &Fields<'_>) -> Result<(), AppError> {
    if field(fields, "rec") != Some("1") {
        metrics::reject(Rejection::Payload, 1);
        return Ok(());
    }
    if field(fields, "bots") == Some("1") {
        metrics::reject(Rejection::Robot, 1);
        return Ok(());
    }
    if ["dnt", "sec-gpc"].iter().any(|key| headers.get(*key).is_some_and(|value| value == "1")) {
        metrics::reject(Rejection::DoNotTrack, 1);
        return Ok(());
    }
    let Some(site_id) = field(fields, "idsite").and_then(|v| v.parse::<i32>().ok()).filter(|id| *id > 0) else {
        metrics::reject(Rejection::UnknownProject, 1);
        return Ok(());
    };
    let Some(browser) = Browser::from_request(headers, peer, state.config.trusted_proxies) else {
        metrics::reject(Rejection::Robot, 1);
        return Ok(());
    };
    let Some(raw) = event(fields) else {
        metrics::reject(Rejection::InvalidEvent, 1);
        return Ok(());
    };
    let client = state.pool.get().await?;
    let Some(row) = client
        .query_opt(
            "SELECT id, timezone, domains FROM projects
              WHERE matomo_site_id = $1 AND archived_at IS NULL AND cardinality(domains) > 0",
            &[&site_id],
        )
        .await?
    else {
        metrics::reject(Rejection::UnknownProject, 1);
        return Ok(());
    };
    drop(client);
    let timezone: String = row.get(1);
    let project = Arc::new(Project {
        id: row.get(0),
        tz: timezone.parse::<Tz>().unwrap_or(chrono_tz::UTC),
        domains: row.get(2),
        recording: Default::default(),
    });
    let hit = LiveHit {
        d: None,
        tr: None,
        l: field(fields, "lang").map(str::to_owned),
        sw: field(fields, "res").and_then(|v| v.split_once('x')).and_then(|(width, _)| width.parse().ok()),
        e: vec![raw],
    };
    write_live(state, project, browser, hit).await
}

pub async fn collect(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    RawQuery(query): RawQuery,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let mut fields: Fields<'_> = form_urlencoded::parse(query.as_deref().unwrap_or("").as_bytes()).collect();
    fields.extend(form_urlencoded::parse(&body));
    let result = if method == Method::HEAD { Ok(()) } else { receive(&state, peer, &headers, &fields).await };
    let response = match result {
        Err(error) => error.into_response(),
        Ok(()) if field(&fields, "send_image") == Some("0") => StatusCode::NO_CONTENT.into_response(),
        Ok(()) => ([(header::CONTENT_TYPE, "image/gif")], PIXEL).into_response(),
    };
    cors(response)
}

fn cors(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    headers.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static("retry-after"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, OPTIONS"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("content-type"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub async fn preflight() -> Response {
    cors(StatusCode::NO_CONTENT.into_response())
}

pub async fn opt_out(RawQuery(query): RawQuery) -> Response {
    let fields: Fields<'_> = form_urlencoded::parse(query.as_deref().unwrap_or("").as_bytes()).collect();
    if field(&fields, "module") != Some("CoreAdminHome") || field(&fields, "action") != Some("optOutJS") {
        return AppError::NotFound.into_response();
    }
    let mut response = crate::script(include_str!("../../tracker/matomo-opt-out.js").into());
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

pub async fn tracker() -> Response {
    crate::script(include_str!("../../tracker/matomo.js").into())
}
