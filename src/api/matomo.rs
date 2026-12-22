//! Sous-ensemble de l’API de rapports Matomo utilisé par les intégrations existantes. Un site mesuré
//! sans bandeau (`crate::exempt`) y rend les mêmes nombres que dans l'API : listes arrondies, sources
//! vides, durées et rebonds nuls sous cinq visiteurs.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Form, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use chrono::{Datelike, Days, Months, NaiveDate, Utc};
use chrono_tz::Tz;
use serde_json::{Map, Value, json};
use tokio_postgres::GenericClient;

use super::stats::{Period, period_from_days};
use crate::store::pg::audience::{self, AudienceDay, Dimension};
use crate::store::{DayRange, ProjectScope, QueryContext};
use crate::{
    AppState,
    auth::{self, Principal, Scope, Target},
    authz::{self, On, Permission, Resource},
    error::AppError,
};

pub async fn report(State(state): State<AppState>, Form(params): Form<HashMap<String, String>>) -> Response {
    let mut response = match read(&state, &params).await {
        Ok(data) => Json(data).into_response(),
        Err(error) => {
            let message = match &error {
                AppError::Unauthorized => "Jeton d’authentification invalide.",
                AppError::NotFound | AppError::Forbidden => "Ce jeton n’a pas accès à ce rapport.",
                AppError::BadRequest(reason) | AppError::Closed(reason) => reason,
                _ => "Rapport momentanément indisponible.",
            };
            let json = Json(json!({"result": "error", "message": message}));
            (error.into_response().status(), json).into_response()
        }
    };
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Décision d'authz lue comme un oui ou un non ; une autre erreur remonte.
fn granted(decision: Result<authz::Access, AppError>) -> Result<bool, AppError> {
    match decision {
        Ok(_) => Ok(true),
        Err(AppError::Forbidden | AppError::NotFound) => Ok(false),
        Err(error) => Err(error),
    }
}

async fn read(state: &AppState, params: &HashMap<String, String>) -> Result<Value, AppError> {
    let get = |key: &str| params.get(key).map(String::as_str).unwrap_or("");
    if get("module") != "API" {
        return Err(AppError::NotFound);
    }
    if !matches!(get("format"), "" | "JSON" | "json") || !get("segment").is_empty() {
        return Err(AppError::bad("Seuls les rapports JSON sans segment sont pris en charge."));
    }
    let token = get("token_auth");
    if token.is_empty() || token.len() > 128 {
        return Err(AppError::Unauthorized);
    }
    let mut client = state.pool.get().await?;
    let principal = auth::authenticate_token(&client, token).await?;
    // Un jeton d'organisation n'a pas de site Matomo à lui : ces rapports demandent celui d'un projet.
    let Principal::Token { target: Target::Project(project), scope, .. } = principal else {
        return Err(AppError::Unauthorized);
    };
    let row = client
        .query_opt(
            "SELECT matomo_site_id, timezone, exempt_mode FROM projects WHERE id = $1 AND archived_at IS NULL",
            &[&project],
        )
        .await?
        .ok_or(AppError::Unauthorized)?;
    let site: Option<i32> = row.get(0);
    // Ce que le jeton ouvre sur son projet, décidé par authz : lire les analyses, l'administrer.
    let readable = granted(
        authz::check(&**client, &principal, On::Project(project), Permission::ReadAnalytics, Resource::None).await,
    )?;
    let administrable = granted(
        authz::check(&**client, &principal, On::Project(project), Permission::AdminProject, Resource::None).await,
    )?;
    let visible = site.filter(|_| readable);
    let admin = site.filter(|_| administrable);
    let method = get("method");
    match method {
        "UsersManager.hasSuperUserAccess" => return Ok(json!(false)),
        "SitesManager.getSitesIdWithAdminAccess" | "SitesManager.getSitesIdWithWriteAccess" => {
            return Ok(json!(admin.into_iter().collect::<Vec<_>>()));
        }
        "SitesManager.getSitesIdWithAtLeastViewAccess" => return Ok(json!(visible.into_iter().collect::<Vec<_>>())),
        _ => {}
    }
    // Rapports : jetons de lecture seulement, comme les jetons « view » de Matomo.
    if !readable
        || !matches!(scope, Scope::Read | Scope::ReadPersonal)
        || site.is_none()
        || get("idSite").parse::<i32>().ok() != site
    {
        return Err(AppError::Forbidden);
    }

    let timezone: String = row.get(1);
    let tz = timezone.parse::<Tz>().unwrap_or(chrono_tz::UTC);
    let today = Utc::now().with_timezone(&tz).date_naive();
    let (period, series) = dates(today, get("period"), get("date"))?;
    let scope = QueryContext::new(ProjectScope { id: project, tz }, row.get(2));
    let range = period.range(&scope)?;
    // « API.get » réunit chez Matomo les totaux de plusieurs rapports : ceux-ci y sont déjà ensemble.
    if matches!(method, "VisitsSummary.get" | "API.get" | "Actions.get") {
        return summary(&**client, &scope, &range, series, method == "Actions.get").await;
    }
    if series.is_some() {
        return Err(AppError::bad("Ce rapport attend une période unique."));
    }
    let limit = get("filter_limit").parse::<i64>().unwrap_or(100).clamp(1, 500);
    let (dimension, metric) = match method {
        "Actions.getPageUrls" => ("page", "nb_hits"),
        "Referrers.getReferrerType" => ("channel", "nb_visits"),
        "DevicesDetection.getType" => ("device", "nb_visits"),
        "Events.getAction" => ("custom_event", "nb_events"),
        _ => return Err(AppError::bad("Méthode de rapport indisponible.")),
    };
    // Une liste vide, que les intégrations savent lire, plutôt qu'une erreur.
    if scope.exempt && dimension == "channel" {
        return Ok(json!([]));
    }
    let dim = Dimension::parse(dimension).ok_or_else(|| AppError::Internal(format!("dimension {dimension}")))?;
    // Pages et événements joignent les événements aux visites : transaction des rapports.
    let tx = super::stats::report_transaction(&mut client).await?;
    let rows = super::stats::audience_rank(&*tx, &scope, &range, dim, limit).await?;
    tx.commit().await?;
    Ok(json!(
        rows.into_iter()
            .map(|(key, count)| {
                let label = if dimension == "channel" {
                    let (name, segment) = match key.as_str() {
                        "1" => ("Moteurs de recherche", "search"),
                        "2" => ("Réseaux sociaux", "social"),
                        "3" => ("Sites web", "website"),
                        "4" => ("Campagnes", "campaign"),
                        "5" => ("Assistants IA", "ai"),
                        _ => ("Entrées directes", "direct"),
                    };
                    return json!({"label": name, "segment": format!("referrerType=={segment}"), "nb_visits": count});
                } else if dimension == "device" {
                    match key.as_str() {
                        "1" => "Bureau",
                        "2" => "Téléphone intelligent (smartphone)",
                        "3" => "Tablette",
                        _ => "Inconnu",
                    }
                } else {
                    &key
                };
                let mut object = json!({"label": label});
                object[metric] = json!(count);
                object
            })
            .collect::<Vec<_>>()
    ))
}

#[derive(Clone, Copy)]
enum Series {
    Day,
    Month,
}

fn dates(today: NaiveDate, period: &str, date: &str) -> Result<(Period, Option<Series>), AppError> {
    if !matches!(period, "range" | "day" | "month") {
        return Err(AppError::bad("Période Matomo attendue : range, day ou month."));
    }
    if let Some(days) = date.strip_prefix("last").and_then(|n| n.parse::<u32>().ok()).filter(|n| *n > 0) {
        if period == "month" {
            let from = today
                .with_day(1)
                .and_then(|day| day.checked_sub_months(Months::new(days - 1)))
                .ok_or_else(|| AppError::bad("Date Matomo invalide."))?;
            return Ok((period_from_days(from, today)?, Some(Series::Month)));
        }
        let from = today
            .checked_sub_days(Days::new(u64::from(days - 1)))
            .ok_or_else(|| AppError::bad("Date Matomo invalide."))?;
        return Ok((period_from_days(from, today)?, (period == "day").then_some(Series::Day)));
    }
    if matches!(period, "range" | "day")
        && let Some((from, to)) = date.split_once(',')
    {
        return Ok((
            period_from_days(parse_day(from, today)?, parse_day(to, today)?)?,
            (period == "day").then_some(Series::Day),
        ));
    }
    if period == "month" {
        let day = parse_day(date, today)?;
        let from = day.with_day(1).ok_or_else(|| AppError::bad("Date Matomo invalide."))?;
        let to = from
            .checked_add_months(Months::new(1))
            .and_then(|date| date.pred_opt())
            .ok_or_else(|| AppError::bad("Date Matomo invalide."))?;
        return Ok((period_from_days(from, to)?, None));
    }
    let day = parse_day(date, today)?;
    Ok((period_from_days(day, day)?, None))
}

fn parse_day(input: &str, today: NaiveDate) -> Result<NaiveDate, AppError> {
    match input {
        "today" => Ok(today),
        "yesterday" => today.pred_opt().ok_or_else(|| AppError::bad("Date Matomo invalide.")),
        _ => input.parse().map_err(|_| AppError::bad("Date Matomo invalide.")),
    }
}

#[derive(Default)]
struct Totals {
    visits: i64,
    visitors: i64,
    pageviews: i64,
    actions: i64,
    events: i64,
    bounces: i64,
    seconds: f64,
}

impl Totals {
    /// `actions` : pages vues, liens sortants, téléchargements et événements nommés, sans les
    /// conversions d'objectifs (définition de `crate::store::is_action`).
    fn add(&mut self, day: &AudienceDay) {
        self.visits += day.totals.sessions;
        self.visitors += day.totals.visitors;
        self.pageviews += day.totals.pageviews;
        self.actions += day.totals.actions;
        self.events += day.totals.events;
        self.bounces += day.totals.bounces;
        self.seconds += day.totals.seconds;
    }

    /// `one_day` : ces totaux sont ceux d'une seule journée. Comme Matomo, `nb_uniq_visitors` n'est
    /// rendu que là : la somme des visiteurs de plusieurs jours compterait deux fois qui revient.
    fn json(&self, scope: &QueryContext, pages_only: bool, one_day: bool) -> Value {
        if pages_only {
            return json!({"nb_pageviews": self.pageviews});
        }
        let average = if self.visits > 0 { self.seconds / self.visits as f64 } else { 0.0 };
        let shown = !scope.hides(self.visitors);
        // Sans bandeau, les événements sont arrondis, conversions comprises : l'écart avec un compte sans elles
        // les donnerait. Une page vue, elle, est comptée exactement.
        let actions = if scope.exempt { self.events.max(self.pageviews) } else { self.actions };
        let mut totals = json!({"nb_visits": self.visits, "nb_actions": actions, "nb_pageviews": self.pageviews,
            "bounce_count": shown.then_some(self.bounces), "sum_visit_length": shown.then_some(self.seconds),
            "avg_time_on_site": shown.then_some(average)});
        if one_day {
            totals["nb_uniq_visitors"] = json!(self.visitors);
        }
        totals
    }
}

async fn summary(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
    series: Option<Series>,
    pages_only: bool,
) -> Result<Value, AppError> {
    let rows = audience::audience_days(client, scope, range).await?;
    let one_day = matches!(series, Some(Series::Day)) || range.from == range.to;
    if let Some(series) = series {
        let key = |day: NaiveDate| match series {
            Series::Day => day.to_string(),
            Series::Month => day.format("%Y-%m").to_string(),
        };
        let mut grouped = HashMap::<String, Totals>::new();
        for row in &rows {
            grouped.entry(key(row.day)).or_default().add(row);
        }
        let mut values = Map::new();
        for day in range.from.iter_days().take_while(|day| *day <= range.to) {
            let key = key(day);
            if !values.contains_key(&key) {
                values.insert(
                    key.clone(),
                    grouped.get(&key).map_or_else(|| json!([]), |total| total.json(scope, pages_only, one_day)),
                );
            }
        }
        return Ok(Value::Object(values));
    }
    let mut total = Totals::default();
    for row in &rows {
        total.add(row);
    }
    Ok(total.json(scope, pages_only, one_day))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les visiteurs uniques ne s'additionnent pas d'un jour à l'autre : rendus pour une journée seulement.
    #[test]
    fn unique_visitors_are_given_for_a_single_day() {
        let day = |visitors| AudienceDay {
            day: NaiveDate::from_ymd_opt(2026, 11, 26).unwrap(),
            totals: audience::Totals { sessions: 9, visitors, actions: 9, events: 10, ..Default::default() },
            archived: false,
        };
        let scope = |exempt| QueryContext::new(ProjectScope { id: 1, tz: chrono_tz::UTC }, exempt);
        let mut total = Totals::default();
        total.add(&day(2));
        assert_eq!(total.json(&scope(false), false, true)["nb_uniq_visitors"], 2);
        assert_eq!(total.json(&scope(false), false, true)["bounce_count"], 0);
        assert!(total.json(&scope(true), false, true)["bounce_count"].is_null(), "deux visiteurs, sans bandeau");
        // Une conversion d'objectif n'est pas une action ; sans bandeau, l'écart la dirait.
        assert_eq!([false, true].map(|exempt| total.json(&scope(exempt), false, true)["nb_actions"].clone()), [9, 10]);
        total.add(&day(3));
        assert!(total.json(&scope(false), false, false).get("nb_uniq_visitors").is_none());
        assert_eq!(total.json(&scope(true), false, false)["nb_visits"], 18);
        assert_eq!(total.json(&scope(true), false, false)["bounce_count"], 0);
    }

    #[test]
    fn the_current_period_is_included() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 26).unwrap();
        let (days, series) = dates(today, "day", "last7").unwrap();
        assert!(matches!(series, Some(Series::Day)));
        assert_eq!(days.from.to_string(), "2026-11-20");
        let (months, series) = dates(today, "month", "last12").unwrap();
        assert!(matches!(series, Some(Series::Month)));
        assert_eq!(months.from.to_string(), "2025-12-01");
        assert_eq!(months.to, today);
        assert!(dates(today, "range", "last10000").is_err());
    }
}
