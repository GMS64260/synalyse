//! Définition d'un parcours : d'où l'on part, où l'on va, et ce qui se réunit en chemin. Le calcul est dans
//! [`super::walk`].

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::insight::{MAX_NAME_CHARS, MAX_PATH_CHARS, Where};
use super::period::Period;
use super::steps::Funnel;
use super::walk::Rules;

/// Étapes montrées, au plus et quand rien n'est dit.
const MAX_DEPTH: u32 = 20;
const DEPTH: u32 = 5;
/// Pages nommées à chaque étape, au plus et quand rien n'est dit.
const MAX_NODES: u32 = 15;
pub const NODES: u32 = 6;
const MAX_RULES: usize = 20;

/// Parcours : les pages que voient les visites l'une après l'autre, les événements qu'elles font, ou les deux.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = InsightPaths)]
pub struct Paths {
    #[serde(default, skip_serializing_if = "Through::is_pages")]
    pub through: Through,
    /// Ne suit que les visites qui y passent, à partir de la première fois. Se voit même s'il n'est pas de ce que `through`
    /// enchaîne, ou s'il est exclu ; `end` aussi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Stage>,
    /// Ne suit que les visites qui y arrivent, jusqu'à la première fois ; après `start`, s'il est donné. Seul, il aligne les
    /// parcours sur leur fin : on lit ce qui y mène.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Stage>,
    /// Ce qu'on passe sous silence, vingt au plus : la page d'avant et celle d'après se suivent alors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<Stage>,
    /// Pages à réunir sous un même nom, vingt motifs au plus : dans `/produit/*`, `*` remplace n'importe quoi. Une page va
    /// au premier motif qui la prend, sans regarder la casse. Celles d'un même motif qui se suivent dans une visite ne font qu'une étape.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    /// Étapes montrées, départ ou arrivée compris : de 2 à 20, et 3 au moins entre un départ et une arrivée ; 5 par défaut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<u32>,
    /// Pages ou événements nommés à chaque étape, de 2 à 15, 6 par défaut ; le reste est réuni.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<u32>,
    /// Suit ceux d'un entonnoir, autour d'une de ses étapes. Il dit alors d'où l'on part, où l'on va et quelles visites
    /// comptent : ni `start`, ni `end`, ni `where`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub funnel: Option<Around>,
    /// Conditions sur la visite. Une condition de page ou d'événement est remplie dès qu'un de ses événements la remplit ;
    /// négative, si aucun ne la contredit.
    #[serde(default, rename = "where", skip_serializing_if = "Where::is_empty")]
    pub conditions: Where,
    #[serde(default)]
    pub period: Period,
    #[serde(default)]
    pub look: PathsLook,
}

/// Ce qu'un parcours enchaîne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PathsThrough)]
pub enum Through {
    #[default]
    Pages,
    /// Les événements qui ne sont pas des pages vues.
    Events,
    All,
}

impl Through {
    fn is_pages(&self) -> bool {
        *self == Self::Pages
    }
}

/// Une page, par son chemin ou par un motif où `*` remplace n'importe quoi ; ou un événement, par son nom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case", try_from = "Named")]
#[schema(as = PathsStage)]
pub enum Stage {
    Page(String),
    Event(String),
}

/// Ce que lit [`Stage`] : un seul de ces champs, et aucun autre. Un `enum` nu ferait passer un champ de trop pour du JSON
/// illisible.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    page: Option<String>,
    event: Option<String>,
}

impl TryFrom<Named> for Stage {
    type Error = &'static str;

    fn try_from(named: Named) -> Result<Self, Self::Error> {
        match (named.page, named.event) {
            (Some(page), None) => Ok(Self::Page(page)),
            (None, Some(event)) => Ok(Self::Event(event)),
            _ => Err("« page » ou « event » attendu, l'un ou l'autre"),
        }
    }
}

/// Ce que l'on suit d'un entonnoir.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = PathsAround)]
pub struct Around {
    /// L'entonnoir. Sa période, sa répartition, sa comparaison et son affichage ne comptent pas.
    pub of: Box<Funnel>,
    /// Lettre d'une de ses étapes. Dans un entonnoir sans ordre, la deuxième veut dire « deux étapes faites », quelles
    /// qu'elles soient : la réponse nomme alors celle que chacun franchit à ce moment-là.
    pub step: String,
    pub side: Side,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PathsSide)]
pub enum Side {
    /// Ce qui mène à cette étape, dans la visite où elle est franchie.
    Before,
    /// De l'étape d'avant à celle-ci, d'une visite à l'autre si l'entonnoir suit des personnes ; jamais la première.
    Between,
    /// Ce qui la suit, dans la même visite.
    After,
    /// La même chose, pour ceux qui ne franchissent pas la suivante ; jamais la dernière.
    Stopped,
}

/// Affichage : sans effet sur le calcul.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PathsLook {
    #[serde(default)]
    pub chart: PathsChart,
    /// Ne dessine que les passages d'au moins tant de visites, ou d'au plus tant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub least: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PathsChart {
    /// Une colonne par étape, et des liens entre elles.
    #[default]
    Flow,
    /// Une ligne par passage.
    Table,
}

impl Stage {
    /// Borne et normalise. `what` nomme le réglage, dans un message destiné à l'utilisateur.
    pub fn checked(self, what: &str) -> Result<Self, String> {
        let bounded = |text: String, most: usize| {
            let text = text.trim().to_string();
            (!text.is_empty() && !text.contains('\0') && text.chars().count() <= most).then_some(text)
        };
        match self {
            Self::Page(path) => (bounded(path, MAX_PATH_CHARS).filter(|path| path.starts_with('/')).map(Self::Page))
                .ok_or_else(|| format!("{what} : l'adresse d'une page commence par /.")),
            Self::Event(name) => {
                bounded(name, MAX_NAME_CHARS).map(Self::Event).ok_or_else(|| format!("{what} : nommez un événement."))
            }
        }
    }

    fn is_pattern(&self) -> bool {
        matches!(self, Self::Page(path) if path.contains('*'))
    }
}

/// Vrai si `path` suit ce motif, où `*` remplace n'importe quoi, même rien. Un motif ne regarde pas la casse, comme les
/// conditions « commence par » et « contient » ; une adresse entière, si.
pub fn fits(pattern: &str, path: &str) -> bool {
    if !pattern.contains('*') {
        return pattern == path;
    }
    let (pattern, path) = (pattern.to_lowercase(), path.to_lowercase());
    let Some((first, others)) = pattern.split_once('*') else { return false };
    let Some(mut rest) = path.strip_prefix(first) else { return false };
    let (middle, last) = others.rsplit_once('*').map_or((None, others), |(middle, last)| (Some(middle), last));
    for part in middle.into_iter().flat_map(|middle| middle.split('*')) {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

impl Paths {
    /// Borne et normalise. Le message d'erreur est destiné à l'utilisateur.
    pub(super) fn checked(self) -> Result<Self, String> {
        let one = |stage: Option<Stage>, what: &str| stage.map(|stage| stage.checked(what)).transpose();
        let (start, end) = (one(self.start, "Départ")?, one(self.end, "Arrivée")?);
        if self.exclude.len() > MAX_RULES || self.groups.len() > MAX_RULES {
            return Err(format!("{MAX_RULES} exclusions et {MAX_RULES} regroupements au plus."));
        }
        let exclude = (self.exclude.into_iter().map(|stage| stage.checked("Exclusion"))).collect::<Result<_, _>>()?;
        let grouped = |pattern: String| match Stage::Page(pattern).checked("Regroupement")? {
            Stage::Page(pattern) if pattern.contains('*') => Ok(pattern),
            _ => Err("Regroupement : un motif contient *, qui remplace n'importe quoi, comme /produit/*.".to_string()),
        };
        let groups = self.groups.into_iter().map(grouped).collect::<Result<_, _>>()?;
        let funnel = self.funnel.map(Around::checked).transpose()?;
        if funnel.is_some() && (start.is_some() || end.is_some() || !self.conditions.is_empty()) {
            return Err("Suivre un entonnoir dit déjà d'où l'on part, où l'on va et quelles visites comptent.".into());
        }
        let between =
            (start.is_some() && end.is_some()) || funnel.as_ref().is_some_and(|one| one.side == Side::Between);
        let fewest = if between { 3 } else { 2 };
        if self.depth.is_some_and(|depth| !(fewest..=MAX_DEPTH).contains(&depth)) {
            return Err(format!("De {fewest} à {MAX_DEPTH} étapes sont attendues."));
        }
        if self.nodes.is_some_and(|nodes| !(2..=MAX_NODES).contains(&nodes)) {
            return Err(format!("De 2 à {MAX_NODES} pages par étape sont attendues."));
        }
        Ok(Self {
            start,
            end,
            exclude,
            groups,
            funnel,
            conditions: self.conditions.checked()?,
            period: self.period.checked()?,
            ..self
        })
    }

    /// Règles du calcul.
    pub fn rules(&self, exempt: bool) -> Rules {
        let side = self.funnel.as_ref().map(|one| one.side);
        Rules {
            through: self.through,
            depth: self.depth.unwrap_or(DEPTH) as usize,
            nodes: self.nodes.unwrap_or(NODES) as usize,
            start: self.start.clone(),
            end: self.end.clone(),
            exclude: self.exclude.clone(),
            groups: self.groups.clone(),
            backward: side.map_or(self.start.is_none() && self.end.is_some(), |side| side == Side::Before),
            closed: side.map_or(self.start.is_some() && self.end.is_some(), |side| side == Side::Between),
            literal: false,
            exempt,
        }
    }

    /// Ce que le mode sans bandeau ferme : tout ce qui laisse choisir quelles pages un nombre réunit.
    pub fn precise(&self) -> bool {
        let one = self.start.is_none() || self.end.is_none();
        let stages = self.start.iter().chain(&self.end);
        let named = stages.clone().all(|stage| matches!(stage, Stage::Page(_)) && !stage.is_pattern());
        let plain = self.exclude.is_empty() && self.groups.is_empty() && self.nodes.is_none_or(|nodes| nodes == NODES);
        one && named && plain && self.through == Through::Pages && self.funnel.is_none() && self.conditions.is_empty()
    }
}

impl Around {
    fn checked(self) -> Result<Self, String> {
        // Rien de ce qui ne change pas qui franchit l'étape : le garder ferait deux définitions d'un même calcul.
        let of = Funnel {
            breakdown: None,
            timing: None,
            interval: None,
            compare: None,
            period: Period::default(),
            look: Default::default(),
            ..*self.of
        };
        let of = of.checked()?;
        if of.group.is_some() {
            return Err("Un parcours suit des visites ou des personnes, pas des groupes.".into());
        }
        let rank = of.series.iter().position(|one| one.id == self.step);
        let open = match self.side {
            Side::Before | Side::After => rank.is_some(),
            Side::Between => rank.is_some_and(|rank| rank > 0),
            Side::Stopped => rank.is_some_and(|rank| rank + 1 < of.series.len()),
        };
        if !open {
            return Err(match self.side {
                Side::Between => "Choisissez une étape de l'entonnoir, sauf la première.",
                Side::Stopped => "Choisissez une étape de l'entonnoir, sauf la dernière.",
                Side::Before | Side::After => "Choisissez une étape de l'entonnoir.",
            }
            .into());
        }
        Ok(Self { of: Box::new(of), ..self })
    }

    /// Rang de l'étape.
    pub fn rank(&self) -> usize {
        self.of.series.iter().position(|one| one.id == self.step).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn checked(value: Value) -> Result<Paths, String> {
        serde_json::from_value::<Paths>(value).map_err(|e| e.to_string())?.checked()
    }

    #[test]
    fn a_star_stands_for_anything() {
        for (pattern, path, fit) in [
            ("/a", "/a", true),
            ("/a", "/a/", false),
            ("/produit/*", "/produit/12", true),
            ("/produit/*", "/produit/", true),
            ("/produit/*", "/produit", false),
            ("/*/avis", "/p/12/avis", true),
            ("/*/avis", "/avis", false),
            ("/a*b*c", "/a-b-b-c", true),
            ("/a*b*c", "/acb", false),
            ("/a*b*b", "/ab", false),
            ("/**", "/", true),
            ("/a*a", "/a", false),
            ("/é*", "/éa", true),
            ("/É*/Avis", "/éa/avis", true),
            ("/A", "/a", false),
        ] {
            assert_eq!(fits(pattern, path), fit, "{pattern} {path}");
        }
    }

    #[test]
    fn a_definition_is_bounded() {
        let plain = checked(json!({})).unwrap();
        assert_eq!((plain.rules(false).depth, plain.rules(false).nodes), (5, 6));
        assert!(plain.precise());
        let kept =
            checked(json!({"start": {"page": " /a "}, "exclude": [{"event": "Clic"}], "groups": ["/p/*"]})).unwrap();
        assert_eq!((&kept.start, kept.precise()), (&Some(Stage::Page("/a".into())), false));
        let end = checked(json!({"end": {"page": "/a"}})).unwrap();
        assert!(end.precise() && end.rules(true).backward && !end.rules(true).closed);
        for (wrong, why) in [
            (json!({"start": {"page": "a"}}), "commence par /"),
            (json!({"start": {"event": ""}}), "nommez"),
            (json!({"groups": ["/produit"]}), "contient *"),
            (json!({"depth": 21}), "De 2 à 20"),
            (json!({"depth": 2, "start": {"page": "/a"}, "end": {"page": "/b"}}), "De 3 à 20"),
            (json!({"nodes": 16}), "De 2 à 15"),
            (json!({"steps": 3}), "unknown field"),
        ] {
            let said = checked(wrong.clone()).unwrap_err();
            assert!(said.contains(why), "{wrong} : {said}");
        }
        for open in [
            json!({"through": "all"}),
            json!({"start": {"page": "/a*"}}),
            json!({"start": {"page": "/a"}, "end": {"page": "/b"}}),
            json!({"nodes": 7}),
            json!({"end": {"event": "Clic"}}),
        ] {
            assert!(!checked(open.clone()).unwrap().precise(), "{open}");
        }
    }

    #[test]
    fn a_funnel_says_where_a_path_goes() {
        let around = |step: &str, side: &str| {
            json!({"funnel": {"of": {"series": [{"page": "/"}, {"page": "/b"}, {"page": "/c"}], "period": "7d", "compare": "previous"},
                              "step": step, "side": side}})
        };
        let kept = checked(around("B", "between")).unwrap();
        assert!(kept.rules(false).closed && !kept.rules(false).backward);
        let funnel = kept.funnel.unwrap();
        assert_eq!((funnel.rank(), funnel.of.compare, funnel.of.period), (1, None, Period::default()));
        assert!(checked(around("A", "before")).unwrap().rules(false).backward);
        for (step, side) in [("A", "between"), ("C", "stopped"), ("Z", "after")] {
            assert!(checked(around(step, side)).is_err(), "{step} {side}");
        }
        let mut both = around("B", "after");
        both["start"] = json!({"page": "/"});
        assert!(checked(both).is_err());
    }
}
