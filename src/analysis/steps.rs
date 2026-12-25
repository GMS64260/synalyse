//! Définition d'un entonnoir : ses étapes, qui les franchit, dans quel ordre et en combien de temps. Le calcul est
//! dans [`super::journey`].

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::insight::{Breakdown, Math, Series, Target, Where, kind_fits, named, targets_checked};
use super::interval::Interval;
use super::journey::{MAX_ANY_STEPS, MAX_STEPS, Rules};
use super::period::{Compare, Period};

pub const MIN_STEPS: usize = 2;
const MAX_EXCLUDE: usize = 5;
const MAX_WINDOW_DAYS: i64 = 90;
const DEFAULT_WINDOW: Window = Window { n: 14, unit: Unit::Day };

/// Entonnoir : combien de visites, ou de personnes, franchissent une suite d'étapes, et où elles s'arrêtent.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = InsightFunnel)]
pub struct Funnel {
    /// Étapes, dans l'ordre : de 2 à 12, ou à 8 quand l'ordre ne compte pas. `property` n'y a pas de sens, et `math` ne
    /// peut y être que `first_ever` : l'étape demande alors de le faire pour la première fois de toujours, et seules les
    /// personnes reconnues la franchissent.
    pub series: Vec<Series>,
    #[serde(default)]
    pub across: Across,
    /// Type de groupe, par sa clé : suit alors des groupes de ce type au lieu de personnes (`across` : `visitor`), sur les seuls événements qui
    /// en ont un.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub order: Order,
    /// Délai pour aller au bout, après la première étape ; 90 jours au plus. Absent : quatorze jours pour des
    /// personnes, la visite entière pour des visites.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<Window>,
    /// Ce qui fait sortir de l'entonnoir, cinq au plus. Refusé dans un ordre strict ou sans ordre.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<Exclusion>,
    /// Conditions sur la visite où l'on entre. Une condition de page ou d'événement est remplie dès qu'un de ses
    /// événements la remplit ; négative, si aucun ne la contredit.
    #[serde(default, rename = "where", skip_serializing_if = "Where::is_empty")]
    pub conditions: Where,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breakdown: Option<Breakdown>,
    /// Étape dont vient la valeur d'une répartition.
    #[serde(default, skip_serializing_if = "Attribution::is_first")]
    pub attribution: Attribution,
    /// Lettre de cette étape, pour `step`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Étapes entre lesquelles se mesurent les durées ; absent : de la première à la dernière.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<Timing>,
    /// Pas de l'évolution, d'un jour au moins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<Interval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compare: Option<Compare>,
    #[serde(default)]
    pub period: Period,
    #[serde(default)]
    pub look: FunnelLook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = FunnelAcross)]
pub enum Across {
    /// Toutes les étapes dans une même visite.
    #[default]
    Visit,
    /// D'une visite à l'autre, pour les personnes reconnues seulement : un anonyme change d'empreinte chaque jour.
    Visitor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = FunnelOrder)]
pub enum Order {
    /// Dans l'ordre ; autre chose peut avoir lieu entre deux étapes.
    #[default]
    Loose,
    /// Chaque étape est l'action qui suit la précédente.
    Strict,
    /// Dans n'importe quel ordre.
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = FunnelWindow)]
pub struct Window {
    pub n: u32,
    pub unit: Unit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = FunnelWindowUnit)]
pub enum Unit {
    Minute,
    Hour,
    Day,
}

/// Fait sortir de l'entonnoir qui fait `what` entre deux étapes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = FunnelExclusion)]
pub struct Exclusion {
    pub what: Series,
    /// Lettres de deux étapes ; absentes : la première et la dernière. Si la seconde n'est pas atteinte, jusqu'à la
    /// fin du délai.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub after: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub before: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = FunnelAttribution)]
pub enum Attribution {
    /// La première étape où elle est renseignée.
    #[default]
    First,
    /// La dernière.
    Last,
    /// La même du début à la fin : une étape d'une autre valeur ne compte pas.
    Every,
    /// L'étape `at`. Qui ne l'atteint pas n'a pas de valeur.
    Step,
}

impl Attribution {
    fn is_first(&self) -> bool {
        *self == Self::First
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = FunnelTiming)]
pub struct Timing {
    pub from: String,
    pub to: String,
}

/// Affichage : sans effet sur le calcul.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FunnelLook {
    #[serde(default)]
    pub chart: FunnelChart,
    /// Seuils dessinés sur l'évolution, en pour cent ; cinq au plus.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<Target>,
    /// Écrit les valeurs sur l'évolution.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub values: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FunnelChart {
    /// Une barre par étape.
    #[default]
    Steps,
    /// Durées entre deux étapes.
    Durations,
    /// Taux d'aboutissement dans le temps.
    Line,
    /// Taux d'aboutissement, en grand.
    Number,
    Table,
}

impl Window {
    pub fn millis(self) -> i64 {
        let unit = match self.unit {
            Unit::Minute => 60_000,
            Unit::Hour => 3_600_000,
            Unit::Day => 86_400_000,
        };
        i64::from(self.n) * unit
    }
}

/// Refuse un délai nul ou trop long.
pub(super) fn window_fits(window: Window) -> Result<(), String> {
    if (1..=MAX_WINDOW_DAYS * 86_400_000).contains(&window.millis()) {
        return Ok(());
    }
    Err(format!("Un délai va d'une minute à {MAX_WINDOW_DAYS} jours."))
}

/// Étapes et exclusions portent leur nom à l'écran : une étape a un numéro, une exclusion non.
pub(super) fn renamed(why: String, name: &str) -> String {
    match why.split_once(" : ") {
        Some((_, why)) => format!("{name} : {why}"),
        None => why,
    }
}

impl Funnel {
    /// Borne et normalise. Le message d'erreur est destiné à l'utilisateur.
    pub(super) fn checked(self) -> Result<Self, String> {
        let most = if self.order == Order::Any { MAX_ANY_STEPS } else { MAX_STEPS };
        if self.series.len() < MIN_STEPS {
            return Err("Un entonnoir compte au moins deux étapes.".into());
        }
        if self.series.len() > most {
            return Err(match self.order {
                Order::Any => format!("Sans ordre, un entonnoir compte au plus {most} étapes."),
                _ => format!("Un entonnoir compte au plus {most} étapes."),
            });
        }
        let mut series = self.series;
        named(series.iter_mut().map(|one| &mut one.id).collect(), ('A'..='Z').map(String::from))?;
        let step = |(rank, one): (usize, Series)| {
            let name = format!("Étape {}", rank + 1);
            one.checked().and_then(Series::ungrouped).and_then(Series::step).map_err(|why| renamed(why, &name))
        };
        let series = series.into_iter().enumerate().map(step).collect::<Result<Vec<_>, _>>()?;
        let rank = |letter: &str| series.iter().position(|one| one.id == letter);
        // Deux étapes, la première avant la seconde.
        let ordered = |from: &str, to: &str| matches!((rank(from), rank(to)), (Some(from), Some(to)) if from < to);

        if let Some(kind) = &self.group {
            if !kind_fits(kind) || self.across == Across::Visit {
                return Err("Un entonnoir suit des groupes d'une visite à l'autre : choisissez leur type.".into());
            }
            if series.iter().any(|one| one.math == Math::FirstEver) {
                return Err("La première fois de toujours est celle d'une personne, pas d'un groupe.".into());
            }
        }

        let window = match (self.window, self.across) {
            (Some(window), _) => window_fits(window).map(|()| Some(window))?,
            (None, Across::Visitor) => Some(DEFAULT_WINDOW),
            (None, Across::Visit) => None,
        };
        if !self.exclude.is_empty() && self.order != Order::Loose {
            return Err("Une exclusion demande des étapes dans l'ordre, avec autre chose permis entre elles.".into());
        }
        if self.exclude.len() > MAX_EXCLUDE {
            return Err(format!("{MAX_EXCLUDE} exclusions au plus."));
        }
        let (first, last) = (&series[0].id, &series[series.len() - 1].id);
        let or = |given: String, usual: &String| if given.is_empty() { usual.clone() } else { given };
        let exclude = (self.exclude.into_iter())
            .map(|Exclusion { what, after, before }| {
                let (after, before) = (or(after, first), or(before, last));
                if !ordered(&after, &before) {
                    return Err("Une exclusion va d'une étape à une étape suivante.".to_string());
                }
                let what = Series { id: String::new(), ..what };
                if what.is_everything() {
                    return Err("Exclusion : choisissez un événement, une page ou un objectif.".to_string());
                }
                let what = what.checked().and_then(Series::ungrouped).and_then(Series::plain);
                let what = what.map_err(|why| renamed(why, "Exclusion"))?;
                Ok(Exclusion { what, after, before })
            })
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(Timing { from, to }) = &self.timing {
            if self.order == Order::Any {
                return Err("Sans ordre, les durées vont de la première étape faite à la dernière.".into());
            }
            if !ordered(from, to) {
                return Err("Une durée va d'une étape à une étape suivante.".into());
            }
        }
        let breakdown = self.breakdown.map(Breakdown::checked).transpose()?;
        // Sans répartition, ce réglage ne dit rien : le garder ferait deux définitions d'un même calcul.
        let (attribution, at) = match (&breakdown, self.attribution) {
            (Some(_), Attribution::Step) if self.order == Order::Any => {
                return Err("Sans ordre, une valeur ne peut pas venir d'une étape précise.".into());
            }
            (Some(_), Attribution::Step) => match self.at.filter(|at| rank(at).is_some()) {
                Some(at) => (Attribution::Step, Some(at)),
                None => return Err("Choisissez l'étape dont vient la valeur.".into()),
            },
            (Some(_), other) => (other, None),
            (None, _) => (Attribution::First, None),
        };
        Ok(Self {
            window,
            exclude,
            breakdown,
            attribution,
            at,
            conditions: self.conditions.checked()?,
            period: self.period.checked()?,
            look: FunnelLook { targets: targets_checked(self.look.targets)?, ..self.look },
            series,
            ..self
        })
    }

    /// Règles du calcul. `earliest` : site mesuré sans bandeau.
    pub fn rules(&self, earliest: bool) -> Rules {
        let rank = |letter: &str| self.series.iter().position(|one| one.id == letter).unwrap_or_default();
        let last = self.series.len() - 1;
        Rules {
            steps: self.series.len(),
            order: self.order,
            window: self.window.map(Window::millis),
            exclude: self.exclude.iter().map(|one| (rank(&one.after), rank(&one.before))).collect(),
            attribution: self.attribution,
            at: self.at.as_deref().map(rank).unwrap_or_default(),
            timing: self.timing.as_ref().map_or((0, last), |timing| (rank(&timing.from), rank(&timing.to))),
            earliest,
        }
    }
}
