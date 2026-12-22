//! Mode sans bandeau (architecture § 4.3) : ce que garde et montre un site mesuré sans demander le
//! consentement de ses visiteurs (`projects.exempt_mode`).
//!
//! La CNIL dispense de consentement une mesure d'audience qui tient ses critères (outil
//! d'auto-évaluation, juillet 2025). `docs/sans-bandeau.md` les reprend un par un et dit ce que le
//! site doit faire de son côté. Les règles tiennent ici ; les autres modules les appliquent.
//!
//! - **À la réception**, quelle que soit l'entrée (traceur, compatibilité Matomo, imports) :
//!   l'empreinte du jour est la seule identité (`ingest::normalize`), les paramètres de l'adresse
//!   ne sont pas lus (ni campagne, ni identifiant de clic), une action ne garde que ce qui la
//!   décrit ([`essential`]), la langue perd son pays, la largeur de l'écran et le pays ne sont pas
//!   gardés, et aucune visite n'est enregistrée.
//! - **À la lecture** : aucun filtre, donc aucun croisement ; pas de canal ni de campagne ; ni
//!   personne, ni enregistrement, ni rétention ([`closed`]). Les lignes d'une liste sont arrondies à
//!   la dizaine et celles de moins de [`MIN_COUNT`] visiteurs réunies ([`rounded`]) ; un taux se
//!   calcule sur les nombres arrondis et ne dit rien de plus qu'eux. Les totaux d'une période et ses
//!   objectifs restent exacts : ils ne portent aucun trait d'un visiteur.
//!
//! Le mode s'applique à toute lecture, même de ce qui a été reçu avant lui ; il n'efface rien.

use serde_json::{Map, Value};

use crate::error::AppError;

/// Effectif en dessous duquel une ligne n'est pas montrée : son arrondi à la dizaine est nul.
pub const MIN_COUNT: i64 = 5;

/// Conservation la plus longue des visites détaillées, en jours : vingt-cinq mois.
pub const MAX_RETENTION_DAYS: i32 = 760;

/// Ce qui décrit une action (clic, téléchargement, formulaire envoyé) : sa catégorie, son libellé,
/// sa valeur, la destination d'un lien, le numéro d'un objectif Matomo. Le reste n'est pas gardé.
const DESCRIBING: [&str; 5] = ["category", "label", "value", "target_host", "goal_id"];

/// À la dizaine la plus proche, 5 compris dans la dizaine au-dessus.
pub fn rounded(count: i64) -> i64 {
    (count + MIN_COUNT).div_euclid(10) * 10
}

/// Comme [`rounded`], pour les moteurs d'analyse.
pub fn rounded_u64(count: u64) -> u64 {
    count.saturating_add(MIN_COUNT.unsigned_abs()) / 10 * 10
}

/// Propriétés d'une action réduites à ce qui la décrit, en valeurs simples.
pub fn essential(props: Option<Value>) -> Option<Value> {
    let Value::Object(props) = props? else { return None };
    let kept: Map<String, Value> = props
        .into_iter()
        .filter(|(key, value)| DESCRIBING.contains(&key.as_str()) && !value.is_object() && !value.is_array())
        .collect();
    (!kept.is_empty()).then_some(Value::Object(kept))
}

/// Refus d'une lecture que le mode ferme ; `why` finit la phrase.
pub fn closed(why: &str) -> AppError {
    AppError::Closed(format!("Site mesuré sans bandeau de consentement : {why}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn counts_are_rounded_to_the_nearest_ten() {
        for (exact, shown) in [(0, 0), (4, 0), (5, 10), (14, 10), (15, 20), (103, 100), (633, 630), (1006, 1010)] {
            assert_eq!(rounded(exact), shown, "{exact}");
            assert_eq!(rounded_u64(exact.unsigned_abs()), shown.unsigned_abs(), "{exact}");
        }
        assert_eq!(rounded(MIN_COUNT - 1), 0, "sous le seuil, une ligne vaut zéro");
    }

    #[test]
    fn an_action_keeps_only_what_describes_it() {
        let sent = json!({
            "category": "Contact", "label": "Demander un devis", "value": 2, "target_host": "autre.test", "goal_id": 3,
            "email": "a@b.test", "revenue": 90, "$set": {"nom": "x"}, "$referrer": "https://autre.test/",
        });
        assert_eq!(
            essential(Some(sent)),
            Some(json!({
                "category": "Contact", "label": "Demander un devis", "value": 2, "target_host": "autre.test", "goal_id": 3,
            }))
        );
        assert_eq!(essential(Some(json!({"label": {"nom": "x"}, "value": [1]}))), None, "valeurs simples seulement");
        assert_eq!(essential(Some(json!({"email": "a@b.test"}))), None);
        assert_eq!(essential(Some(json!(["label"]))), None);
        assert_eq!(essential(None), None);
    }
}
