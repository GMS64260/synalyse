//! Visiteurs reconnus (consentement donné ou utilisateur identifié) : liste, fiche, rétention.
//!
//! L'identifiant interne d'un visiteur est un entier de 63 bits : il voyage en texte, la
//! précision des nombres JavaScript ne suffit pas.

use std::collections::{BTreeMap, HashMap};

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_postgres::GenericClient;
use utoipa::IntoParams;

use super::cursor::{self, Cursor, List};
use super::doc;
use super::groups;
use super::stats::{parse_period, project_scope};
use crate::AppState;
use crate::auth::Principal;
use crate::authz::{self, On, Permission, Resource};
use crate::error::{AppError, ErrorBody};
use crate::ids;
use crate::meta::cohorts;
use crate::meta::persons::{self, Only, Person, Search};
use crate::store::pg::people;

/// Fiche telle que l'API la présente. `sessions` compte les visites détaillées : une visite
/// archivée n'y figure plus.
fn visitor_json(person: &Person, sessions: i64) -> Value {
    json!({
        "id": person.id.to_string(),
        "user": person.user,
        "first_seen": person.first_seen,
        "last_seen": person.last_seen,
        "sessions": sessions,
        "traits": person.properties,
    })
}

pub(super) fn parse_visitor(text: &str) -> Result<i64, AppError> {
    text.parse::<i64>().ok().filter(|id| *id >= 0).ok_or(AppError::NotFound)
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Personnes par page, de 1 à 200 (50 par défaut).
    #[serde(default)]
    limit: Option<i64>,
    /// Curseur rendu par la page précédente (`next_cursor`) ; absent pour la première.
    #[serde(default)]
    cursor: Option<String>,
    /// Recherche dans l'identifiant des utilisateurs. Un nombre d'au moins six chiffres trouve aussi la fiche dont le
    /// numéro finit ainsi, celle d'un visiteur sans nom comprise.
    #[serde(default)]
    q: Option<String>,
    /// `users` : seulement les utilisateurs identifiés par le site.
    #[serde(default)]
    kind: Option<String>,
    /// Seulement les personnes de cette cohorte du site ; `total` et `users` ne comptent alors qu'elles.
    #[serde(default)]
    cohort: Option<i64>,
}

/// Échappe les caractères spéciaux de LIKE : la recherche est littérale.
pub(super) fn like_pattern(text: &str) -> String {
    let mut out = String::from("%");
    for c in text.chars().take(100) {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// Un visiteur sans nom se montre par les six derniers chiffres de son numéro, « Visiteur 526970 » : on le cherche ainsi.
fn searched(text: &str) -> Search {
    let shown =
        text.get(..9).filter(|start| start.eq_ignore_ascii_case("visiteur ")).map_or(text, |_| &text[9..]).trim();
    let number = (6..=19).contains(&shown.len()) && shown.bytes().all(|byte| byte.is_ascii_digit());
    Search { user: like_pattern(text), number: number.then(|| shown.to_string()) }
}

/// Personnes du projet, de la plus récemment vue à la plus ancienne, par pages.
#[utoipa::path(
    get,
    path = "/projects/{project_id}/visitors",
    operation_id = "people_list",
    tag = "personnes",
    summary = "Lister les personnes",
    description = "Visiteurs reconnus (consentement donné ou utilisateur identifié), du plus récemment vu \
                   au plus ancien, par pages : `next_cursor` se rend tel quel dans `cursor`.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ListQuery),
    responses(
        (status = 200, description = "Une page de personnes ; les totaux du projet sur la première.", body = doc::VisitorList),
        (status = 400, description = "Curseur illisible (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ViewPeople, Resource::None).await?;
    let limit = cursor::limit(query.limit, 50, 200);
    let after = match Cursor::decode(List::Visitors, query.cursor.as_deref())? {
        Some(c) => Some((c.at, c.int_id()?)),
        None => None,
    };
    let search = query.q.as_deref().map(str::trim).filter(|q| !q.is_empty()).map(searched);
    if let Some(cohort) = query.cohort {
        cohorts::get(&**client, project_id, cohort).await?;
    }
    let only = Only { users: query.kind.as_deref() == Some("users"), search, cohort: query.cohort };
    let rows = persons::list(&**client, project_id, after, &only, limit + 1).await?;
    // Totaux sur la première page seulement : les recompter à chaque page rendrait la lecture de
    // toute la liste quadratique en nombre de personnes.
    let (total, users) = match after {
        None => persons::totals(&**client, project_id, query.cohort).await.map(|(t, u)| (Some(t), Some(u)))?,
        Some(_) => (None, None),
    };
    let shown: Vec<&Person> = rows.iter().take(limit as usize).collect();
    let ids: Vec<i64> = shown.iter().map(|p| p.id).collect();
    let counts = people::session_counts(&**client, project_id, &ids).await?;
    let page: Vec<Value> = shown.iter().map(|p| visitor_json(p, counts.get(&p.id).copied().unwrap_or(0))).collect();
    let next =
        shown.last().filter(|_| rows.len() as i64 > limit).map(|p| Cursor::encode(List::Visitors, p.last_seen, p.id));
    Ok(Json(json!({
        "visitors": page,
        "next_cursor": next,
        "total": total,
        "users": users,
    })))
}

/// Fiche d'un visiteur : ses dernières visites et ses enregistrements.
#[utoipa::path(
    get,
    path = "/projects/{project_id}/visitors/{visitor_id}",
    operation_id = "people_get",
    tag = "personnes",
    summary = "Fiche d'une personne",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("visitor_id" = String, Path, description = "Identifiant interne du visiteur, en texte")),
    responses((status = 200, description = "La personne, ses cinquante dernières visites et le nombre de ses \
                                            enregistrements.", body = doc::VisitorDetail)),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn get(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, visitor)): Path<(i64, String)>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    let visitor = parse_visitor(&visitor)?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ViewPeople, Resource::Visitor(visitor))
        .await?;
    Ok(Json(detail(&**client, project_id, visitor).await?))
}

/// Identifiants montrés sur une fiche.
const IDENTIFIERS: i64 = 20;

/// Fiche complète d'une personne.
pub(super) async fn detail(client: &impl GenericClient, project_id: i64, visitor: i64) -> Result<Value, AppError> {
    let person = persons::get(client, project_id, visitor).await?.ok_or(AppError::NotFound)?;
    let counts = people::session_counts(client, project_id, &[visitor]).await?;
    let sessions = people::recent_sessions(client, project_id, visitor, 50).await?;
    let recordings: i64 = client
        .query_one(
            "SELECT count(*)::bigint FROM recordings WHERE project_id = $1 AND actor_id = $2",
            &[&project_id, &visitor],
        )
        .await?
        .get(0);
    let mut body = visitor_json(&person, counts.get(&visitor).copied().unwrap_or(0));
    body["identifiers"] = json!(persons::identifiers(client, project_id, visitor, IDENTIFIERS).await?);
    body["identifiers_count"] = json!(persons::identifiers_count(client, project_id, visitor).await?);
    body["recordings"] = json!(recordings);
    let named = |(id, name): (i64, String)| json!({ "id": id, "name": name });
    let cohorts = cohorts::of_person(client, project_id, visitor).await?;
    body["cohorts"] = cohorts.into_iter().map(named).collect();
    body["groups"] = json!(groups::of_person(client, project_id, visitor).await?);
    body["recent_sessions"] = sessions
        .iter()
        .map(|s| {
            json!({
                "id": s.id.to_string(),
                "started_at": s.started_at,
                "duration_seconds": (s.last_at - s.started_at).num_seconds().max(0),
                "entry_path": s.entry_path,
                "exit_path": s.exit_path,
                "pageviews": s.pageviews,
                "events": s.events,
                "channel": s.channel,
                "referrer": s.referrer_host,
                "device": s.device,
                "browser": s.browser,
                "os": s.os,
                "country": s.country,
                "region": s.region,
                "city": s.city,
            })
        })
        .collect();
    Ok(body)
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EventsQuery {
    /// Événements par page, de 1 à 500 (100 par défaut).
    #[serde(default)]
    limit: Option<i64>,
    /// Curseur rendu par la page précédente (`next_cursor`) ; absent pour la première.
    #[serde(default)]
    cursor: Option<String>,
}

/// Dernière ligne lue d'un fil : son instant et son uuid ; None au début.
type FeedPlace = Option<(DateTime<Utc>, String)>;

/// Page demandée d'un fil : combien de lignes, et l'instant et l'uuid de la dernière déjà lue.
pub(super) fn feed_after(query: EventsQuery) -> Result<(i64, FeedPlace), AppError> {
    let after = match Cursor::decode(List::Feed, query.cursor.as_deref())? {
        // L'uuid relu sous sa forme canonique : la requête le compare comme uuid.
        Some(c) => match ids::Uuid::parse(&c.id) {
            Some(_) => Some((c.at, c.id)),
            None => return Err(AppError::bad("Curseur invalide : reprenez la valeur de next_cursor telle quelle.")),
        },
        None => None,
    };
    Ok((cursor::limit(query.limit, 100, 500), after))
}

/// Fil des pages vues et des événements d'un visiteur, du plus récent au plus ancien. Les
/// événements de sa visite anonyme rattachée en font partie.
#[utoipa::path(
    get,
    path = "/projects/{project_id}/visitors/{visitor_id}/events",
    operation_id = "people_events",
    tag = "personnes",
    summary = "Fil d'une personne",
    description = "Pages vues et événements de la personne, du plus récent au plus ancien, par pages. Les \
                   événements de sa visite anonyme rattachée en font partie.",
    params(("project_id" = i64, Path, description = "Identifiant du projet"), ("visitor_id" = String, Path, description = "Identifiant interne du visiteur, en texte"), EventsQuery),
    responses(
        (status = 200, description = "Une page du fil.", body = doc::Feed),
        (status = 400, description = "Curseur illisible (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn events(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, visitor)): Path<(i64, String)>,
    Query(query): Query<EventsQuery>,
) -> Result<Json<Value>, AppError> {
    let client = state.pool.get().await?;
    let visitor = parse_visitor(&visitor)?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ViewPeople, Resource::Visitor(visitor))
        .await?;
    let (limit, after) = feed_after(query)?;
    // Pas de fiche, pas de fil : un anonyme n'en a pas, un identifiant d'un autre projet non plus.
    if persons::get(&**client, project_id, visitor).await?.is_none() {
        return Ok(Json(json!({ "events": [], "next_cursor": null })));
    }
    let set = persons::actor_set(&**client, project_id, visitor).await?;
    let rows = people::feed(&**client, project_id, &set, after, limit + 1).await?;
    let page: Vec<Value> = rows.iter().take(limit as usize).map(feed_json).collect();
    let next = rows
        .get(limit as usize - 1)
        .filter(|_| rows.len() as i64 > limit)
        .map(|e| Cursor::encode(List::Feed, e.ts, &e.uuid));
    Ok(Json(json!({ "events": page, "next_cursor": next })))
}

/// Forme historique du fil : « page » ou « event », le titre à part, `session` absente (null)
/// pour un événement hors visite.
pub(super) fn feed_json(event: &people::FeedEvent) -> Value {
    let pageview = event.name == crate::store::PAGEVIEW;
    // Le titre de page est rangé dans `props` sous `$title` depuis 0009 : il en ressort ici. Une
    // propriété `title` envoyée par le site reste dans les propriétés.
    let (title, props) = match event.props.clone() {
        Some(Value::Object(mut map)) if map.contains_key(crate::store::PAGE_TITLE) => {
            let title = map.remove(crate::store::PAGE_TITLE).and_then(|t| t.as_str().map(str::to_string));
            (title, (!map.is_empty()).then_some(Value::Object(map)))
        }
        other => (None, other),
    };
    json!({
        "ts": event.ts,
        "kind": if pageview { "page" } else { "event" },
        "name": if pageview { None } else { Some(&event.name) },
        "path": event.path,
        "title": title,
        "props": props,
        "session": event.session_id.map(|id| id.to_string()),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Day,
    Week,
    Month,
}

impl Unit {
    fn parse(text: Option<&str>) -> Result<Self, AppError> {
        match text.unwrap_or("week") {
            "day" => Ok(Self::Day),
            "week" => Ok(Self::Week),
            "month" => Ok(Self::Month),
            _ => Err(AppError::bad("Unité de rétention inconnue : day, week ou month.")),
        }
    }

    /// Début de la période qui contient ce jour (les semaines commencent le lundi).
    pub fn start(self, day: NaiveDate) -> NaiveDate {
        match self {
            Self::Day => day,
            Self::Week => day - chrono::Duration::days(i64::from(day.weekday().num_days_from_monday())),
            Self::Month => day.with_day(1).expect("premier du mois"),
        }
    }

    /// Nombre de périodes entières entre deux débuts de période.
    pub fn index(self, cohort: NaiveDate, period: NaiveDate) -> i64 {
        match self {
            Self::Day => (period - cohort).num_days(),
            Self::Week => (period - cohort).num_days() / 7,
            Self::Month => {
                i64::from(period.year() - cohort.year()) * 12 + i64::from(period.month()) - i64::from(cohort.month())
            }
        }
    }
}

const MAX_RETENTION_PERIODS: i64 = 26;

/// Tableau de rétention : une ligne par cohorte (les visiteurs vus pour la première fois
/// pendant une période), une colonne par période écoulée depuis.
pub fn retention_table(
    unit: Unit,
    from: NaiveDate,
    to: NaiveDate,
    today: NaiveDate,
    first_days: &[(i64, NaiveDate)],
    activity: &[(i64, NaiveDate)],
) -> Value {
    let mut cohort_of: HashMap<i64, NaiveDate> = HashMap::new();
    let mut sizes: BTreeMap<NaiveDate, i64> = BTreeMap::new();
    let mut cursor = unit.start(from);
    while cursor <= to {
        sizes.insert(cursor, 0);
        // Le début de la période suivante : un saut plus long que la période, ramené à son début.
        let step = match unit {
            Unit::Day => 1,
            Unit::Week => 7,
            Unit::Month => 32,
        };
        cursor = unit.start(cursor + chrono::Duration::days(step));
    }
    for (visitor, first_day) in first_days {
        if *first_day < from || *first_day > to {
            continue;
        }
        let cohort = unit.start(*first_day);
        cohort_of.insert(*visitor, cohort);
        *sizes.entry(cohort).or_default() += 1;
    }
    // (cohorte, rang de la période) → visiteurs distincts revenus.
    let mut returned: HashMap<(NaiveDate, i64), std::collections::HashSet<i64>> = HashMap::new();
    for (visitor, day) in activity {
        let Some(cohort) = cohort_of.get(visitor) else { continue };
        let index = unit.index(*cohort, unit.start(*day));
        if (0..=MAX_RETENTION_PERIODS).contains(&index) {
            returned.entry((*cohort, index)).or_default().insert(*visitor);
        }
    }
    let current = unit.start(today);
    let cohorts: Vec<Value> = sizes
        .iter()
        .map(|(cohort, size)| {
            // Une période qui n'est pas encore commencée n'a pas de valeur : elle n'est pas « zéro ».
            let elapsed = unit.index(*cohort, current).clamp(0, MAX_RETENTION_PERIODS);
            let values: Vec<i64> = (0..=elapsed)
                .map(|i| if i == 0 { *size } else { returned.get(&(*cohort, i)).map_or(0, |set| set.len() as i64) })
                .collect();
            json!({ "start": cohort, "size": size, "values": values })
        })
        .collect();
    let total: i64 = sizes.values().sum();
    json!({ "unit": match unit { Unit::Day => "day", Unit::Week => "week", Unit::Month => "month" }, "visitors": total, "cohorts": cohorts })
}

/// `GET retention?from&to&unit` : part des visiteurs reconnus qui reviennent, période après période.
#[utoipa::path(
    get,
    path = "/projects/{project_id}/retention",
    operation_id = "people_retention",
    tag = "analyse produit",
    summary = "Rétention",
    description = "Visiteurs reconnus qui reviennent, période après période, par cohorte d'arrivée. Des \
                   effectifs seulement, sans personne nommée : la portée `read` suffit.",
    params(
        ("project_id" = i64, Path, description = "Identifiant du projet"),
        doc::PeriodParams,
        ("unit" = Option<String>, Query, description = "Période : `day`, `week` (par défaut, du lundi) ou `month`."),
    ),
    responses(
        (status = 200, description = "Cohortes et retours.", body = doc::RetentionTable),
        (status = 400, description = "Période ou unité invalide (`bad_request`).", body = ErrorBody),
    ),
    security(("session" = []), ("jeton" = ["read"]), ("jeton" = ["read_personal"]), ("jeton" = ["admin"]))
)]
pub async fn retention(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<i64>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, AppError> {
    let period = parse_period(&query)?;
    let unit = Unit::parse(query.get("unit").map(String::as_str))?;
    let client = state.pool.get().await?;
    authz::check(&**client, &principal, On::Project(project_id), Permission::ReadAnalytics, Resource::None).await?;
    let scope = project_scope(&**client, project_id).await?;
    let range = period.range(&scope)?;
    let today = Utc::now().with_timezone(&scope.tz).date_naive();
    let first_days = persons::first_days(&**client, project_id, period.from, period.to).await?;
    let activity = people::retention_activity(&**client, &scope, &range).await?;
    Ok(Json(retention_table(unit, period.from, period.to, today, &first_days, &activity)))
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;

    use super::*;

    fn d(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[test]
    fn period_starts_and_ranks() {
        assert_eq!(Unit::Week.start(d("2026-11-26")), d("2026-11-23"), "jeudi → lundi");
        assert_eq!(Unit::Week.start(d("2026-11-23")), d("2026-11-23"));
        assert_eq!(Unit::Month.start(d("2026-11-26")), d("2026-11-01"));
        assert_eq!(Unit::Week.index(d("2026-11-02"), d("2026-11-23")), 3);
        assert_eq!(Unit::Month.index(d("2025-11-01"), d("2026-02-01")), 3);
        assert_eq!(Unit::Day.index(d("2026-11-02"), d("2026-11-05")), 3);
    }

    #[test]
    fn weekly_retention() {
        // Semaine du 2 : visiteurs 1, 2, 3. Semaine du 9 : visiteur 4. Le 5 est hors période.
        let firsts = [
            (1, d("2026-11-02")),
            (2, d("2026-11-04")),
            (3, d("2026-11-08")),
            (4, d("2026-11-10")),
            (5, d("2026-10-20")),
        ];
        let activity = [
            (1, d("2026-11-02")),
            (1, d("2026-11-09")),
            (1, d("2026-11-11")), // deux visites la même semaine : compté une fois
            (1, d("2026-11-17")),
            (2, d("2026-11-04")),
            (2, d("2026-11-16")),
            (3, d("2026-11-08")),
            (4, d("2026-11-10")),
            (5, d("2026-11-10")),
        ];
        let table = retention_table(Unit::Week, d("2026-11-02"), d("2026-11-15"), d("2026-11-18"), &firsts, &activity);
        assert_eq!(table["visitors"], 4);
        let cohorts = table["cohorts"].as_array().unwrap();
        assert_eq!(cohorts.len(), 2);
        assert_eq!(cohorts[0], json!({ "start": "2026-11-02", "size": 3, "values": [3, 1, 2] }));
        assert_eq!(
            cohorts[1],
            json!({ "start": "2026-11-09", "size": 1, "values": [1, 0] }),
            "la semaine 2 n'a pas commencé"
        );
    }

    #[test]
    fn empty_cohorts_are_listed() {
        let table =
            retention_table(Unit::Day, d("2026-11-01"), d("2026-11-03"), d("2026-11-03"), &[(1, d("2026-11-03"))], &[]);
        let cohorts = table["cohorts"].as_array().unwrap();
        assert_eq!(cohorts.len(), 3);
        assert_eq!(cohorts[0]["size"], 0);
        assert_eq!(cohorts[2]["values"], json!([1]));
        let months = retention_table(Unit::Month, d("2026-01-15"), d("2026-03-02"), d("2026-03-02"), &[], &[]);
        let starts: Vec<&str> =
            months["cohorts"].as_array().unwrap().iter().map(|c| c["start"].as_str().unwrap()).collect();
        assert_eq!(starts, ["2026-01-01", "2026-02-01", "2026-03-01"]);
    }

    #[test]
    fn the_feed_keeps_the_page_title_apart_from_the_properties() {
        let at = "2026-11-24T10:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let event = |name: &str, props: Option<Value>| {
            feed_json(&people::FeedEvent {
                ts: at,
                name: name.into(),
                uuid: "0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b".into(),
                path: "/blog".into(),
                props,
                session_id: Some(7),
            })
        };
        let custom = event("Lecture", Some(json!({"$title": "Blog", "title": "Article X"})));
        assert_eq!((custom["kind"].as_str(), custom["title"].as_str()), (Some("event"), Some("Blog")));
        assert_eq!(custom["props"], json!({"title": "Article X"}), "la propriété du site reste");
        let untitled = event("Lecture", Some(json!({"title": "Article X"})));
        assert_eq!(
            (untitled["title"].clone(), untitled["props"].clone()),
            (Value::Null, json!({"title": "Article X"}))
        );
        let page = event("$pageview", Some(json!({"$title": "Accueil"})));
        assert_eq!(
            (page["kind"].as_str(), page["name"].clone(), page["title"].as_str()),
            (Some("page"), Value::Null, Some("Accueil"))
        );
        assert_eq!((page["props"].clone(), page["session"].as_str()), (Value::Null, Some("7")));
    }

    #[test]
    fn search_is_literal() {
        assert_eq!(like_pattern("50%_a\\"), "%50\\%\\_a\\\\%");
    }

    #[test]
    fn a_nameless_visitor_is_found_by_the_number_shown() {
        let number = |text: &str| searched(text).number;
        assert_eq!(number("Visiteur 526970").as_deref(), Some("526970"));
        assert_eq!(number("visiteur  7621862625329526970").as_deref(), Some("7621862625329526970"));
        assert_eq!(number("526970").as_deref(), Some("526970"));
        for text in ["52697", "client-526970", "Visiteur", "Visiteur é526970", "526970%", "76218626253295269701"] {
            assert_eq!(number(text), None, "{text}");
        }
    }
}
