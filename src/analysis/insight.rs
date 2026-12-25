//! Définition d'une analyse : ce que l'éditeur construit, ce que l'API reçoit et ce que la base garde.
//!
//! Trois règles la tiennent dans le temps :
//!
//! - **Un champ inconnu est refusé** : une option ne se perd jamais en silence. Une définition enregistrée par
//!   une version plus récente est donc illisible pour une plus ancienne, qui le dit au lieu de calculer autre
//!   chose.
//! - **Un champ absent garde pour toujours le sens du jour où il est apparu.** Un champ existant ne change
//!   jamais de sens.
//! - **Une série se désigne par sa lettre**, donnée une fois : en retirer une ne fait pas glisser les autres.
//!
//! Rien ici ne touche à la base : [`Query::checked`] borne et normalise, et `store::pg::trends` en fait du
//! SQL, où toute valeur est un paramètre lié.

use std::collections::{BTreeSet, HashSet};

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::cohort::{IN, OUT};
use super::formula::Formula;
use super::interval::Interval;
use super::paths::{Around, Paths};
use super::pattern;
use super::period::{Compare, Period};
use super::retention::Retention;
use super::steps::Funnel;

pub const MAX_SERIES: usize = 10;
pub const MAX_EVENTS: usize = 20;
pub const MAX_FORMULAS: usize = 5;
/// Conditions d'une définition, toutes séries réunies.
pub const MAX_CONDITIONS: usize = 30;
pub const MAX_VALUES: usize = 20;
pub const MAX_CRITERIA: usize = 3;
pub const MAX_LABELS: i64 = 50;
const MAX_BINS: u8 = 20;
const DEFAULT_LABELS: i64 = 10;
pub const MAX_NAME_CHARS: usize = 200;
const MAX_LABEL_CHARS: usize = 100;
pub const MAX_VALUE_CHARS: usize = 1000;
pub const MAX_PATH_CHARS: usize = 1024;
const MAX_UNIT_CHARS: usize = 12;
const MAX_TARGETS: usize = 5;

/// Analyse d'un site. `kind` dit laquelle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schema(as = InsightQuery)]
pub enum Query {
    Trends(Trends),
    Stickiness(Stickiness),
    Lifecycle(Lifecycle),
    Funnel(Funnel),
    Retention(Retention),
    Paths(Paths),
}

/// Tendances : des séries dans le temps, leur valeur sur la période, et des formules entre elles.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Trends {
    /// De 1 à 10 séries.
    pub series: Vec<Series>,
    /// Ce que l'analyse mesure de ses séries. Tout autre choix que `series` n'en prend qu'une, sans formule ni comparaison.
    #[serde(default, skip_serializing_if = "Shape::is_series")]
    pub shape: Shape,
    /// Absent : le pas qui donne une courbe lisible, d'après la longueur de la période.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<Interval>,
    /// Conditions communes à toutes les séries.
    #[serde(default, rename = "where", skip_serializing_if = "Where::is_empty")]
    pub conditions: Where,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breakdown: Option<Breakdown>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formulas: Vec<FormulaDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compare: Option<Compare>,
    #[serde(default)]
    pub period: Period,
    #[serde(default)]
    pub look: Look,
}

/// Ce qu'une tendance mesure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = TrendsShape)]
pub enum Shape {
    /// Une valeur par pas.
    #[default]
    Series,
    /// Une valeur par heure de chaque jour de la semaine, toute la période réunie : un nombre de fois, des visiteurs ou
    /// des visites, sans répartition.
    Hours,
    /// L'étendue des valeurs à chaque pas : la plus petite, le quart, la moitié, les trois quarts et la plus grande. Ce sont
    /// celles d'une propriété (`avg`), le nombre de fois par personne reconnue (`per_visitor`) ou par visite (`sessions`).
    Box,
    /// Combien d'événements, de personnes ou de visites par tranche de ces mêmes valeurs, sans répartition.
    Histogram,
}

impl Shape {
    fn is_series(&self) -> bool {
        *self == Self::Series
    }
}

/// Assiduité : combien de personnes reconnues ont fait un événement pendant 1, 2, 3… pas de la période.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Stickiness {
    pub series: Vec<Series>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<Interval>,
    #[serde(default, rename = "where", skip_serializing_if = "Where::is_empty")]
    pub conditions: Where,
    #[serde(default)]
    pub period: Period,
    #[serde(default)]
    pub look: Look,
}

/// Cycle de vie : à chaque pas, les personnes reconnues nouvelles, fidèles, revenues ou parties.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Lifecycle {
    /// Une seule série.
    pub series: Vec<Series>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<Interval>,
    #[serde(default, rename = "where", skip_serializing_if = "Where::is_empty")]
    pub conditions: Where,
    #[serde(default)]
    pub period: Period,
    #[serde(default)]
    pub look: Look,
}

/// Ce que compte une série : des événements, une page ou un objectif, et comment. Sans l'un des trois, elle
/// compte tout le site.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Series {
    /// Lettre de la série, `A` à `Z`, que citent les formules. Le serveur la donne si elle manque ; elle ne
    /// passe jamais à une autre série de la même analyse.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Noms d'événements, l'un ou l'autre. `$pageview` est une page vue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<Vec<String>>,
    /// Page, par son chemin exact, sans paramètre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// Objectif du site, par son identifiant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<i64>,
    #[serde(default)]
    pub math: Math,
    /// Propriété à calculer, pour `sum`, `avg`, `min`, `max`, `median` et les centiles. Les valeurs qui ne sont
    /// pas des nombres ne comptent pas. Seules les propriétés d'événement s'y prêtent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub property: Option<Property>,
    /// Type de groupe, par sa clé : compte alors des groupes de ce type au lieu de personnes, sur les seuls événements qui en
    /// ont un. Pour `visitors`, `per_visitor`, `active_7d` et `active_30d`, une assiduité ou un cycle de vie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Conditions propres à la série, toutes à remplir.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<Condition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Math {
    /// Nombre d'événements.
    #[default]
    Total,
    /// Visiteurs différents.
    Visitors,
    /// Visites où l'événement a eu lieu.
    Sessions,
    /// Personnes reconnues, actives dans les sept jours qui finissent chaque jour. Un visiteur anonyme change
    /// d'empreinte chaque jour : il compterait autant de fois qu'il est venu de jours.
    #[serde(rename = "active_7d")]
    Active7d,
    /// La même chose sur trente jours.
    #[serde(rename = "active_30d")]
    Active30d,
    /// Événements par visiteur.
    PerVisitor,
    /// Personnes reconnues qui le font pour la première fois de toujours, au pas de cette première fois. Les conditions de
    /// l'analyse se vérifient sur elle.
    FirstEver,
    Sum,
    Avg,
    Min,
    Max,
    Median,
    P75,
    P90,
    P95,
    P99,
}

/// Conditions communes, en groupes : `(a et b) ou (c)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Where {
    #[serde(default, rename = "match")]
    pub matching: Matching,
    #[serde(default)]
    pub groups: Vec<Group>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Group {
    #[serde(default, rename = "match")]
    pub matching: Matching,
    pub filters: Vec<Condition>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Matching {
    /// Toutes les conditions.
    #[default]
    All,
    /// Au moins une.
    Any,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub on: On,
    /// Nom de la propriété, ou trait de la page ou de la visite.
    pub key: String,
    pub op: Op,
    /// Toujours des textes, même pour un nombre ou une date.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
}

/// Où lire une propriété.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PropertySource)]
pub enum On {
    /// Propriété de l'événement.
    Event,
    /// Page où il a eu lieu : `path`, `host`, `title`.
    Page,
    /// Sa visite : `channel`, `referrer`, `utm_source`, `utm_medium`, `utm_campaign`, `device`, `browser`,
    /// `os`, `lang`, `country` (`FR`), `region` et `city` (`Pau, FR`), `entry`, `exit`.
    Session,
    /// Propriété de la personne.
    Person,
    /// Une cohorte du site, par son numéro : `in` si la personne en est, `out` sinon. Un visiteur anonyme n'est d'aucune.
    Cohort,
    /// Propriété du groupe de l'événement, d'un type donné : `entreprise:offre`. `entreprise:$key` est la clé du groupe,
    /// `entreprise:$name` son nom.
    Group,
}

/// Comparaison. `is` et `is_not` comparent à l'identique ; les autres ne regardent pas la casse. Une
/// comparaison négative retient aussi ce qui n'a pas la propriété.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    /// L'une des valeurs. Une valeur vide désigne « non renseigné ».
    Is,
    IsNot,
    Contains,
    NotContains,
    StartsWith,
    EndsWith,
    /// Expression régulière, sans référence arrière ni lettre échappée autre que `\\d`, `\\w`, `\\s`, leurs
    /// majuscules et `\\b`.
    Matches,
    NotMatches,
    Gt,
    Gte,
    Lt,
    Lte,
    /// Deux nombres, bornes comprises.
    Between,
    /// Avant ce jour, `AAAA-MM-JJ`.
    Before,
    After,
    Set,
    /// Absente, ou vide.
    NotSet,
}

/// Ventilation : une courbe par valeur des critères réunis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = InsightBreakdown)]
pub struct Breakdown {
    /// De 1 à 3 critères.
    pub by: Vec<Property>,
    /// Valeurs montrées (10 par défaut, 50 au plus) ; le reste est réuni.
    #[serde(default = "default_labels")]
    pub limit: i64,
    /// Range des nombres en tranches, de 2 à 20, à peu près autant remplies l'une que l'autre. Un seul critère, une
    /// propriété d'événement ou de personne. Une tranche s'écrit `10|20` : de 10 compris à 20 exclu ; `|10` est tout ce
    /// qui est en dessous, `20|` tout ce qui suit. Ce qui n'est pas un nombre compte comme non renseigné.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bins: Option<u8>,
}

fn default_labels() -> i64 {
    DEFAULT_LABELS
}

/// Une propriété, et où la lire.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Property {
    pub on: On,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FormulaDef {
    /// `F1` à `F9`. Le serveur la numérote si elle ne l'est pas.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// `A/B*100` : quatre opérations, des parenthèses et les lettres des séries.
    pub expr: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Affichage : sans effet sur le calcul.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Look {
    #[serde(default)]
    pub chart: Chart,
    #[serde(default)]
    pub format: Format,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// Texte devant ou derrière chaque nombre, douze caractères au plus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
    /// Seuils dessinés sur le graphique, cinq au plus.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<Target>,
    /// Ce que montre l'affichage en grand chiffre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figure: Option<Figure>,
    /// Moyenne glissante, en jours : 7 ou 28.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smooth: Option<u8>,
    /// Écrit les valeurs sur le graphique.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub values: bool,
    /// Au pas du jour, sans les samedis ni les dimanches. Les totaux les comptent toujours.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub weekdays: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Figure {
    /// Total de la période.
    Total,
    /// Moyenne par pas.
    Average,
    /// Valeur du dernier pas.
    Last,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Chart {
    #[default]
    Line,
    Area,
    Bars,
    Stacked,
    /// Somme depuis le début de la période.
    Cumulative,
    /// Un chiffre, en grand.
    Number,
    /// Totaux, une barre par série ou par valeur.
    Totals,
    Shares,
    /// Du premier au dernier pas entier de la période, une pente par courbe.
    Slope,
    /// Carte du monde, d'une tendance répartie par pays.
    Map,
    Table,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Number,
    /// Un nombre déjà sur 100.
    Percent,
    Euro,
    Seconds,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Target {
    #[serde(default)]
    pub label: String,
    pub value: f64,
}

impl Math {
    /// Calcul sur une propriété numérique de l'événement.
    pub fn on_property(self) -> bool {
        matches!(
            self,
            Self::Sum
                | Self::Avg
                | Self::Min
                | Self::Max
                | Self::Median
                | Self::P75
                | Self::P90
                | Self::P95
                | Self::P99
        )
    }

    /// Largeur d'une fenêtre glissante, en jours.
    pub fn window(self) -> Option<i64> {
        match self {
            Self::Active7d => Some(7),
            Self::Active30d => Some(30),
            _ => None,
        }
    }

    /// Un compte : zéro quand rien n'a eu lieu, là où une moyenne ou un extrême n'existe pas.
    pub fn counts(self) -> bool {
        matches!(
            self,
            Self::Total
                | Self::Visitors
                | Self::Sessions
                | Self::Active7d
                | Self::Active30d
                | Self::FirstEver
                | Self::Sum
        )
    }
}

impl Where {
    pub fn is_empty(&self) -> bool {
        self.groups.iter().all(|group| group.filters.is_empty())
    }
}

/// Traits d'une visite et d'une page qu'une condition ou une ventilation peut lire.
pub const SESSION_KEYS: [&str; 14] = [
    "channel",
    "referrer",
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "device",
    "browser",
    "os",
    "lang",
    "country",
    "region",
    "city",
    "entry",
    "exit",
];
pub const PAGE_KEYS: [&str; 3] = ["path", "host", "title"];

/// Traits qui disent où était le visiteur.
pub const PLACE_KEYS: [&str; 3] = ["country", "region", "city"];

/// Texte saisi : sans caractère de contrôle ni espace autour, None s'il ne reste rien.
fn tidy(text: &str) -> Option<String> {
    let text: String = text.trim().chars().filter(|c| !c.is_control()).collect();
    (!text.is_empty()).then_some(text)
}

pub(super) fn bounded(text: Option<&String>, max: usize) -> Option<String> {
    text.and_then(|text| tidy(text)).map(|text| text.chars().take(max).collect())
}

/// Vrai si une valeur lue là est un texte que le site a choisi : propriété d'une personne ou d'un événement, titre
/// d'une page. Elle peut nommer quelqu'un. Une cohorte et un groupe aussi : ils peuvent n'en réunir qu'un.
pub fn names_people(on: On, key: &str) -> bool {
    matches!(on, On::Event | On::Person | On::Cohort | On::Group) || (on == On::Page && key == "title")
}

impl Property {
    /// Numéro de la cohorte qu'elle désigne.
    pub fn cohort(&self) -> Option<i64> {
        cohort_of(self.on, &self.key)
    }

    /// Type du groupe dont elle est.
    pub fn group_kind(&self) -> Option<&str> {
        group_property(&self.key).filter(|_| self.on == On::Group).map(|(kind, _)| kind)
    }

    /// Trait d'une visite que son éditeur montre d'ordinaire, et qui ne nomme personne : il sort par un lien de
    /// partage sans autre accord.
    pub fn common(&self) -> bool {
        match self.on {
            On::Session => {
                matches!(self.key.as_str(), "channel" | "device" | "browser" | "os" | "lang" | "referrer" | "country")
            }
            On::Page => self.key == "host",
            On::Event | On::Person | On::Cohort | On::Group => false,
        }
    }

    /// Refuse un trait inconnu, ou un nom vide ou trop long.
    pub fn checked(self) -> Result<Self, String> {
        let key = self.key.as_str();
        let known = match self.on {
            On::Session => SESSION_KEYS.contains(&key),
            On::Page => PAGE_KEYS.contains(&key),
            On::Cohort => self.cohort().is_some(),
            // Le nom d'une propriété est celui que le site a envoyé : il se compare tel quel.
            On::Event | On::Person => name_fits(key),
            On::Group => group_property(key).is_some(),
        };
        if known {
            return Ok(self);
        }
        Err(format!("« {} » n'est pas une propriété connue.", key.chars().take(40).collect::<String>()))
    }
}

fn name_fits(name: &str) -> bool {
    !name.is_empty() && !name.contains('\0') && name.chars().count() <= MAX_NAME_CHARS
}

/// Vrai pour une clé possible de type de groupe.
pub(super) fn kind_fits(kind: &str) -> bool {
    name_fits(kind) && !kind.contains(':')
}

/// Type et propriété d'un groupe : « entreprise:offre ».
pub fn group_property(key: &str) -> Option<(&str, &str)> {
    let (kind, name) = key.split_once(':')?;
    (name_fits(kind) && name_fits(name)).then_some((kind, name))
}

/// Clé et nom d'un groupe, là où se lisent ses propriétés.
pub const GROUP_KEY: &str = "$key";
pub const GROUP_NAME: &str = "$name";

/// Numéro de la cohorte, écrit d'une seule façon.
fn cohort_of(on: On, key: &str) -> Option<i64> {
    let id = key.parse::<i64>().ok().filter(|id| on == On::Cohort && *id > 0)?;
    (id.to_string() == key).then_some(id)
}

/// Une propriété telle que l'écran la nomme.
fn spoken(on: On, key: &str) -> &str {
    match (on, key) {
        (On::Page, "path") => "Page",
        (On::Page, "host") => "Domaine",
        (On::Page, "title") => "Titre de la page",
        (On::Session, "channel") => "Canal",
        (On::Session, "referrer") => "Site référent",
        (On::Session, "utm_source") => "Source",
        (On::Session, "utm_medium") => "Support",
        (On::Session, "utm_campaign") => "Campagne",
        (On::Session, "device") => "Appareil",
        (On::Session, "browser") => "Navigateur",
        (On::Session, "os") => "Système",
        (On::Session, "lang") => "Langue",
        (On::Session, "country") => "Pays",
        (On::Session, "region") => "Région",
        (On::Session, "city") => "Ville",
        (On::Session, "entry") => "Page d'entrée",
        (On::Session, "exit") => "Page de sortie",
        (On::Cohort, _) => "Cohorte",
        (On::Group, key) => match group_property(key) {
            Some((kind, GROUP_KEY | GROUP_NAME)) => kind,
            Some((_, name)) => name,
            None => key,
        },
        _ => key,
    }
}

impl Op {
    /// Nombre de valeurs attendues.
    fn arity(self) -> std::ops::RangeInclusive<usize> {
        match self {
            Self::Set | Self::NotSet => 0..=0,
            Self::Is | Self::IsNot => 1..=MAX_VALUES,
            Self::Between => 2..=2,
            _ => 1..=1,
        }
    }
}

impl Condition {
    /// Numéro de la cohorte qu'elle demande.
    pub fn cohort(&self) -> Option<i64> {
        cohort_of(self.on, &self.key)
    }

    /// Type du groupe sur lequel elle porte.
    pub fn group_kind(&self) -> Option<&str> {
        group_property(&self.key).filter(|_| self.on == On::Group).map(|(kind, _)| kind)
    }

    pub(super) fn checked(self) -> Result<Self, String> {
        let Property { on, key } = Property { on: self.on, key: self.key }.checked()?;
        let named = |why: &str| format!("Condition sur « {} » : {why}.", spoken(on, &key));
        if !self.op.arity().contains(&self.values.len()) {
            return Err(named(match self.op {
                Op::Set | Op::NotSet => "aucune valeur n'est attendue",
                Op::Is | Op::IsNot => "de une à vingt valeurs sont attendues",
                Op::Between => "deux nombres sont attendus",
                _ => "une valeur est attendue",
            }));
        }
        if self.values.iter().any(|value| value.contains('\0') || value.chars().count() > MAX_VALUE_CHARS) {
            return Err(named("valeur trop longue ou illisible"));
        }
        let first = self.values.first().map(String::as_str).unwrap_or_default();
        match self.op {
            Op::Gt | Op::Gte | Op::Lt | Op::Lte | Op::Between
                if self.values.iter().any(|value| number(value).is_none()) =>
            {
                return Err(named("un nombre est attendu"));
            }
            Op::Before | Op::After if date(first).is_none() => {
                return Err(named("une date AAAA-MM-JJ est attendue"));
            }
            Op::Contains | Op::NotContains | Op::StartsWith | Op::EndsWith | Op::Matches | Op::NotMatches
                if first.is_empty() =>
            {
                return Err(named("la valeur est vide"));
            }
            Op::Matches | Op::NotMatches => {
                pattern::portable(first).map_err(named)?;
            }
            _ => {}
        }
        // Le canal et le type d'appareil sont des numéros.
        if matches!((on, key.as_str()), (On::Session, "channel" | "device")) {
            if !matches!(self.op, Op::Is | Op::IsNot) {
                return Err(named("choisissez dans la liste"));
            }
            if self.values.iter().any(|value| value.parse::<i16>().ok().map(|n| n.to_string()).as_ref() != Some(value))
            {
                return Err(named("valeur inconnue"));
            }
        }
        // Dedans ou dehors, écrit d'une seule façon.
        if on == On::Cohort {
            let inside = match (self.op, first) {
                (Op::Is, IN) | (Op::IsNot, OUT) => true,
                (Op::Is, OUT) | (Op::IsNot, IN) => false,
                _ => return Err(named("dites si la personne en est, ou n'en est pas")),
            };
            if self.values.len() > 1 {
                return Err(named("une valeur est attendue"));
            }
            return Ok(Self { on, key, op: Op::Is, values: vec![if inside { IN } else { OUT }.into()] });
        }
        // Un pays est un code de deux lettres, toujours en capitales.
        let country = (on, key.as_str()) == (On::Session, "country");
        if country {
            if !matches!(self.op, Op::Is | Op::IsNot | Op::Set | Op::NotSet) {
                return Err(named("choisissez dans la liste"));
            }
            let code = |value: &String| value.len() == 2 && value.bytes().all(|b| b.is_ascii_alphabetic());
            // Une valeur vide dit « non renseigné ».
            if !self.values.iter().all(|value| value.is_empty() || code(value)) {
                return Err(named("un code de deux lettres est attendu"));
            }
        }
        // Une date se compare comme un texte : elle s'écrit donc toujours de la même façon.
        let values = match self.op {
            _ if country => self.values.iter().map(|value| value.to_ascii_uppercase()).collect(),
            Op::Before | Op::After => date(first).into_iter().collect(),
            _ => self.values,
        };
        Ok(Self { on, key, op: self.op, values })
    }
}

/// Date saisie, réécrite avec tous ses zéros.
fn date(text: &str) -> Option<String> {
    let day = NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok()?;
    (1..=9999).contains(&day.year()).then(|| day.format("%Y-%m-%d").to_string())
}

/// Nombre saisi comme on l'écrit : virgule décimale, milliers séparés par une espace (simple, insécable ou fine).
pub fn number(text: &str) -> Option<f64> {
    let text: String = text.trim().chars().filter(|c| !matches!(c, ' ' | '\u{a0}' | '\u{202f}')).collect();
    text.replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite())
}

/// Ce que vise une série.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What<'a> {
    /// Tout le site.
    Everything,
    Events(&'a [String]),
    /// Une page, par son chemin exact.
    Page(&'a str),
    Goal(i64),
}

impl Series {
    pub fn what(&self) -> What<'_> {
        match (&self.events, &self.page, self.goal) {
            (Some(names), ..) => What::Events(names),
            (_, Some(path), _) => What::Page(path),
            (_, _, Some(id)) => What::Goal(id),
            _ => What::Everything,
        }
    }

    /// Vrai si ses valeurs s'additionnent, d'un pas à l'autre et d'une valeur ventilée à l'autre : c'est ce que
    /// font un cumul, des barres empilées ou des parts. Une même personne compte dans plusieurs pas, et une
    /// moyenne ne s'additionne pas du tout ; une visite n'a qu'un jour, et qu'une valeur de chacun de ses traits ; une
    /// première fois n'a lieu qu'une fois.
    pub fn adds(&self, by: &[Property]) -> bool {
        match self.math {
            Math::Total | Math::Sum | Math::FirstEver => true,
            Math::Sessions => by.iter().all(|one| matches!(one.on, On::Session | On::Person | On::Cohort)),
            _ => false,
        }
    }

    pub(super) fn checked(self) -> Result<Self, String> {
        let named = |why: &str| format!("Série {} : {why}.", self.id);
        if [self.events.is_some(), self.page.is_some(), self.goal.is_some()].iter().filter(|given| **given).count() > 1
        {
            return Err(named("choisissez des événements, une page ou un objectif, un seul des trois"));
        }
        if let Some(names) = &self.events {
            // Une liste vide est un réglage commencé, pas « tous les événements ».
            if names.is_empty() || names.len() > MAX_EVENTS {
                return Err(named("de un à vingt événements sont attendus"));
            }
            if names.iter().any(|name| name.is_empty() || name.contains('\0') || name.chars().count() > MAX_NAME_CHARS)
            {
                return Err(named("nom d'événement vide ou trop long"));
            }
        }
        if let Some(path) = &self.page
            && (!path.starts_with('/') || path.contains(['?', '#', '\0']) || path.chars().count() > MAX_PATH_CHARS)
        {
            return Err(named("une page se désigne par son chemin, qui commence par /, sans paramètre"));
        }
        if self.math.on_property() != self.property.is_some() {
            return Err(named(if self.math.on_property() {
                "choisissez la propriété à calculer"
            } else {
                "ce calcul ne porte pas sur une propriété"
            }));
        }
        if self.property.as_ref().is_some_and(|property| property.on != On::Event) {
            return Err(named("un calcul porte sur une propriété d'événement"));
        }
        if self.group.as_ref().is_some_and(|kind| !kind_fits(kind)) {
            return Err(named("type de groupe inconnu"));
        }
        let mut seen = HashSet::new();
        let events =
            self.events.map(|names| names.into_iter().filter(|name| seen.insert(name.clone())).collect::<Vec<_>>());
        let property = self.property.map(Property::checked).transpose()?;
        let filters = self.filters.into_iter().map(Condition::checked).collect::<Result<_, _>>()?;
        Ok(Self { events, property, filters, label: bounded(self.label.as_ref(), MAX_LABEL_CHARS), ..self })
    }

    pub(super) fn is_everything(&self) -> bool {
        self.what() == What::Everything
    }

    /// Refuse de compter des groupes là où ce ne sont pas des personnes qui se comptent.
    fn counted(self) -> Result<Self, String> {
        let people = matches!(self.math, Math::Visitors | Math::PerVisitor | Math::Active7d | Math::Active30d);
        if self.group.is_none() || people {
            return Ok(self);
        }
        Err(format!(
            "Série {} : des groupes se comptent à la place de visiteurs, en tout, actifs ou en moyenne.",
            self.id
        ))
    }

    /// Refuse un type de groupe sur une série seule, là où il se choisit pour toute l'analyse.
    pub(super) fn ungrouped(self) -> Result<Self, String> {
        if self.group.is_none() {
            return Ok(self);
        }
        Err(format!("Série {} : le type de groupe se choisit pour toute l'analyse.", self.id))
    }

    /// Une étape d'entonnoir : ce qu'on y fait, ou ce qu'on y fait pour la première fois de toujours.
    pub(super) fn step(self) -> Result<Self, String> {
        if self.math == Math::FirstEver { Ok(self) } else { self.plain() }
    }

    /// Refuse un calcul là où il n'a pas de sens : l'assiduité, le cycle de vie et un entonnoir comptent des personnes
    /// ou des visites.
    pub(super) fn plain(self) -> Result<Self, String> {
        if self.math == Math::Total && self.property.is_none() {
            return Ok(self);
        }
        Err(format!("Série {} : cette analyse compte des personnes ou des visites, sans autre calcul.", self.id))
    }
}

impl Breakdown {
    pub(super) fn checked(self) -> Result<Self, String> {
        if self.by.is_empty() || self.by.len() > MAX_CRITERIA {
            return Err(format!("De un à {MAX_CRITERIA} critères de répartition sont attendus."));
        }
        let by = self.by.into_iter().map(Property::checked).collect::<Result<Vec<_>, _>>()?;
        if by.iter().collect::<HashSet<_>>().len() < by.len() {
            return Err("Un critère de répartition est répété.".to_string());
        }
        let numbers = by.len() == 1 && matches!(by[0].on, On::Event | On::Person | On::Group);
        if self.bins.is_some_and(|bins| !(2..=MAX_BINS).contains(&bins) || !numbers) {
            return Err(format!(
                "Des tranches rangent les nombres d'une seule propriété, d'événement, de personne ou de groupe : de 2 à {MAX_BINS}."
            ));
        }
        // Toutes les tranches se montrent, avec ce qui n'est pas un nombre.
        let limit = self.bins.map_or(self.limit.clamp(1, MAX_LABELS), |bins| i64::from(bins) + 1);
        Ok(Self { by, limit, ..self })
    }
}

impl Where {
    pub(super) fn checked(self) -> Result<Self, String> {
        let groups = self
            .groups
            .into_iter()
            .filter(|group| !group.filters.is_empty())
            .map(|group| {
                let filters = group.filters.into_iter().map(Condition::checked).collect::<Result<_, String>>()?;
                Ok(Group { filters, ..group })
            })
            .collect::<Result<_, String>>()?;
        Ok(Self { groups, ..self })
    }
}

pub(super) fn targets_checked(targets: Vec<Target>) -> Result<Vec<Target>, String> {
    if targets.len() > MAX_TARGETS || targets.iter().any(|target| !target.value.is_finite()) {
        return Err(format!("{MAX_TARGETS} seuils au plus, chacun avec un nombre."));
    }
    let named = |one: Target| Target { label: bounded(Some(&one.label), MAX_LABEL_CHARS).unwrap_or_default(), ..one };
    Ok(targets.into_iter().map(named).collect())
}

impl Look {
    fn checked(self) -> Result<Self, String> {
        let targets = targets_checked(self.targets)?;
        if self.smooth.is_some_and(|days| !matches!(days, 7 | 28)) {
            return Err("Une courbe se lisse sur 7 ou 28 jours.".into());
        }
        Ok(Self {
            targets,
            decimals: self.decimals.map(|n| n.min(4)),
            prefix: bounded(self.prefix.as_ref(), MAX_UNIT_CHARS),
            suffix: bounded(self.suffix.as_ref(), MAX_UNIT_CHARS),
            ..self
        })
    }
}

/// Donne un nom à ce qui n'en a pas, et refuse un nom inconnu ou pris deux fois.
pub(super) fn named(ids: Vec<&mut String>, allowed: impl Iterator<Item = String>) -> Result<(), String> {
    let allowed: Vec<String> = allowed.collect();
    let mut taken: HashSet<String> = HashSet::new();
    for id in ids.iter().filter(|id| !id.is_empty()) {
        if !allowed.contains(id) || !taken.insert(id.to_string()) {
            return Err(format!("« {} » ne peut pas désigner une série.", id.chars().take(10).collect::<String>()));
        }
    }
    let mut free = allowed.into_iter().filter(|id| !taken.contains(id));
    for id in ids.into_iter().filter(|id| id.is_empty()) {
        *id = free.next().ok_or("Trop de séries.")?;
    }
    Ok(())
}

fn series_checked(mut series: Vec<Series>) -> Result<Vec<Series>, String> {
    if series.is_empty() || series.len() > MAX_SERIES {
        return Err(format!("De une à {MAX_SERIES} séries sont attendues."));
    }
    named(series.iter_mut().map(|one| &mut one.id).collect(), ('A'..='Z').map(String::from))?;
    series.into_iter().map(Series::checked).collect()
}

/// Refuse un calcul qui ne va pas à cet affichage.
fn shaped(shape: Shape, series: &mut Series) -> Result<(), String> {
    let spread = series.math.on_property() || matches!(series.math, Math::PerVisitor | Math::Sessions);
    match shape {
        Shape::Hours if !matches!(series.math, Math::Total | Math::Visitors | Math::Sessions) => {
            Err("L'activité par heure compte un nombre de fois, des visiteurs ou des visites.".into())
        }
        Shape::Box | Shape::Histogram if !spread => {
            Err("Choisissez ce qui s'étale : une propriété, le nombre de fois par personne ou par visite.".into())
        }
        Shape::Box | Shape::Histogram => {
            // Seule la propriété compte : garder le calcul ferait deux définitions d'un même résultat.
            if series.math.on_property() {
                series.math = Math::Avg;
            }
            Ok(())
        }
        Shape::Series | Shape::Hours => Ok(()),
    }
}

fn people_checked(series: Vec<Series>) -> Result<Vec<Series>, String> {
    series_checked(series)?.into_iter().map(Series::plain).collect()
}

/// Refuse des motifs qui, à eux tous, seraient trop longs à chercher.
pub fn patterns_fit<'a>(conditions: impl Iterator<Item = &'a Condition>) -> Result<(), String> {
    let patterns = conditions.filter(|one| matches!(one.op, Op::Matches | Op::NotMatches));
    let size = patterns.flat_map(|one| &one.values).map(|text| pattern::size(text)).fold(0, u64::saturating_add);
    if size > pattern::MAX_SIZE {
        return Err("Les motifs de cette analyse répètent trop de choses à eux tous. Simplifiez-en un.".into());
    }
    Ok(())
}

/// Lettres des séries, dans leur ordre.
pub fn letters(series: &[Series]) -> String {
    series.iter().map(|one| one.id.as_str()).collect()
}

impl Query {
    /// Borne et normalise une définition reçue. Le message d'erreur est destiné à l'utilisateur.
    pub fn checked(self) -> Result<Self, String> {
        // Avant de les lire une à une : une demande peut en porter mille.
        if self.conditions().count() > MAX_CONDITIONS {
            return Err(format!("{MAX_CONDITIONS} conditions au plus."));
        }
        // La lettre d'une série seule n'est écrite nulle part.
        let alone = self.series().len() == 1;
        self.bounded().map_err(|why| {
            match why.split_once(" : ").filter(|(name, _)| alone && name.starts_with("Série ")) {
                Some((_, why)) => {
                    let first = why.chars().next().into_iter().flat_map(char::to_uppercase);
                    first.chain(why.chars().skip(1)).collect()
                }
                None => why,
            }
        })
    }

    fn bounded(self) -> Result<Self, String> {
        let query = match self {
            Self::Trends(trends) => {
                let series = series_checked(trends.series)?;
                let series = series.into_iter().map(Series::counted).collect::<Result<Vec<_>, _>>()?;
                let mut formulas = trends.formulas;
                if formulas.len() > MAX_FORMULAS {
                    return Err(format!("{MAX_FORMULAS} formules au plus."));
                }
                named(formulas.iter_mut().map(|one| &mut one.id).collect(), (1..=9).map(|n| format!("F{n}")))?;
                let known = letters(&series);
                let formulas = formulas
                    .into_iter()
                    .map(|one| {
                        Formula::parse(&one.expr, &known)?;
                        let label = bounded(one.label.as_ref(), MAX_LABEL_CHARS);
                        Ok(FormulaDef { id: one.id, expr: one.expr.trim().to_string(), label })
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let breakdown = trends.breakdown.map(Breakdown::checked).transpose()?;
                let mut series = series;
                if trends.shape != Shape::Series {
                    if series.len() > 1 || !formulas.is_empty() || trends.compare.is_some() {
                        return Err("Cet affichage montre une seule série, sans formule ni comparaison.".into());
                    }
                    if breakdown.is_some() && trends.shape != Shape::Box {
                        return Err("Cet affichage ne se répartit pas.".into());
                    }
                    shaped(trends.shape, &mut series[0])?;
                }
                // Le pas n'y compte pas : le garder ferait deux définitions d'un même calcul.
                let interval = trends.interval.filter(|_| matches!(trends.shape, Shape::Series | Shape::Box));
                Self::Trends(Trends {
                    interval,
                    series,
                    formulas,
                    breakdown,
                    conditions: trends.conditions.checked()?,
                    period: trends.period.checked()?,
                    look: trends.look.checked()?,
                    ..trends
                })
            }
            Self::Stickiness(one) => Self::Stickiness(Stickiness {
                series: people_checked(one.series)?,
                conditions: one.conditions.checked()?,
                period: one.period.checked()?,
                look: one.look.checked()?,
                ..one
            }),
            Self::Lifecycle(one) => {
                if one.series.len() != 1 {
                    return Err("Un cycle de vie suit une seule série.".into());
                }
                Self::Lifecycle(Lifecycle {
                    series: people_checked(one.series)?,
                    conditions: one.conditions.checked()?,
                    period: one.period.checked()?,
                    look: one.look.checked()?,
                    ..one
                })
            }
            Self::Funnel(one) => Self::Funnel(one.checked()?),
            Self::Retention(one) => Self::Retention(one.checked()?),
            Self::Paths(one) => Self::Paths(one.checked()?),
        };
        patterns_fit(query.conditions())?;
        Ok(query)
    }

    /// Nom du type d'analyse, tel que l'écrivent l'API et la base.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Trends(_) => "trends",
            Self::Stickiness(_) => "stickiness",
            Self::Lifecycle(_) => "lifecycle",
            Self::Funnel(_) => "funnel",
            Self::Retention(_) => "retention",
            Self::Paths(_) => "paths",
        }
    }

    /// Ce que l'analyse dessine : ses séries, ou ses étapes. Pour savoir ce qu'elle lit, [`Self::counted`].
    pub fn series(&self) -> &[Series] {
        match self {
            Self::Trends(one) => &one.series,
            Self::Stickiness(one) => &one.series,
            Self::Lifecycle(one) => &one.series,
            Self::Funnel(one) => &one.series,
            Self::Retention(one) => &one.series,
            Self::Paths(one) => one.funnel.as_ref().map_or(&[], |around| &around.of.series),
        }
    }

    /// Tout ce que l'analyse lit : ses séries, puis ce que visent ses exclusions. Les droits, l'accord d'un lien de
    /// partage et la clé d'une réponse gardée en dépendent.
    pub fn counted(&self) -> impl Iterator<Item = &Series> {
        let exclude = self.funnel().map_or(&[][..], |funnel| &funnel.exclude);
        self.series().iter().chain(exclude.iter().map(|one| &one.what))
    }

    /// L'entonnoir dont elle suit les étapes.
    pub fn funnel(&self) -> Option<&Funnel> {
        match self {
            Self::Funnel(one) => Some(one),
            Self::Paths(one) => one.funnel.as_ref().map(|around| &*around.of),
            Self::Trends(_) | Self::Stickiness(_) | Self::Lifecycle(_) | Self::Retention(_) => None,
        }
    }

    /// Vrai si des visites ou des personnes en sortent pour ce qu'elles ont fait.
    pub fn excludes(&self) -> bool {
        self.counted().count() > self.series().len()
    }

    /// Conditions communes à toutes les séries.
    pub fn common(&self) -> &Where {
        match self {
            Self::Trends(one) => &one.conditions,
            Self::Stickiness(one) => &one.conditions,
            Self::Lifecycle(one) => &one.conditions,
            Self::Funnel(one) => &one.conditions,
            Self::Retention(one) => &one.conditions,
            Self::Paths(one) => one.funnel.as_ref().map_or(&one.conditions, |around| &around.of.conditions),
        }
    }

    pub fn period(&self) -> Period {
        match self {
            Self::Trends(one) => one.period,
            Self::Stickiness(one) => one.period,
            Self::Lifecycle(one) => one.period,
            Self::Funnel(one) => one.period,
            Self::Retention(one) => one.period,
            Self::Paths(one) => one.period,
        }
    }

    /// Pas demandé ; None : au choix du serveur.
    pub fn interval(&self) -> Option<Interval> {
        match self {
            Self::Trends(one) => one.interval,
            Self::Stickiness(one) => one.interval,
            Self::Lifecycle(one) => one.interval,
            Self::Funnel(one) => one.interval,
            Self::Retention(one) => one.interval,
            Self::Paths(_) => None,
        }
    }

    pub fn compare(&self) -> Option<Compare> {
        match self {
            Self::Trends(one) => one.compare,
            Self::Funnel(one) => one.compare,
            Self::Stickiness(_) | Self::Lifecycle(_) | Self::Retention(_) | Self::Paths(_) => None,
        }
    }

    /// Critères de répartition, et nombre de valeurs montrées.
    pub fn split(&self) -> (&[Property], i64) {
        let breakdown = match self {
            Self::Trends(one) => &one.breakdown,
            Self::Funnel(one) => &one.breakdown,
            Self::Retention(one) => &one.breakdown,
            Self::Stickiness(_) | Self::Lifecycle(_) | Self::Paths(_) => &None,
        };
        breakdown.as_ref().map_or((&[], 0), |breakdown| (&breakdown.by, breakdown.limit))
    }

    /// Vrai si elle se répartit par pays, région ou ville.
    pub fn shows_places(&self) -> bool {
        self.split().0.iter().any(|by| by.on == On::Session && PLACE_KEYS.contains(&by.key.as_str()))
    }

    /// Cohortes qu'elle lit, dans une condition ou dans sa répartition.
    pub fn cohorts(&self) -> BTreeSet<i64> {
        let split = self.split().0.iter().filter_map(Property::cohort);
        split.chain(self.conditions().filter_map(Condition::cohort)).collect()
    }

    /// Type de groupe que toute l'analyse suit à la place de personnes.
    pub fn followed(&self) -> Option<&str> {
        match self {
            Self::Funnel(one) => one.group.as_deref(),
            Self::Retention(one) => one.group.as_deref(),
            Self::Trends(_) | Self::Stickiness(_) | Self::Lifecycle(_) | Self::Paths(_) => None,
        }
    }

    /// Type de groupe que compte la série de ce rang à la place de personnes.
    pub fn unit(&self, rank: usize) -> Option<&str> {
        self.followed().or_else(|| self.series().get(rank)?.group.as_deref())
    }

    /// Types de groupes qu'elle lit ou qu'elle compte.
    pub fn group_kinds(&self) -> BTreeSet<&str> {
        let units = (0..self.series().len()).filter_map(|rank| self.unit(rank));
        let split = self.split().0.iter().filter_map(Property::group_kind);
        units.chain(split).chain(self.conditions().filter_map(Condition::group_kind)).collect()
    }

    /// Tranches demandées à la répartition.
    pub fn bins(&self) -> Option<u8> {
        match self {
            Self::Trends(one) => one.breakdown.as_ref()?.bins,
            Self::Funnel(one) => one.breakdown.as_ref()?.bins,
            Self::Retention(one) => one.breakdown.as_ref()?.bins,
            Self::Stickiness(_) | Self::Lifecycle(_) | Self::Paths(_) => None,
        }
    }

    pub fn formulas(&self) -> &[FormulaDef] {
        match self {
            Self::Trends(one) => &one.formulas,
            Self::Stickiness(_) | Self::Lifecycle(_) | Self::Funnel(_) | Self::Retention(_) | Self::Paths(_) => &[],
        }
    }

    /// Toutes les conditions, communes ou propres à une série.
    pub fn conditions(&self) -> impl Iterator<Item = &Condition> {
        let common = self.common().groups.iter().flat_map(|group| &group.filters);
        common.chain(self.counted().flat_map(|series| &series.filters))
    }

    /// Vrai si l'analyse lit ou cite une valeur que le site a choisie ([`names_people`]), dans un libellé, une
    /// condition ou un maximum : la voir demande le droit de voir les personnes, que les jetons `read` n'ont pas.
    pub fn reads_people(&self) -> bool {
        self.split().0.iter().any(|one| names_people(one.on, &one.key))
            || self.counted().any(|series| series.property.is_some())
            || self.conditions().any(|one| names_people(one.on, &one.key))
    }

    /// Vrai si l'analyse ne peut sortir par un lien de partage qu'avec l'accord d'un administrateur : elle lit ce qui
    /// peut nommer quelqu'un, montre des pages dont elle donne l'adresse, compte des groupes, ou se répartit par une valeur que le site
    /// n'a pas choisi de montrer (page, campagne).
    pub fn sensitive(&self) -> bool {
        self.reads_people()
            || matches!(self, Self::Paths(_))
            || self.counted().any(|one| one.page.is_some())
            || self.split().0.iter().any(|one| !one.common())
            || !self.group_kinds().is_empty()
    }

    /// Vrai si des pages ou des événements y sont passés sous silence.
    pub fn skips(&self) -> bool {
        matches!(self, Self::Paths(one) if !one.exclude.is_empty())
    }

    /// Séries qui portent des conditions à elles.
    pub fn partial(&self) -> Vec<String> {
        self.series().iter().filter(|one| !one.filters.is_empty()).map(|one| one.id.clone()).collect()
    }

    /// La définition telle qu'elle sort par un lien : de quoi nommer et dessiner ses courbes, sans aucune de ses
    /// conditions. Chaque champ y est cité : un nouveau ne sort pas sans qu'on en décide ici.
    pub fn disclosed(self) -> Self {
        let bare = |series: Vec<Series>| {
            let bare = |one: Series| {
                let Series { id, events, page, goal, math, property, group, filters: _, label } = one;
                Series { id, events, page, goal, math, property, group, filters: Vec::new(), label }
            };
            series.into_iter().map(bare).collect()
        };
        let open = Where::default;
        let funnel = |one: Funnel| {
            let Funnel {
                series,
                across,
                group,
                order,
                window,
                exclude: _,
                conditions: _,
                breakdown,
                attribution,
                at,
                timing,
                interval,
                compare,
                period,
                look,
            } = one;
            Funnel {
                series: bare(series),
                across,
                group,
                order,
                window,
                exclude: Vec::new(),
                conditions: open(),
                breakdown,
                attribution,
                at,
                timing,
                interval,
                compare,
                period,
                look,
            }
        };
        match self {
            Self::Trends(Trends {
                series,
                shape,
                interval,
                conditions: _,
                breakdown,
                formulas,
                compare,
                period,
                look,
            }) => Self::Trends(Trends {
                series: bare(series),
                shape,
                interval,
                conditions: open(),
                breakdown,
                formulas,
                compare,
                period,
                look,
            }),
            Self::Stickiness(Stickiness { series, interval, conditions: _, period, look }) => {
                Self::Stickiness(Stickiness { series: bare(series), interval, conditions: open(), period, look })
            }
            Self::Lifecycle(Lifecycle { series, interval, conditions: _, period, look }) => {
                Self::Lifecycle(Lifecycle { series: bare(series), interval, conditions: open(), period, look })
            }
            Self::Funnel(one) => Self::Funnel(funnel(one)),
            Self::Retention(Retention {
                series,
                start,
                group,
                cumulative,
                against,
                average,
                interval,
                steps,
                conditions: _,
                breakdown,
                period,
                look,
            }) => Self::Retention(Retention {
                series: bare(series),
                start,
                group,
                cumulative,
                against,
                average,
                interval,
                steps,
                conditions: open(),
                breakdown,
                period,
                look,
            }),
            Self::Paths(Paths {
                through,
                start,
                end,
                exclude: _,
                groups,
                depth,
                nodes,
                funnel: around,
                conditions: _,
                period,
                look,
            }) => Self::Paths(Paths {
                through,
                start,
                end,
                exclude: Vec::new(),
                groups,
                depth,
                nodes,
                funnel: around.map(|Around { of, step, side }| Around { of: Box::new(funnel(*of)), step, side }),
                conditions: open(),
                period,
                look,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::analysis::period::Preset;

    fn checked(value: Value) -> Result<Query, String> {
        serde_json::from_value::<Query>(value).map_err(|e| e.to_string())?.checked()
    }

    fn refused(value: Value) -> String {
        checked(value.clone()).err().unwrap_or_else(|| panic!("acceptée : {value}"))
    }

    fn one(series: Value) -> Value {
        json!({"kind": "trends", "series": [series]})
    }

    fn filtered(condition: Value) -> Value {
        one(json!({"filters": [condition]}))
    }

    /// L'exemple de la documentation (`docs/analyses.md`) est accepté tel quel, et se relit à l'identique.
    #[test]
    fn a_full_definition_reads_back_what_it_wrote() {
        let full = json!({
            "kind": "trends",
            "series": [
                {"id": "A", "events": ["Commande", "Abonnement"], "math": "sum",
                 "property": {"on": "event", "key": "montant"}, "label": "Ventes",
                 "filters": [{"on": "event", "key": "plan", "op": "is_not", "values": ["essai", ""]}]},
                {"id": "C", "goal": 12, "math": "visitors"},
                {"id": "D", "page": "/contact", "math": "sessions"}
            ],
            "interval": "week",
            "where": {"match": "any", "groups": [
                {"match": "all", "filters": [
                    {"on": "session", "key": "device", "op": "is", "values": ["2"]},
                    {"on": "page", "key": "path", "op": "starts_with", "values": ["/blog/"]}
                ]},
                {"match": "all", "filters": [{"on": "person", "key": "plan", "op": "set"}]}
            ]},
            "breakdown": {"by": [{"on": "session", "key": "utm_campaign"}], "limit": 5},
            "formulas": [{"id": "F1", "expr": "C/D*100", "label": "Conversion"}],
            "compare": "previous",
            "period": {"from": "2026-01-01", "to": "2026-03-31"},
            "look": {"chart": "bars", "format": "euro", "decimals": 2, "suffix": "HT",
                     "targets": [{"label": "Objectif", "value": 5000.0}], "figure": "average", "smooth": 7, "values": true}
        });
        let query = checked(full.clone()).unwrap();
        assert_eq!(serde_json::to_value(&query).unwrap(), full);
        assert_eq!((query.kind(), query.reads_people()), ("trends", true));
        assert_eq!(query.clone().checked().unwrap(), query, "une définition vérifiée ne change plus");
    }

    #[test]
    fn a_short_definition_has_defaults() {
        let query = checked(json!({"kind": "trends", "series": [{}]})).unwrap();
        let expected = json!({"kind": "trends", "series": [{"id": "A", "math": "total"}], "period": "30d",
                              "look": {"chart": "line", "format": "number"}});
        assert_eq!(serde_json::to_value(&query).unwrap(), expected);
        assert_eq!((query.series()[0].what(), query.interval()), (What::Everything, None));
        assert_eq!(query.period(), Period::Named(Preset::Days30));
        let cycle =
            checked(json!({"kind": "lifecycle", "series": [{"events": ["$pageview"]}], "interval": "month"})).unwrap();
        assert_eq!((cycle.series()[0].id.as_str(), cycle.interval()), ("A", Some(Interval::Month)));
    }

    #[test]
    fn an_unknown_field_is_refused_at_every_level() {
        let look = |look: Value| json!({"kind": "trends", "series": [{}], "look": look});
        for bad in [
            json!({"kind": "trends", "series": [{}], "bidule": 1}),
            json!({"kind": "stickiness", "series": [{}], "breakdown": {"by": []}}),
            json!({"kind": "lifecycle", "series": [{}], "compare": "previous"}),
            one(json!({"bidule": 1})),
            one(json!({"property": {"on": "event", "key": "a", "bidule": 1}, "math": "sum"})),
            filtered(json!({"on": "event", "key": "a", "op": "set", "bidule": 1})),
            json!({"kind": "trends", "series": [{}], "where": {"bidule": []}}),
            json!({"kind": "trends", "series": [{}], "where": {"groups": [{"filters": [], "bidule": 1}]}}),
            json!({"kind": "trends", "series": [{}], "period": {"from": "2026-01-01", "to": "2026-01-02", "bidule": 1}}),
            look(json!({"bidule": 1})),
            look(json!({"targets": [{"value": 1, "bidule": 1}]})),
            json!({"kind": "bidule", "series": [{}]}),
            json!({"series": [{}]}),
        ] {
            assert!(checked(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn letters_stay_with_their_series() {
        let ids =
            |series: Value| checked(json!({"kind": "trends", "series": series})).map(|query| letters(query.series()));
        assert_eq!(ids(json!([{}, {}, {}])).unwrap(), "ABC");
        assert_eq!(ids(json!([{"id": "A"}, {"id": "C"}, {}])).unwrap(), "ACB", "la première lettre libre");
        assert!(ids(json!([{"id": "A"}, {"id": "A"}])).is_err());
        assert!(ids(json!([{"id": "AB"}])).is_err() && ids(json!([{"id": "a"}])).is_err());
        assert!(ids(json!([])).is_err() && ids(json!(vec![json!({}); 11])).is_err());
        // Retirer B ne change pas ce que dit C.
        let formula = |expr: &str| {
            checked(json!({"kind": "trends", "series": [{"id": "A"}, {"id": "C"}], "formulas": [{"expr": expr}]}))
        };
        assert_eq!(formula(" A/C ").unwrap().formulas()[0].expr, "A/C");
        assert_eq!(formula("A/C").unwrap().formulas()[0].id, "F1");
        assert!(formula("A/B").unwrap_err().contains("la série B n'existe pas"));
    }

    #[test]
    fn a_series_counts_one_thing() {
        assert!(refused(one(json!({"events": []}))).contains("De un à vingt événements"), "un réglage commencé");
        assert!(refused(one(json!({"events": [""]}))).contains("vide"));
        assert!(refused(one(json!({"events": ["a"], "goal": 1}))).contains("un seul des trois"));
        assert!(refused(one(json!({"page": "/a", "goal": 1}))).contains("un seul des trois"));
        assert!(refused(one(json!({"page": "contact"}))).contains("commence par /"));
        assert!(refused(one(json!({"page": "/contact?a=1"}))).contains("sans paramètre"));
        assert_eq!(refused(one(json!({"math": "sum"}))), "Choisissez la propriété à calculer.");
        let two = refused(json!({"kind": "trends", "series": [{}, {"math": "sum"}]}));
        assert_eq!(two, "Série B : choisissez la propriété à calculer.");
        assert!(refused(one(json!({"property": {"on": "event", "key": "a"}}))).contains("ne porte pas"));
        assert!(refused(one(json!({"math": "avg", "property": {"on": "person", "key": "a"}}))).contains("d'événement"));
        let twice = checked(one(json!({"events": ["a", "b", "a"]}))).unwrap();
        assert_eq!(twice.series()[0].what(), What::Events(&["a".to_string(), "b".to_string()]));
        for kind in ["stickiness", "lifecycle"] {
            let series = json!([{"math": "visitors"}]);
            assert!(refused(json!({"kind": kind, "series": series})).contains("compte des personnes"), "{kind}");
        }
        assert!(refused(json!({"kind": "lifecycle", "series": [{}, {}]})).contains("une seule série"));
    }

    #[test]
    fn only_some_values_add_up() {
        let by = |on, key: &str| Property { on, key: key.into() };
        let adds = |math, by: &[Property]| Series { math, ..Series::default() }.adds(by);
        assert!(adds(Math::Total, &[by(On::Page, "path")]) && adds(Math::Sum, &[]));
        assert!(adds(Math::Sessions, &[]) && adds(Math::Sessions, &[by(On::Session, "device")]));
        assert!(!adds(Math::Sessions, &[by(On::Page, "path")]), "une visite lit plusieurs pages");
        assert!(
            ![Math::Visitors, Math::Active7d, Math::PerVisitor, Math::Avg, Math::P95].iter().any(|m| adds(*m, &[]))
        );
    }

    #[test]
    fn conditions_are_checked() {
        let cond = |on: &str, key: &str, op: &str, values: Value| {
            filtered(json!({"on": on, "key": key, "op": op, "values": values}))
        };
        let read = |value: Value| checked(value).unwrap().conditions().next().unwrap().clone();
        assert_eq!(
            read(cond("event", "né le", "before", json!(["2026-3-1"]))).values,
            ["2026-03-01"],
            "tous ses zéros"
        );
        assert_eq!(read(cond("event", "prix", "between", json!(["1,5", "20"]))).values, ["1,5", "20"]);
        assert_eq!(read(cond("session", "country", "is", json!(["fr", "BE"]))).values, ["FR", "BE"]);
        assert_eq!(read(cond("session", "country", "is_not", json!(["fr", ""]))).values, ["FR", ""]);
        assert_eq!(read(cond("session", "city", "contains", json!(["Saint-"]))).values, ["Saint-"]);
        for (bad, why) in [
            (cond("event", "", "set", json!([])), "propriété connue"),
            (cond("session", "continent", "set", json!([])), "propriété connue"),
            (cond("page", "query", "set", json!([])), "propriété connue"),
            (cond("event", "a", "is", json!([])), "de une à vingt valeurs"),
            (cond("event", "a", "set", json!(["x"])), "aucune valeur"),
            (cond("event", "a", "contains", json!(["x", "y"])), "une valeur est attendue"),
            (cond("event", "a", "contains", json!([""])), "la valeur est vide"),
            (cond("event", "a", "gt", json!(["beaucoup"])), "un nombre est attendu"),
            (cond("event", "a", "between", json!(["1"])), "deux nombres"),
            (cond("event", "a", "after", json!(["2026-02-30"])), "une date"),
            (cond("event", "a", "matches", json!(["("])), "« a » : ce motif est incomplet"),
            (cond("page", "path", "matches", json!(["((x?){100}){16}"])), "« Page » : ce motif répète trop"),
            (cond("session", "device", "contains", json!(["1"])), "choisissez dans la liste"),
            (cond("session", "channel", "is", json!(["direct"])), "valeur inconnue"),
            (cond("session", "device", "is", json!(["01"])), "valeur inconnue"),
            (cond("session", "country", "contains", json!(["F"])), "choisissez dans la liste"),
            (cond("session", "country", "is", json!(["France"])), "un code de deux lettres"),
        ] {
            let said = refused(bad.clone());
            assert!(said.contains(why), "{bad} : {said}");
        }
        for typed in ["1200,5", " 1 200,5", "1\u{202f}200,5", "1\u{a0}200.5"] {
            assert_eq!(number(typed), Some(1200.5), "{typed}");
        }
        // Chacun se lit sans peine ; tous ensemble prendraient trop de place dans la base.
        let search = |count| {
            vec![json!({"on": "page", "key": "title", "op": "matches", "values": [".{0,200}devis.{0,200}"]}); count]
        };
        assert!(checked(one(json!({"filters": search(1)}))).is_ok());
        assert!(refused(one(json!({"filters": search(3)}))).contains("à eux tous"));
        // Comptées d'abord : la première est illisible, ce n'est pas elle qui est citée.
        let many: Vec<Value> = vec![json!({"on": "event", "key": "a", "op": "matches"}); MAX_CONDITIONS + 1];
        assert!(refused(one(json!({"filters": many}))).contains("conditions au plus"));
    }

    #[test]
    fn a_period_is_bounded() {
        let days = |from: &str, to: &str| {
            checked(json!({"kind": "trends", "series": [{}], "period": {"from": from, "to": to}}))
        };
        assert!(days("2026-01-01", "2026-01-01").is_ok() && days("2024-01-01", "2026-12-31").is_ok());
        assert!(days("2026-01-02", "2026-01-01").is_err() && days("2020-01-01", "2026-01-01").is_err());
        assert!(days("0001-01-01", "0001-01-02").is_err());
    }

    #[test]
    fn what_the_site_chose_may_name_someone() {
        let reads = |value: Value| checked(value).unwrap().reads_people();
        let split = |on: &str, key: &str| {
            reads(json!({"kind": "trends", "series": [{}], "breakdown": {"by": [{"on": on, "key": key}]}}))
        };
        assert!(!reads(one(json!({"events": ["Commande"], "math": "visitors"}))));
        assert!(split("event", "plan") && split("person", "plan") && split("page", "title"));
        assert!(!split("page", "path") && !split("session", "utm_campaign"));
        assert!(reads(filtered(json!({"on": "event", "key": "email", "op": "is", "values": ["a@b.test"]}))));
        assert!(reads(one(json!({"math": "max", "property": {"on": "event", "key": "salaire"}}))));
    }
}
