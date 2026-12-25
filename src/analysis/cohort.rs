//! Cohorte : des personnes reconnues, choisies par des règles sur leur fiche et sur ce qu'elles font.
//!
//! Une cohorte est aussi un trait de la personne (`insight::On::Cohort`), qui vaut [`IN`] ou [`OUT`] : il se pose en
//! condition et en répartition comme les autres.

use std::collections::BTreeSet;

use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::insight::{self, Condition, MAX_CONDITIONS, Matching, On, Series};
use super::period::{self, Span};
use super::steps::{self, Window};

/// Valeurs du trait « cohorte » : la personne en est, ou n'en est pas.
pub const IN: &str = "in";
pub const OUT: &str = "out";

pub const MAX_RULES: usize = 20;
/// Cohortes citées l'une par l'autre, au plus.
pub const MAX_DEPTH: usize = 3;
/// Trois ans, comme la période d'une analyse.
const MAX_DAYS: u32 = 1096;
const MAX_TIMES: u32 = 10_000;

/// Règles d'une cohorte, en groupes : `(a et b) ou (c)`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortRules)]
pub struct Rules {
    #[serde(default, rename = "match")]
    pub matching: Matching,
    /// Vingt règles au plus, tous groupes réunis.
    pub groups: Vec<Group>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortRuleGroup)]
pub struct Group {
    #[serde(default, rename = "match")]
    pub matching: Matching,
    pub rules: Vec<Rule>,
}

/// Une règle ; `kind` dit laquelle. `not` la retourne : qui ne la remplit pas. Les jours sont ceux du site, celui du calcul
/// compris. Ce qui a été fait se cherche dans le détail que le site garde encore.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schema(as = CohortRule)]
pub enum Rule {
    Person(Trait),
    Cohort(Member),
    Did(Did),
    First(First),
    Stopped(Stopped),
    Resumed(Resumed),
    Regular(Regular),
    Then(Then),
}

/// Une propriété de la fiche.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortRulePerson)]
pub struct Trait {
    /// Condition sur une propriété de personne (`on` : `person`).
    pub filter: Condition,
}

/// Être dans une autre cohorte du site. Trois cohortes au plus se citent l'une l'autre, sans tourner en rond.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortRuleMember)]
pub struct Member {
    pub cohort: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not: bool,
}

/// L'avoir fait, un certain nombre de fois.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortRuleDid)]
pub struct Did {
    /// Des événements, une page ou un objectif, avec leurs conditions. Rien de tout cela : des visites.
    pub what: Series,
    /// Absent : au moins une fois.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub times: Option<Times>,
    #[serde(default, skip_serializing_if = "When::is_always")]
    pub when: When,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortTimes)]
pub struct Times {
    pub op: Than,
    /// De 1 à 10 000.
    pub n: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = CohortTimesOp)]
pub enum Than {
    AtLeast,
    /// Jamais compris.
    AtMost,
    Exactly,
}

/// Quand : les `days` derniers jours, ou de `from` à `to` compris. Vide : depuis toujours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortWhen)]
pub struct When {
    /// De 1 à 1096.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<NaiveDate>,
    /// Absent : jusqu'à aujourd'hui.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<NaiveDate>,
}

/// L'avoir fait pour la toute première fois pendant ce temps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortRuleFirst)]
pub struct First {
    /// Rien de choisi : la première visite.
    pub what: Series,
    pub when: When,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not: bool,
}

/// L'avoir fait, puis plus depuis `days` jours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortRuleStopped)]
pub struct Stopped {
    pub what: Series,
    pub days: u32,
    /// L'avoir fait dans les `before` jours d'avant ceux-là. Absent : n'importe quand avant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not: bool,
}

/// L'avoir refait dans les `days` derniers jours, après plus de `gap` jours sans.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortRuleResumed)]
pub struct Resumed {
    pub what: Series,
    pub days: u32,
    pub gap: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not: bool,
}

/// L'avoir fait pendant au moins `least` des `of` derniers jours, semaines ou mois.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortRuleRegular)]
pub struct Regular {
    pub what: Series,
    pub least: u32,
    pub of: u32,
    pub unit: Every,
    /// Fois par jour, semaine ou mois pour qu'il compte ; absent : une.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub times: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = CohortEvery)]
pub enum Every {
    Day,
    /// Sept jours, le dernier étant celui du calcul.
    Week,
    /// Trente jours.
    Month,
}

/// Avoir fait l'un, puis l'autre dans le délai.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = CohortRuleThen)]
pub struct Then {
    pub what: Series,
    pub next: Series,
    pub within: Window,
    #[serde(default, skip_serializing_if = "When::is_always")]
    pub when: When,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not: bool,
}

impl Every {
    pub fn days(self) -> u32 {
        match self {
            Self::Day => 1,
            Self::Week => 7,
            Self::Month => 30,
        }
    }
}

/// Un nombre de jours, de semaines ou de fois.
fn between(n: u32, max: u32, what: &str) -> Result<u32, String> {
    if (1..=max).contains(&n) { Ok(n) } else { Err(format!("{what} : de 1 à {max}.")) }
}

impl When {
    pub fn is_always(&self) -> bool {
        *self == Self::default()
    }

    /// Jours lus au jour du calcul ; `since` : le premier que le site garde. None : la période n'a pas commencé.
    pub fn span(&self, today: NaiveDate, since: NaiveDate) -> Option<Span> {
        if let Some(days) = self.days {
            return Some(last(today, days));
        }
        if self.from.is_some_and(|from| from > today) {
            return None;
        }
        let to = self.to.map_or(today, |to| to.min(today));
        Some(Span { from: self.from.unwrap_or(since).min(to), to })
    }

    fn checked(self) -> Result<Self, String> {
        if let Some(days) = self.days {
            if self.from.is_some() || self.to.is_some() {
                return Err("Donnez un nombre de jours ou des dates, pas les deux.".into());
            }
            between(days, MAX_DAYS, "Nombre de jours")?;
        }
        if let (Some(from), Some(to)) = (self.from, self.to)
            && from > to
        {
            return Err("La période commence après sa fin.".into());
        }
        if self.from.is_none() && self.to.is_some() {
            return Err("Donnez aussi le premier jour.".into());
        }
        let near = |day: Option<NaiveDate>| day.is_none_or(period::plausible);
        if !near(self.from) || !near(self.to) {
            return Err("Date invalide.".into());
        }
        Ok(self)
    }
}

/// Les `days` derniers jours, aujourd'hui compris.
pub fn last(today: NaiveDate, days: u32) -> Span {
    Span { from: today - Duration::days(i64::from(days.max(1)) - 1), to: today }
}

/// Ce que vise une règle, sans calcul : elle compte des fois.
fn deed(what: Series) -> Result<Series, String> {
    let bare = Series { id: String::new(), ..what };
    let checked = bare
        .checked()
        .and_then(Series::ungrouped)
        .and_then(Series::plain)
        .map_err(|why| steps::renamed(why, "Règle"))?;
    if checked.filters.iter().any(|one| one.on == On::Group) {
        return Err("Une règle ne porte pas de condition de groupe.".into());
    }
    if checked.filters.iter().any(|one| one.on == On::Cohort) {
        return Err("Une règle ne porte pas de condition de cohorte : ajoutez une règle « dans une cohorte ».".into());
    }
    Ok(checked)
}

impl Rule {
    fn checked(self) -> Result<Self, String> {
        Ok(match self {
            Self::Person(Trait { filter }) => {
                if filter.on != On::Person {
                    return Err("Une règle sur la fiche porte sur une propriété de personne.".into());
                }
                Self::Person(Trait { filter: filter.checked()? })
            }
            Self::Cohort(one) => Self::Cohort(one),
            Self::Did(one) => {
                if let Some(times) = one.times {
                    between(times.n, MAX_TIMES, "Nombre de fois")?;
                }
                // « Au moins une fois » s'écrit d'une seule façon.
                let times = one.times.filter(|times| *times != Times { op: Than::AtLeast, n: 1 });
                Self::Did(Did { what: deed(one.what)?, times, when: one.when.checked()?, ..one })
            }
            Self::First(one) => {
                if one.when.is_always() {
                    return Err("Une première fois se cherche pendant un temps donné : choisissez-le.".into());
                }
                Self::First(First { what: deed(one.what)?, when: one.when.checked()?, ..one })
            }
            Self::Stopped(one) => {
                between(one.days, MAX_DAYS, "Nombre de jours")?;
                one.before.map(|days| between(days, MAX_DAYS, "Nombre de jours")).transpose()?;
                Self::Stopped(Stopped { what: deed(one.what)?, ..one })
            }
            Self::Resumed(one) => {
                between(one.days, MAX_DAYS, "Nombre de jours")?;
                between(one.gap, MAX_DAYS, "Nombre de jours")?;
                Self::Resumed(Resumed { what: deed(one.what)?, ..one })
            }
            Self::Regular(one) => {
                between(one.of, MAX_DAYS / one.unit.days(), "Jours, semaines ou mois regardés")?;
                between(one.least, one.of, "Jours, semaines ou mois où c'est fait")?;
                let times = one.times.filter(|times| *times != 1);
                times.map(|times| between(times, MAX_TIMES, "Nombre de fois")).transpose()?;
                Self::Regular(Regular { what: deed(one.what)?, times, ..one })
            }
            Self::Then(one) => {
                steps::window_fits(one.within)?;
                Self::Then(Then { what: deed(one.what)?, next: deed(one.next)?, when: one.when.checked()?, ..one })
            }
        })
    }

    /// Ce qu'elle cherche dans les visites et les événements.
    pub fn deeds(&self) -> impl Iterator<Item = &Series> {
        let (one, next) = match self {
            Self::Person(_) | Self::Cohort(_) => (None, None),
            Self::Did(one) => (Some(&one.what), None),
            Self::First(one) => (Some(&one.what), None),
            Self::Stopped(one) => (Some(&one.what), None),
            Self::Resumed(one) => (Some(&one.what), None),
            Self::Regular(one) => (Some(&one.what), None),
            Self::Then(one) => (Some(&one.what), Some(&one.next)),
        };
        one.into_iter().chain(next)
    }

    /// Vrai si elle vaut pour qui n'est pas dans ce qu'elle lit.
    pub fn negated(&self) -> bool {
        match self {
            Self::Person(_) => false,
            Self::Cohort(one) => one.not,
            // « Au plus deux fois » : ne pas l'avoir fait plus de deux fois.
            Self::Did(one) => one.not != one.times.is_some_and(|times| times.op == Than::AtMost),
            Self::First(one) => one.not,
            Self::Stopped(one) => one.not,
            Self::Resumed(one) => one.not,
            Self::Regular(one) => one.not,
            Self::Then(one) => one.not,
        }
    }
}

impl Rules {
    /// Borne et normalise des règles reçues. Le message d'erreur est destiné à l'utilisateur.
    pub fn checked(self) -> Result<Self, String> {
        let count: usize = self.groups.iter().map(|group| group.rules.len()).sum();
        if count == 0 {
            return Err("Une cohorte demande au moins une règle.".into());
        }
        if count > MAX_RULES {
            return Err(format!("{MAX_RULES} règles au plus."));
        }
        if self.conditions().count() > MAX_CONDITIONS {
            return Err(format!("{MAX_CONDITIONS} conditions au plus."));
        }
        let groups = (self.groups.into_iter())
            .filter(|group| !group.rules.is_empty())
            .map(|group| {
                let rules = group.rules.into_iter().map(Rule::checked).collect::<Result<_, String>>()?;
                Ok(Group { rules, ..group })
            })
            .collect::<Result<_, String>>()?;
        let checked = Self { groups, ..self };
        insight::patterns_fit(checked.conditions())?;
        Ok(checked)
    }

    pub fn rules(&self) -> impl Iterator<Item = &Rule> {
        self.groups.iter().flat_map(|group| &group.rules)
    }

    /// Toutes les conditions, sur la fiche ou sur ce qui a été fait.
    pub fn conditions(&self) -> impl Iterator<Item = &Condition> {
        self.rules().flat_map(|rule| {
            let own = if let Rule::Person(one) = rule { Some(&one.filter) } else { None };
            own.into_iter().chain(rule.deeds().flat_map(|what| &what.filters))
        })
    }

    /// Objectifs qu'elle compte.
    pub fn goals(&self) -> BTreeSet<i64> {
        self.rules().flat_map(Rule::deeds).filter_map(|what| what.goal).collect()
    }

    /// Cohortes qu'elle cite.
    pub fn cohorts(&self) -> BTreeSet<i64> {
        self.rules().filter_map(|rule| if let Rule::Cohort(one) = rule { Some(one.cohort) } else { None }).collect()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn rules(list: Value) -> Result<Rules, String> {
        let read = serde_json::from_value::<Rules>(json!({ "groups": [{ "rules": list }] }));
        read.map_err(|why| why.to_string())?.checked()
    }

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[test]
    fn rules_are_bounded_and_written_one_way() {
        let one = rules(json!([
            { "kind": "did", "what": { "events": ["Achat", "Achat"] }, "times": { "op": "at_least", "n": 1 }, "when": { "days": 30 } },
            { "kind": "person", "filter": { "on": "person", "key": "plan", "op": "is", "values": ["pro"] } },
            { "kind": "cohort", "cohort": 4, "not": true },
        ]))
        .unwrap();
        let written = json!(one);
        assert_eq!(
            written["groups"][0]["rules"][0],
            json!({ "kind": "did", "what": { "events": ["Achat"], "math": "total" }, "when": { "days": 30 } })
        );
        assert_eq!(one.cohorts().into_iter().collect::<Vec<_>>(), [4]);
        assert_eq!(serde_json::from_value::<Rules>(written).unwrap(), one, "relue telle quelle");
        assert!(rules(json!([])).is_err());
        assert!(rules(json!(vec![json!({ "kind": "cohort", "cohort": 1 }); 21])).unwrap_err().contains("20 règles"));
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        let what = json!({ "events": ["Achat"] });
        for (rule, why) in [
            (json!({ "kind": "did", "what": { "events": [] } }), "Règle : de un à vingt"),
            (json!({ "kind": "did", "what": what, "times": { "op": "at_most", "n": 0 } }), "Nombre de fois"),
            (json!({ "kind": "did", "what": what, "when": { "days": 0 } }), "Nombre de jours"),
            (json!({ "kind": "did", "what": what, "when": { "days": 3, "from": "2026-01-01" } }), "pas les deux"),
            (
                json!({ "kind": "did", "what": what, "when": { "from": "2026-02-01", "to": "2026-01-01" } }),
                "après sa fin",
            ),
            (json!({ "kind": "did", "what": what, "when": { "to": "2026-01-01" } }), "premier jour"),
            (json!({ "kind": "did", "what": { "events": ["a"], "math": "visitors" } }), "sans autre calcul"),
            (json!({ "kind": "first", "what": what, "when": {} }), "choisissez-le"),
            (json!({ "kind": "stopped", "what": what, "days": 2000 }), "de 1 à 1096"),
            (json!({ "kind": "regular", "what": what, "least": 5, "of": 4, "unit": "week" }), "de 1 à 4"),
            (json!({ "kind": "regular", "what": what, "least": 5, "of": 400, "unit": "week" }), "de 1 à 156"),
            (json!({ "kind": "then", "what": what, "next": what, "within": { "n": 0, "unit": "day" } }), "délai"),
            (
                json!({ "kind": "person", "filter": { "on": "event", "key": "a", "op": "set" } }),
                "propriété de personne",
            ),
            (
                json!({ "kind": "did", "what": { "events": ["a"], "filters": [{ "on": "cohort", "key": "3", "op": "is", "values": ["in"] }] } }),
                "dans une cohorte",
            ),
            (json!({ "kind": "did", "what": what, "autre": 1 }), "unknown field"),
        ] {
            let said = rules(json!([rule])).unwrap_err();
            assert!(said.contains(why), "{rule} : {said}");
        }
    }

    #[test]
    fn days_are_counted_from_today() {
        let (today, since) = (day("2026-12-23"), day("2026-03-01"));
        let read = |when: Value| serde_json::from_value::<When>(when).unwrap().span(today, since);
        let span = |when: Value| read(when).unwrap();
        assert_eq!(span(json!({ "days": 1 })), Span { from: today, to: today });
        assert_eq!(span(json!({ "days": 30 })).from, day("2026-11-24"));
        assert_eq!(span(json!({})), Span { from: since, to: today });
        assert_eq!(span(json!({ "from": "2026-12-01" })), Span { from: day("2026-12-01"), to: today });
        assert_eq!(span(json!({ "from": "2026-12-01", "to": "2027-05-01" })).to, today, "demain n'a rien à lire");
        assert_eq!(read(json!({ "from": "2026-12-24", "to": "2027-05-01" })), None, "ni une période à venir");
        assert_eq!(read(json!({ "from": "2026-12-24" })), None);
    }
}
