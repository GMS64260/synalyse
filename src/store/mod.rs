//! Stockage des événements et des visites. Toute requête SQL sur `events` ou `sessions`
//! passe par ce module (architecture § 4.1) : les fonctions de `pg` sont typées, aucune
//! partie du reste du code n'écrit de SQL sur ces deux tables.
//!
//! Le nom d'un événement porte son type : une page vue s'appelle `$pageview`, et le préfixe
//! `$` désigne un événement système. La définition d'une « action » est écrite ici, une fois.

pub mod pg;

use std::borrow::Cow;
use std::collections::HashMap;

use chrono::{DateTime, Days, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use deadpool_postgres::Transaction;
use serde_json::Value;

use crate::error::AppError;
use crate::exempt;
use crate::ids::Uuid;
use crate::meta::groups::TYPES;

pub const PAGEVIEW: &str = "$pageview";
pub const OUTLINK: &str = "$outlink";
pub const DOWNLOAD: &str = "$download";
pub const MATOMO_GOAL: &str = "$matomo_goal";

/// Clé de `props` qui porte le titre de la page où l'événement a eu lieu. Le préfixe `$` la
/// distingue d'une propriété `title` envoyée par le site avec un événement personnalisé.
pub const PAGE_TITLE: &str = "$title";

/// Anciens noms des événements du pont Matomo, devenus `$outlink`, `$download` et `$matomo_goal`.
/// Un objectif ou une étape d'entonnoir enregistré sous l'ancien nom compte aussi le nom système.
pub const LEGACY_SYSTEM_NAMES: [&str; 3] = ["outlink", "download", "matomo_goal"];

/// Ancien nom d'un événement système du pont Matomo (`$outlink` → `outlink`).
pub fn legacy_name(name: &str) -> Option<&str> {
    matches!(name, OUTLINK | DOWNLOAD | MATOMO_GOAL).then(|| &name[1..])
}

/// Vrai si l'événement compte comme une action de la visite (et dans `nb_actions` de Matomo) :
/// pages vues, liens sortants, téléchargements et tout événement nommé sans `$`. Les conversions
/// d'objectifs Matomo et les autres événements système n'en sont pas.
pub fn is_action(name: &str) -> bool {
    matches!(name, PAGEVIEW | OUTLINK | DOWNLOAD) || !name.starts_with('$')
}

/// Même définition qu'`is_action`, en SQL, sur une expression qui donne le nom.
pub fn action_sql(name: &str) -> String {
    format!("({name} IN ('$pageview', '$outlink', '$download') OR left({name}, 1) <> '$')")
}

/// Événements personnalisés : ni page vue ni événement système.
pub fn custom_sql(name: &str) -> String {
    format!("(left({name}, 1) <> '$')")
}

/// Nom système d'un événement du pont Matomo, seulement quand le prédicat historique le
/// reconnaît : `outlink` ou `download` avec un hôte cible, `matomo_goal` avec un objectif.
/// Un `download` d'application, sans hôte cible, garde son nom.
pub fn bridge_name(name: &str, props: Option<&Value>) -> Option<&'static str> {
    let has = |key: &str| props.and_then(Value::as_object).is_some_and(|p| p.contains_key(key));
    match name {
        "outlink" if has("target_host") => Some(OUTLINK),
        "download" if has("target_host") => Some(DOWNLOAD),
        "matomo_goal" if has("goal_id") => Some(MATOMO_GOAL),
        _ => None,
    }
}

/// Projet interrogé : son identifiant et son fuseau courant, qui définit les jours.
#[derive(Debug, Clone, Copy)]
pub struct ProjectScope {
    pub id: i64,
    pub tz: Tz,
}

/// Contexte d'une requête d'analyse (architecture § 4.3) : le projet et ce qui encadre ce que la
/// requête peut rendre. Toutes les fonctions de lecture de `store::pg` (audience, objectifs,
/// événements des entonnoirs et parcours, rétention) le reçoivent, et lisent le projet par lui
/// (`Deref`).
///
/// Il porte aussi le mode sans bandeau du site (`crate::exempt`), que ces fonctions appliquent
/// elles-mêmes : une route ne peut pas l'oublier.
#[derive(Debug, Clone, Copy)]
pub struct QueryContext {
    pub scope: ProjectScope,
    /// Mode sans bandeau (`projects.exempt_mode`).
    pub exempt: bool,
}

impl QueryContext {
    pub fn new(scope: ProjectScope, exempt: bool) -> Self {
        Self { scope, exempt }
    }

    /// Filtres demandés par une requête HTTP. Le mode sans bandeau n'en admet aucun : croiser deux
    /// critères peut isoler un visiteur.
    pub fn filters(&self, query: &HashMap<String, String>) -> Result<Filters, AppError> {
        let filters = Filters::parse(query)?;
        if self.exempt && !filters.is_empty() {
            return Err(exempt::closed("les filtres sont fermés, un croisement pourrait isoler un visiteur."));
        }
        Ok(filters)
    }

    /// Trop peu de visiteurs pour être montrés, en mode sans bandeau.
    pub fn hides(&self, visitors: i64) -> bool {
        self.exempt && visitors < exempt::MIN_COUNT
    }

    /// Un effectif tel qu'il se montre : à la dizaine en mode sans bandeau.
    pub fn rounded(&self, count: i64) -> i64 {
        if self.exempt { exempt::rounded(count) } else { count }
    }
}

impl std::ops::Deref for QueryContext {
    type Target = ProjectScope;

    fn deref(&self) -> &ProjectScope {
        &self.scope
    }
}

/// Période en jours locaux, bornes comprises, et ses bornes en UTC dans le fuseau du projet.
#[derive(Debug, Clone, Copy)]
pub struct DayRange {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// Premier instant du jour `from`.
    pub start: DateTime<Utc>,
    /// Premier instant du lendemain de `to`.
    pub end: DateTime<Utc>,
}

impl DayRange {
    pub fn new(from: NaiveDate, to: NaiveDate, tz: Tz) -> Option<Self> {
        let next = to.checked_add_days(Days::new(1))?;
        Some(Self { from, to, start: day_start(from, tz)?, end: day_start(next, tz)? })
    }

    /// Borne haute des événements d'une visite rangée dans la période : une visite dure au plus
    /// 24 h, une visite importée de Matomo à peine plus ; deux jours laissent de la marge.
    pub fn events_end(&self) -> DateTime<Utc> {
        self.end + chrono::Duration::days(2)
    }
}

/// Premier instant d'un jour local. Si minuit n'existe pas (passage à l'heure d'été à minuit),
/// c'est le premier instant valide de la journée.
pub fn day_start(day: NaiveDate, tz: Tz) -> Option<DateTime<Utc>> {
    let midnight = day.and_time(NaiveTime::MIN);
    for minutes in (0..=180).step_by(15) {
        if let Some(t) = tz.from_local_datetime(&(midnight + chrono::Duration::minutes(minutes))).earliest() {
            return Some(t.with_timezone(&Utc));
        }
    }
    None
}

/// Région et ville d'une visite `s`, suivies du code de leur pays (« Valencia, ES ») : le même nom sert dans plusieurs
/// pays. NULL sans l'une ou l'autre.
const REGION: &str = "(s.region || ', ' || s.country)";
const CITY: &str = "(s.city || ', ' || s.country)";

/// Dimension texte d'une visite, utilisable comme filtre ou comme ventilation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextDim {
    Referrer,
    UtmSource,
    UtmMedium,
    UtmCampaign,
    Browser,
    Os,
    Lang,
    Country,
    Region,
    City,
    Entry,
    Exit,
}

impl TextDim {
    pub const ALL: [(&'static str, Self); 12] = [
        ("referrer", Self::Referrer),
        ("utm_source", Self::UtmSource),
        ("utm_medium", Self::UtmMedium),
        ("utm_campaign", Self::UtmCampaign),
        ("browser", Self::Browser),
        ("os", Self::Os),
        ("lang", Self::Lang),
        ("country", Self::Country),
        ("region", Self::Region),
        ("city", Self::City),
        ("entry", Self::Entry),
        ("exit", Self::Exit),
    ];

    /// Sa valeur, sur une visite `s`.
    pub fn expression(self) -> &'static str {
        match self {
            Self::Referrer => "s.referrer_host",
            Self::UtmSource => "s.utm_source",
            Self::UtmMedium => "s.utm_medium",
            Self::UtmCampaign => "s.utm_campaign",
            Self::Browser => "s.browser",
            Self::Os => "s.os",
            Self::Lang => "s.lang",
            Self::Country => "s.country",
            Self::Region => REGION,
            Self::City => CITY,
            Self::Entry => "s.entry_path",
            Self::Exit => "s.exit_path",
        }
    }
}

/// Dimension entière d'une visite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntDim {
    Channel,
    Device,
}

impl IntDim {
    pub const ALL: [(&'static str, Self); 2] = [("channel", Self::Channel), ("device", Self::Device)];

    pub fn column(self) -> &'static str {
        match self {
            Self::Channel => "channel",
            Self::Device => "device",
        }
    }
}

/// Filtres cumulables sur les visites. Une valeur vide d'un filtre texte désigne « non renseigné ».
#[derive(Debug, Clone, Default)]
pub struct Filters {
    pub text: Vec<(TextDim, String)>,
    pub int: Vec<(IntDim, i16)>,
    /// Visites passées par cette page.
    pub page: Option<String>,
}

impl Filters {
    /// Lit les filtres des paramètres d'une requête HTTP, par `QueryContext::filters` seulement.
    fn parse(query: &HashMap<String, String>) -> Result<Self, AppError> {
        let mut filters = Self::default();
        for (param, dim) in TextDim::ALL {
            if let Some(value) = query.get(param) {
                let code = dim == TextDim::Country;
                filters.text.push((dim, if code { value.to_ascii_uppercase() } else { value.clone() }));
            }
        }
        for (param, dim) in IntDim::ALL {
            if let Some(value) = query.get(param) {
                let value = value.parse().map_err(|_| AppError::bad(format!("Filtre « {param} » invalide.")))?;
                filters.int.push((dim, value));
            }
        }
        filters.page = query.get("page").cloned();
        Ok(filters)
    }

    /// Vrai si ce paramètre d'une requête HTTP est un filtre.
    pub fn knows(param: &str) -> bool {
        param == "page"
            || TextDim::ALL.iter().any(|(name, _)| *name == param)
            || IntDim::ALL.iter().any(|(name, _)| *name == param)
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.int.is_empty() && self.page.is_none()
    }
}

/// Événement prêt à être rendu durable. Il emprunte ses textes et ses propriétés à l'événement
/// normalisé (le rédacteur réécrit un lot refusé sans recopier ses lignes) ; l'import Matomo
/// historique les possède.
#[derive(Debug, Clone)]
pub struct EventRow<'a> {
    pub project_id: i64,
    pub ts: DateTime<Utc>,
    pub uuid: Uuid,
    pub name: Cow<'a, str>,
    /// Personne résolue à l'ingestion, jamais réécrite.
    pub actor_id: i64,
    /// Identifiant tel qu'envoyé (sans le préfixe « u: ») ; None pour un anonyme.
    pub distinct_id: Option<Cow<'a, str>>,
    pub session_id: Option<i64>,
    pub host: Cow<'a, str>,
    pub path: Cow<'a, str>,
    /// Numéros de ses groupes, à la place de leur type.
    pub groups: [Option<i64>; TYPES],
    pub props: Option<Cow<'a, Value>>,
}

/// Clé d'une visite : (projet, instant d'ancrage, identifiant).
pub type SessionKey = (i64, DateTime<Utc>, i64);

/// Nouvelle visite, écrite avec ses compteurs.
#[derive(Debug, Clone)]
pub struct NewSession {
    pub project_id: i64,
    pub anchor_at: DateTime<Utc>,
    pub id: i64,
    pub actor_id: i64,
    pub identified: bool,
    pub started_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
    pub pageviews: i32,
    pub actions: i32,
    pub events: i32,
    pub entry_host: String,
    pub entry_path: String,
    pub exit_path: String,
    pub exit_at: Option<DateTime<Utc>>,
    pub channel: i16,
    pub referrer_host: Option<String>,
    pub utm_source: Option<String>,
    pub utm_medium: Option<String>,
    pub utm_campaign: Option<String>,
    pub device: i16,
    pub browser: String,
    pub os: String,
    pub lang: Option<String>,
    pub screen_w: Option<i32>,
    /// Code à deux lettres, en capitales.
    pub country: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
}

impl NewSession {
    /// Ajoute à une visite créée dans le lot ce que le lot lui apporte, comme le ferait la mise à jour.
    pub fn absorb(&mut self, delta: &SessionDelta) {
        if let Some(t) = delta.last_at {
            self.last_at = self.last_at.max(t);
        }
        self.pageviews += delta.pageviews;
        self.actions += delta.actions;
        self.events += delta.events;
        if let (Some(at), Some(path)) = (delta.exit_at, &delta.exit_path)
            && self.exit_at.is_none_or(|t| at >= t)
        {
            self.exit_at = Some(at);
            self.exit_path = path.clone();
        }
    }
}

/// Propriétés d'un événement avec le titre de page, rangé sous `$title` : une propriété
/// `title` envoyée par le site reste intacte.
pub fn with_title(props: Option<Value>, title: Option<String>) -> Option<Value> {
    let Some(title) = title else { return props };
    let mut map = match props {
        Some(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    map.insert(PAGE_TITLE.into(), Value::String(title));
    Some(Value::Object(map))
}

/// Ce qu'un lot ajoute à une visite existante. Le calcul est commutatif : instants extrêmes,
/// comptes additionnés, sortie remplacée seulement si elle avance.
#[derive(Debug, Clone, Default)]
pub struct SessionDelta {
    pub last_at: Option<DateTime<Utc>>,
    pub pageviews: i32,
    pub actions: i32,
    pub events: i32,
    pub exit_path: Option<String>,
    pub exit_at: Option<DateTime<Utc>>,
}

impl SessionDelta {
    pub fn add(&mut self, ts: DateTime<Utc>, name: &str, path: &str) {
        self.last_at = Some(self.last_at.map_or(ts, |t| t.max(ts)));
        self.events += 1;
        self.actions += i32::from(is_action(name));
        if name == PAGEVIEW {
            self.pageviews += 1;
            if self.exit_at.is_none_or(|t| ts >= t) {
                self.exit_at = Some(ts);
                self.exit_path = Some(path.to_string());
            }
        }
    }
}

/// Lot préparé par le rédacteur (identité et visites déjà traitées dans la transaction).
#[derive(Debug, Default)]
pub struct PreparedBatch<'a> {
    pub events: Vec<EventRow<'a>>,
}

/// Moment où un lot devient durable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Durability {
    /// À la validation de la transaction du lot.
    WithCommit,
}

/// Moteur des événements. Un seul aujourd'hui ; ClickHouse s'ajoutera comme une variante.
#[derive(Debug, Clone, Copy, Default)]
pub enum EventStore {
    #[default]
    Postgres,
}

impl EventStore {
    /// Rend le lot durable dans la transaction du rédacteur.
    pub async fn persist(&self, tx: &Transaction<'_>, batch: &PreparedBatch<'_>) -> Result<Durability, AppError> {
        match self {
            Self::Postgres => {
                pg::write::insert_events(tx, &batch.events).await?;
                Ok(Durability::WithCommit)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Le contexte porte le mode sans bandeau : aucun filtre, effectifs arrondis, petits effectifs tus.
    #[test]
    fn the_query_context_carries_the_exempt_mode() {
        let scope = ProjectScope { id: 7, tz: chrono_tz::Europe::Paris };
        let (open, exempt) = (QueryContext::new(scope, false), QueryContext::new(scope, true));
        assert_eq!(exempt.id, 7, "le projet se lit à travers le contexte");
        assert!(!open.hides(0) && exempt.hides(4) && !exempt.hides(5));
        assert_eq!((open.rounded(7), exempt.rounded(7)), (7, 10));

        let query = |key: &str, value: &str| HashMap::from([(key.to_string(), value.to_string())]);
        assert!(exempt.filters(&query("from", "2026-12-01")).unwrap().is_empty());
        for (key, value) in [("browser", "Firefox"), ("device", "1"), ("page", "/tarifs"), ("lang", "")] {
            assert!(!open.filters(&query(key, value)).unwrap().is_empty(), "{key}");
            assert!(matches!(exempt.filters(&query(key, value)), Err(AppError::Closed(_))), "{key}");
        }
        assert!(matches!(exempt.filters(&query("device", "x")), Err(AppError::BadRequest(_))));
    }

    #[test]
    fn actions_and_system_names() {
        for name in [PAGEVIEW, OUTLINK, DOWNLOAD, "Ajout au panier", "download"] {
            assert!(is_action(name), "{name}");
        }
        for name in [MATOMO_GOAL, "$autocapture", "$pageleave", "$identify"] {
            assert!(!is_action(name), "{name}");
        }
        assert_eq!(bridge_name("outlink", Some(&json!({"target_host": "a.fr"}))), Some(OUTLINK));
        assert_eq!(bridge_name("download", Some(&json!({"target_host": "a.fr"}))), Some(DOWNLOAD));
        assert_eq!(bridge_name("download", Some(&json!({"version": "2"}))), None, "téléchargement d'application");
        assert_eq!(bridge_name("matomo_goal", Some(&json!({"goal_id": 3}))), Some(MATOMO_GOAL));
        assert_eq!(bridge_name("matomo_goal", None), None);
        assert_eq!(bridge_name("Acheter", Some(&json!({"target_host": "a.fr"}))), None);
        assert_eq!(legacy_name(OUTLINK), Some("outlink"));
        assert_eq!(legacy_name("outlink"), None);
        assert_eq!(legacy_name(PAGEVIEW), None);
        assert_eq!(
            action_sql("e.name"),
            "(e.name IN ('$pageview', '$outlink', '$download') OR left(e.name, 1) <> '$')"
        );
    }

    #[test]
    fn local_days_follow_the_project_timezone() {
        let paris: Tz = "Europe/Paris".parse().unwrap();
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        let range = DayRange::new(day("2026-11-12"), day("2026-11-12"), paris).unwrap();
        assert_eq!(range.start.to_rfc3339(), "2026-11-11T23:00:00+00:00");
        assert_eq!(range.end.to_rfc3339(), "2026-11-12T23:00:00+00:00");
        // Passage à l'heure d'été : la journée du 29 mars 2026 dure 23 heures.
        let spring = DayRange::new(day("2026-03-29"), day("2026-03-29"), paris).unwrap();
        assert_eq!((spring.end - spring.start).num_hours(), 23);
        // À Santiago, l'heure d'été commence à minuit : la journée commence à 1 h.
        let santiago: Tz = "America/Santiago".parse().unwrap();
        let start = day_start(day("2026-09-06"), santiago).unwrap();
        assert_eq!(start.with_timezone(&santiago).format("%H:%M").to_string(), "01:00");
    }

    #[test]
    fn deltas_are_commutative() {
        let t = |m: i64| "2026-11-02T10:00:00Z".parse::<DateTime<Utc>>().unwrap() + chrono::Duration::minutes(m);
        let mut a = SessionDelta::default();
        a.add(t(5), PAGEVIEW, "/b");
        a.add(t(1), PAGEVIEW, "/a");
        a.add(t(3), MATOMO_GOAL, "/a");
        a.add(t(4), "Achat", "/a");
        assert_eq!((a.pageviews, a.actions, a.events), (2, 3, 4));
        assert_eq!((a.exit_path.as_deref(), a.exit_at, a.last_at), (Some("/b"), Some(t(5)), Some(t(5))));
    }

    #[test]
    fn new_sessions_absorb_their_batch() {
        let t = |m: i64| "2026-11-02T10:00:00Z".parse::<DateTime<Utc>>().unwrap() + chrono::Duration::minutes(m);
        let mut s = NewSession {
            project_id: 1,
            anchor_at: t(0),
            id: 7,
            actor_id: 9,
            identified: false,
            started_at: t(0),
            last_at: t(0),
            pageviews: 0,
            actions: 0,
            events: 0,
            entry_host: "demo.test".into(),
            entry_path: "/".into(),
            exit_path: "/".into(),
            exit_at: None,
            channel: 0,
            referrer_host: None,
            utm_source: None,
            utm_medium: None,
            utm_campaign: None,
            device: 1,
            browser: "Firefox".into(),
            os: "Linux".into(),
            lang: None,
            screen_w: None,
            country: None,
            region: None,
            city: None,
        };
        let mut d = SessionDelta::default();
        d.add(t(0), "Ajout", "/");
        assert_eq!((d.exit_path.as_deref(), d.exit_at), (None, None), "un événement n'est pas une sortie");
        d.add(t(2), PAGEVIEW, "/fin");
        s.absorb(&d);
        assert_eq!((s.pageviews, s.actions, s.events, s.exit_path.as_str(), s.last_at), (1, 2, 2, "/fin", t(2)));
        assert_eq!(s.exit_at, Some(t(2)));
    }

    #[test]
    fn titles_join_the_properties() {
        assert_eq!(with_title(None, None), None);
        assert_eq!(with_title(Some(json!({"a": 1})), None), Some(json!({"a": 1})));
        assert_eq!(with_title(None, Some("Accueil".into())), Some(json!({"$title": "Accueil"})));
        assert_eq!(
            with_title(Some(json!({"a": 1, "title": "Article X"})), Some("Blog".into())),
            Some(json!({"a": 1, "title": "Article X", "$title": "Blog"})),
            "la propriété « title » du site n'est pas écrasée"
        );
    }

    /// Règle de l'architecture (§ 4.1) : aucune requête SQL sur `events` ou `sessions` hors de `src/store/`.
    /// L'expression s'applique au texte entier : une requête coupée après `FROM` est vue aussi.
    #[test]
    fn no_sql_on_events_outside_the_store() {
        let pattern =
            regex::Regex::new(r#"(?i)\b(FROM|JOIN|INTO|UPDATE|USING)\s+(ONLY\s+)?(public\.)?"?(events|sessions)\b"#)
                .unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut pending = vec![root.clone()];
        let mut offenders = Vec::new();
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if path != root.join("store") {
                        pending.push(path);
                    }
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for found in pattern.find_iter(&text) {
                        let line = text[..found.start()].matches('\n').count() + 1;
                        offenders.push(format!("{}:{line}", path.display()));
                    }
                }
            }
        }
        assert!(offenders.is_empty(), "SQL sur events ou sessions hors de src/store/ : {offenders:?}");
    }

    #[test]
    fn partition_ddl_only_in_the_partitions_store() {
        // Le rédacteur et les imports ne créent jamais de partition (architecture § 3.7) : tout
        // DDL de partition passe par `pg/partitions.rs`, que seules la tâche « partitions » et la
        // migration 0009 appellent.
        let pattern = regex::Regex::new(r"(?i)\b(ATTACH|DETACH)\s+PARTITION\b|\bPARTITION\s+OF\b").unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let allowed = root.join("store").join("pg").join("partitions.rs");
        let mut pending = vec![root];
        let mut offenders = Vec::new();
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && path != allowed {
                    let text = std::fs::read_to_string(&path).unwrap();
                    offenders.extend(pattern.find_iter(&text).map(|found| {
                        format!("{}:{}", path.display(), text[..found.start()].matches('\n').count() + 1)
                    }));
                }
            }
        }
        assert!(offenders.is_empty(), "DDL de partition hors de store/pg/partitions.rs : {offenders:?}");
        let users: Vec<&str> = ["ingest/writer.rs", "ingest/matomo_import.rs", "api/projects.rs"]
            .into_iter()
            .filter(|file| {
                let text =
                    std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file))
                        .unwrap();
                ["partitions::create", "partitions::attach", "partitions::ensure"].iter().any(|f| text.contains(f))
            })
            .collect();
        assert!(users.is_empty(), "le chemin d'écriture appelle le DDL de partition : {users:?}");
    }

    #[test]
    fn filters_are_typed() {
        let q: HashMap<String, String> = [("channel", "1"), ("referrer", ""), ("page", "/a"), ("autre", "x")]
            .map(|(k, v)| (k.into(), v.into()))
            .into();
        let f = Filters::parse(&q).unwrap();
        assert_eq!(f.int, vec![(IntDim::Channel, 1)]);
        assert_eq!(f.text, vec![(TextDim::Referrer, String::new())]);
        assert_eq!(f.page.as_deref(), Some("/a"));
        let bad: HashMap<String, String> = [("device".to_string(), "x".to_string())].into();
        assert!(Filters::parse(&bad).is_err());
    }
}
