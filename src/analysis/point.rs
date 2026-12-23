//! Un nombre d'une analyse, dont on veut voir les personnes : quelle courbe, quel pas, quelle valeur.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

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
    /// pour une rétention, le début de la cohorte, tel que `cohorts` le donne. Ces deux-là le demandent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Valeur de chaque critère de la répartition ; toutes si rien n'est dit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    /// Pour une rétention, le nombre de pas depuis le départ ; toute la cohorte si rien n'est dit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u32>,
    /// Les autres : pour un entonnoir, qui franchit cette étape et pas la suivante ; pour une rétention, qui n'est pas
    /// revenu à ce pas.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missed: bool,
}
