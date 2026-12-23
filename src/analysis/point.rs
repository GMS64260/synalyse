//! Un nombre d'une analyse, dont on veut voir les personnes : quelle courbe, quel pas, quelle valeur.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::insight::Query;
use super::walk::On;

/// Le nombre dont on veut voir les personnes, dit comme la réponse de l'analyse le range.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = InsightPoint)]
pub struct Point {
    /// Lettre de la série d'une tendance ou d'une assiduité, ou de l'étape d'un entonnoir (la première si rien n'est dit) ; pour un cycle de
    /// vie, `new`, `returning`, `back` ou `gone`. Une formule n'a pas de personnes : demandez celles d'une de ses séries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Début d'un pas, tel que `axis` le donne ; toute la période si rien n'est dit. Pour l'assiduité, le nombre de pas ;
    /// pour une rétention, le début de la cohorte, tel que `cohorts` le donne ; pour les heures de la semaine, le jour et
    /// l'heure (`2T14`) ; pour une répartition des valeurs, une tranche (`10|20`). Ces quatre-là le demandent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Valeur de chaque critère de la répartition ; toutes si rien n'est dit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    /// Pour une rétention, le nombre de pas depuis le départ ; toute la cohorte si rien n'est dit. Pour un parcours, le
    /// nombre d'étapes depuis le départ, ou en remontant depuis l'arrivée s'il s'aligne sur elle : 0 pour la première.
    /// Seul, il compte les parcours qui vont jusque-là.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u32>,
    /// Pour un parcours, ce qu'on y voit ou fait ; tous les parcours suivis si rien n'est dit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<Passage>,
    /// Pour un parcours, ce qui vient aussitôt après, dans l'ordre du temps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Passage>,
    /// Les autres : pour un entonnoir, qui franchit cette étape et pas la suivante ; pour une rétention, qui n'est pas
    /// revenu à ce pas ; pour un parcours, ceux dont la visite finit là, ou y commence s'il s'aligne sur son arrivée.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missed: bool,
}

/// Une étape d'un parcours, comme la réponse la nomme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case", try_from = "Fields")]
#[schema(as = InsightPointStage)]
pub enum Passage {
    /// Une page, ou le motif de regroupement qui en réunit plusieurs.
    Page(String),
    Event(String),
    /// Une étape de l'entonnoir suivi, par sa lettre.
    Step(String),
}

/// Ce que lit [`Passage`] : un seul de ces champs, et aucun autre.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    page: Option<String>,
    event: Option<String>,
    step: Option<String>,
}

impl TryFrom<Fields> for Passage {
    type Error = &'static str;

    fn try_from(fields: Fields) -> Result<Self, Self::Error> {
        match (fields.page, fields.event, fields.step) {
            (Some(page), None, None) => Ok(Self::Page(page)),
            (None, Some(event), None) => Ok(Self::Event(event)),
            (None, None, Some(step)) => Ok(Self::Step(step)),
            _ => Err("« page », « event » ou « step » attendu, l'un des trois"),
        }
    }
}

impl Point {
    /// Refuse ce qui n'a pas de sens pour cette analyse : ignoré, il ferait répondre à une autre question.
    pub fn checked(&self, query: &Query) -> Result<(), String> {
        let given = [
            ("id", self.id.is_some()),
            ("at", self.at.is_some()),
            ("labels", self.labels.is_some()),
            ("step", self.step.is_some()),
            ("stage", self.stage.is_some()),
            ("next", self.next.is_some()),
            ("missed", self.missed),
        ];
        let known: &[&str] = match query {
            Query::Trends(_) => &["id", "at", "labels"],
            Query::Stickiness(_) | Query::Lifecycle(_) => &["id", "at"],
            Query::Funnel(_) => &["id", "at", "labels", "missed"],
            Query::Retention(_) => &["at", "labels", "step", "missed"],
            Query::Paths(_) => &["step", "stage", "next", "missed"],
        };
        if let Some((name, _)) = given.iter().find(|(name, given)| *given && !known.contains(name)) {
            return Err(format!("« {name} » n'a pas de sens pour cette analyse."));
        }
        let labels = self.labels.as_deref().unwrap_or_default();
        if labels.iter().any(|label| label.contains('\0')) {
            return Err("« labels » contient un caractère interdit.".into());
        }
        if !labels.is_empty() && labels.len() != query.split().0.len() {
            return Err("« labels » attendu : une valeur par critère de la répartition.".into());
        }
        if self.missed && self.step.is_none() && matches!(query, Query::Retention(_)) {
            return Err("« step » attendu : le pas auquel ils ne reviennent pas.".into());
        }
        Ok(())
    }
}

impl Passage {
    /// Le nom sous lequel le calcul la compte.
    pub fn named(self) -> (On, String) {
        match self {
            Self::Page(value) => (On::Page, value),
            Self::Event(value) => (On::Event, value),
            Self::Step(value) => (On::Step, value),
        }
    }
}
