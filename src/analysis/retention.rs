//! Rétention : qui fait un premier geste, puis revient, pas après pas. La lecture est dans `store::pg::cohorts`.
//!
//! Une cohorte réunit les personnes parties pendant un même pas. Une case est **finie** quand son pas l'est : seules
//! celles-là entrent dans une moyenne, une semaine à peine commencée la ferait baisser.

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::insight::{Breakdown, Series, Target, Where, kind_fits, named, targets_checked};
use super::interval::{Buckets, Interval};
use super::period::Period;

/// Colonnes d'une rétention, au plus.
const MAX_STEPS: u32 = 31;

/// Rétention : combien de personnes reconnues reviennent 1, 2, 3… pas après leur départ.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = InsightRetention)]
pub struct Retention {
    /// Le geste de départ, puis celui qui compte comme un retour. Sans le second, toute nouvelle visite est un retour.
    /// `math` et `property` n'y ont pas de sens.
    pub series: Vec<Series>,
    #[serde(default)]
    pub start: Start,
    /// Type de groupe, par sa clé : suit alors des groupes de ce type au lieu de personnes, sur les seuls événements qui
    /// en ont un.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Compte à chaque pas qui revient à ce pas ou à un suivant, jusqu'au dernier montré. Une cohorte n'entre dans la
    /// moyenne qu'une fois ce dernier pas fini.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cumulative: bool,
    #[serde(default, skip_serializing_if = "Against::is_start")]
    pub against: Against,
    #[serde(default, skip_serializing_if = "Average::is_weighted")]
    pub average: Average,
    /// Le jour, la semaine (par défaut) ou le mois. Il fait partie de la question : lire une autre période ne le change
    /// pas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<Interval>,
    /// Pas suivis après le départ, 31 au plus. Par défaut 14 jours, 8 semaines ou 12 mois.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<u32>,
    /// Conditions sur la visite du départ. Une condition de page ou d'événement est remplie dès qu'un de ses événements
    /// la remplit ; négative, si aucun ne la contredit.
    #[serde(default, rename = "where", skip_serializing_if = "Where::is_empty")]
    pub conditions: Where,
    /// Valeurs lues au départ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breakdown: Option<Breakdown>,
    /// Quand ont lieu les départs. Les retours se lisent aussi après elle.
    #[serde(default)]
    pub period: Period,
    #[serde(default)]
    pub look: RetentionLook,
}

/// Quel départ compte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = RetentionStart)]
pub enum Start {
    /// Le premier de la période : chacun est dans une seule cohorte.
    #[default]
    FirstInPeriod,
    /// Le premier de toujours, s'il a lieu pendant la période. Cherché dans ce que le site garde encore.
    FirstEver,
    /// Tous : une personne est dans la cohorte de chaque pas où elle part.
    Recurring,
}

/// À quoi se rapporte la part de ceux qui reviennent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = RetentionAgainst)]
pub enum Against {
    /// Tous ceux de la cohorte.
    #[default]
    Start,
    /// Ceux qui sont revenus au pas d'avant.
    Previous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = RetentionAverage)]
pub enum Average {
    /// Chaque personne pèse autant.
    #[default]
    Weighted,
    /// Chaque cohorte pèse autant.
    Simple,
}

impl Against {
    fn is_start(&self) -> bool {
        *self == Self::Start
    }
}

impl Average {
    fn is_weighted(&self) -> bool {
        *self == Self::Weighted
    }
}

/// Affichage : sans effet sur le calcul.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RetentionLook {
    #[serde(default)]
    pub chart: RetentionChart,
    /// Seuils dessinés sur la courbe, en pour cent ; cinq au plus.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<Target>,
    /// Écrit les valeurs sur la courbe.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub values: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RetentionChart {
    /// Une ligne par cohorte, une case par pas.
    #[default]
    Table,
    /// La moyenne, pas après pas.
    Line,
    /// La part de ceux qui reviennent au pas suivant, en grand.
    Number,
}

impl Retention {
    /// Borne et normalise. Le message d'erreur est destiné à l'utilisateur.
    pub(super) fn checked(self) -> Result<Self, String> {
        let mut series = self.series;
        if !(1..=2).contains(&series.len()) {
            return Err("Une rétention a un départ et, au choix, un retour.".into());
        }
        named(series.iter_mut().map(|one| &mut one.id).collect(), ('A'..='Z').map(String::from))?;
        let gesture = |(one, name): (Series, &str)| {
            let why = |why: String| match why.split_once(" : ") {
                Some((_, why)) => format!("{name} : {why}"),
                None => why,
            };
            one.checked().and_then(Series::ungrouped).and_then(Series::plain).map_err(why)
        };
        let series = series.into_iter().zip(["Départ", "Retour"]).map(gesture).collect::<Result<Vec<_>, _>>()?;
        if self.group.as_ref().is_some_and(|kind| !kind_fits(kind)) {
            return Err("Type de groupe inconnu.".into());
        }
        let interval = self.interval.unwrap_or(Interval::Week);
        let usual = match interval {
            Interval::Hour => return Err("Une rétention se compte par jour, par semaine ou par mois.".into()),
            Interval::Day => 14,
            Interval::Week => 8,
            Interval::Month => 12,
        };
        let steps = self.steps.unwrap_or(usual);
        if !(1..=MAX_STEPS).contains(&steps) {
            return Err(format!("De 1 à {MAX_STEPS} pas après le départ sont attendus."));
        }
        Ok(Self {
            series,
            interval: Some(interval),
            steps: Some(steps),
            breakdown: self.breakdown.map(Breakdown::checked).transpose()?,
            conditions: self.conditions.checked()?,
            period: self.period.checked()?,
            look: RetentionLook { targets: targets_checked(self.look.targets)?, ..self.look },
            ..self
        })
    }

    /// Pas suivis après le départ.
    pub fn columns(&self) -> usize {
        self.steps.unwrap_or_default() as usize
    }
}

/// Une case : où en est son pas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cell {
    Done,
    Running,
    /// Pas encore commencé, ou effacé.
    Void,
}

/// Les cohortes d'une période et les pas qui les suivent.
#[derive(Debug, Clone)]
pub struct Grid {
    /// Pas de la première cohorte jusqu'au dernier retour possible de la dernière.
    pub steps: Buckets,
    pub cohorts: usize,
    /// Pas suivis après le départ.
    pub columns: usize,
    cumulative: bool,
    /// Cohortes dont on ne sait rien : d'avant la mesure, effacées, ou à venir.
    unknown: Vec<bool>,
}

impl Grid {
    pub fn new(steps: Buckets, unknown: Vec<bool>, retention: &Retention) -> Self {
        Self { steps, cohorts: unknown.len(), columns: retention.columns(), cumulative: retention.cumulative, unknown }
    }

    fn cell(&self, cohort: usize, column: usize) -> Cell {
        // Un cumul attend le dernier pas : jusque-là, chaque retour peut encore l'augmenter.
        let (at, last) = (cohort + column, cohort + if self.cumulative { self.columns } else { column });
        let begun = |step: usize| step < self.steps.starts.len() && !self.steps.void.contains(&step);
        match () {
            () if self.unknown[cohort] || !begun(at) => Cell::Void,
            () if begun(last) && !self.steps.incomplete.contains(&last) => Cell::Done,
            () => Cell::Running,
        }
    }

    /// Faux si ce pas n'a pas commencé pour cette cohorte, ou si l'on n'en sait rien.
    pub fn knows(&self, cohort: usize, column: usize) -> bool {
        self.cell(cohort, column) != Cell::Void
    }

    /// Combien de cases de chaque cohorte sont finies, en partant du départ.
    pub fn done(&self) -> Vec<usize> {
        let done = |cohort| (0..=self.columns).take_while(|column| self.cell(cohort, *column) == Cell::Done).count();
        (0..self.cohorts).map(done).collect()
    }

    /// Rang de la cohorte partie à ce pas.
    pub fn cohort(&self, start: NaiveDateTime) -> Option<usize> {
        self.steps.rank(start).filter(|rank| *rank < self.cohorts)
    }
}

/// Combien partent, et combien reviennent à chaque pas : une ligne par cohorte.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub sizes: Vec<u64>,
    /// La première colonne est le pas du départ : ceux qui font le retour après lui, avant le pas suivant.
    pub returned: Vec<Vec<u64>>,
}

impl Table {
    pub fn new(grid: &Grid) -> Self {
        Self { sizes: vec![0; grid.cohorts], returned: vec![vec![0; grid.columns + 1]; grid.cohorts] }
    }

    pub fn add(&mut self, other: &Self) {
        self.sizes.iter_mut().zip(&other.sizes).for_each(|(size, more)| *size += more);
        let cells = self.returned.iter_mut().flatten();
        cells.zip(other.returned.iter().flatten()).for_each(|(cell, more)| *cell += more);
    }

    /// Chaque ligne compte le dernier retour de chacun : le cumul de ce pas et des suivants dit combien reviennent à
    /// ce pas ou plus tard.
    pub fn cumulate(&mut self) {
        for row in &mut self.returned {
            for column in (1..row.len()).rev() {
                row[column - 1] += row[column];
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.sizes.iter().all(|size| *size == 0)
    }

    /// Effectif de chaque cohorte ; null quand on n'en sait rien.
    pub fn known_sizes(&self, grid: &Grid) -> Vec<Option<u64>> {
        self.sizes.iter().zip(&grid.unknown).map(|(size, unknown)| (!unknown).then_some(*size)).collect()
    }

    /// Cases de chaque cohorte ; null pour un pas qui n'a pas commencé.
    pub fn known_cells(&self, grid: &Grid) -> Vec<Vec<Option<u64>>> {
        let known = |cohort, column, count| grid.knows(cohort, column).then_some(count);
        let row = |(cohort, row): (usize, &Vec<u64>)| {
            row.iter().enumerate().map(|(column, count)| known(cohort, column, *count)).collect()
        };
        self.returned.iter().enumerate().map(row).collect()
    }
}

/// Part moyenne de ceux qui reviennent, en pour cent, à chaque pas. `done` : cases finies de chaque cohorte, les seules
/// comptées.
pub fn averages(
    retention: &Retention,
    sizes: &[Option<u64>],
    returned: &[Vec<Option<u64>>],
    done: &[usize],
) -> Vec<Option<f64>> {
    let part = |column: usize| {
        let pairs =
            sizes.iter().zip(returned).zip(done).filter(|(_, done)| **done > column).filter_map(|((size, row), _)| {
                // Le pas du départ n'est pas un pas d'avant : le premier retour se rapporte à toute la cohorte.
                let whole = match retention.against {
                    Against::Previous if column > 1 => row[column - 1],
                    _ => *size,
                };
                Some((row[column]? as f64, whole.filter(|whole| *whole > 0)? as f64))
            });
        let (mut back, mut all, mut parts, mut count) = (0.0, 0.0, 0.0, 0.0);
        for (some, whole) in pairs {
            (back, all, parts, count) = (back + some, all + whole, parts + some / whole, count + 1.0);
        }
        let part = match retention.average {
            Average::Weighted => back / all,
            Average::Simple => parts / count,
        };
        (count > 0.0).then_some(part * 100.0)
    };
    (0..=retention.columns()).map(part).collect()
}

#[cfg(test)]
mod tests {
    use chrono_tz::Europe::Paris;
    use serde_json::{Value, json};

    use super::*;

    fn retention(value: Value) -> Result<Retention, String> {
        serde_json::from_value::<Retention>(value).map_err(|e| e.to_string())?.checked()
    }

    fn grid(retention: &Retention, cohorts: usize, now: &str) -> Grid {
        let (first, day) = ("2026-11-02".parse().unwrap(), |n: i64| chrono::Duration::days(n));
        let last = first + day(7 * (cohorts + retention.columns()) as i64 - 1);
        let steps = Buckets::new(Interval::Week, first, last, Paris, now.parse().unwrap());
        Grid::new(steps, vec![false; cohorts], retention)
    }

    #[test]
    fn a_definition_says_its_step_and_its_length() {
        let short = retention(json!({"series": [{}]})).unwrap();
        assert_eq!((short.interval, short.steps), (Some(Interval::Week), Some(8)));
        assert_eq!(retention(json!({"series": [{}], "interval": "day"})).unwrap().steps, Some(14));
        assert_eq!(retention(json!({"series": [{}], "interval": "month", "steps": 3})).unwrap().steps, Some(3));
        assert_eq!(short.clone().checked().unwrap(), short, "une définition vérifiée ne change plus");
        let refused = |value: Value| retention(value.clone()).err().unwrap_or_else(|| panic!("acceptée : {value}"));
        assert!(refused(json!({"series": []})).contains("un départ"));
        assert!(refused(json!({"series": [{}, {}, {}]})).contains("un départ"));
        assert!(refused(json!({"series": [{}], "interval": "hour"})).contains("par jour"));
        assert!(refused(json!({"series": [{}], "steps": 32})).contains("31"));
        assert!(refused(json!({"series": [{}], "steps": 0})).contains("De 1 à 31"));
        assert!(refused(json!({"series": [{}, {"page": "contact"}]})).starts_with("Retour : "));
        assert!(refused(json!({"series": [{"math": "visitors"}]})).starts_with("Départ : "));
    }

    #[test]
    fn a_cell_waits_for_the_end_of_its_step() {
        // Mercredi de la troisième semaine.
        let plain = retention(json!({"series": [{}], "steps": 2})).unwrap();
        let read = grid(&plain, 3, "2026-11-18T10:00:00Z");
        assert_eq!(read.done(), [2, 1, 0]);
        let mut table = Table::new(&read);
        table.sizes = vec![10, 4, 2];
        table.returned = vec![vec![0, 5, 3], vec![0, 1, 0], vec![1, 0, 0]];
        let cells = table.known_cells(&read);
        assert_eq!(cells[0], [Some(0), Some(5), Some(3)]);
        assert_eq!(cells[1], [Some(0), Some(1), None], "la semaine suivante n'a pas commencé");
        assert_eq!(cells[2], [Some(1), None, None]);
        // La case en cours de la première cohorte (3 sur 10) n'entre pas dans la moyenne.
        let mean = |retention: &Retention| averages(retention, &table.known_sizes(&read), &cells, &read.done());
        assert_eq!(mean(&plain), [Some(0.0), Some(50.0), None]);

        let open = Grid { unknown: vec![true, false, false], ..read.clone() };
        assert_eq!((open.done(), table.known_sizes(&open)[0]), (vec![0, 1, 0], None));
    }

    #[test]
    fn averages_weigh_people_or_cohorts() {
        let done = [3, 3];
        let (sizes, cells) = ([Some(10), Some(2)], [vec![Some(0), Some(5), Some(1)], vec![Some(0), Some(2), Some(2)]]);
        let mean = |more: Value| {
            let mut value = json!({"series": [{}], "steps": 2});
            value.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let rates = averages(&retention(value).unwrap(), &sizes, &cells, &done);
            rates.into_iter().map(|rate| (rate.unwrap() * 100.0).round() / 100.0).collect::<Vec<_>>()
        };
        assert_eq!(mean(json!({})), [0.0, 58.33, 25.0]);
        assert_eq!(mean(json!({"average": "simple"})), [0.0, 75.0, 55.0]);
        let previous = mean(json!({"against": "previous"}));
        assert_eq!(previous, [0.0, 58.33, 42.86]);
    }

    #[test]
    fn a_cumulated_row_counts_who_comes_back_then_or_later() {
        let asked = retention(json!({"series": [{}], "steps": 2, "cumulative": true})).unwrap();
        let read = grid(&asked, 2, "2026-11-24T10:00:00Z");
        // Dernier retour de chacun : deux au premier pas, un au second.
        let mut table = Table { sizes: vec![5, 4], returned: vec![vec![0, 2, 1], vec![0, 1, 0]] };
        table.cumulate();
        assert_eq!(table.returned, [[3, 3, 1], [1, 1, 0]]);
        assert_eq!(read.done(), [3, 0], "la seconde cohorte peut encore revenir");
    }
}
