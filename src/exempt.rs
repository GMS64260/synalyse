//! Mode sans bandeau (architecture § 4.3) : ce que garde et montre un site mesuré sans demander le
//! consentement de ses visiteurs (`projects.exempt_mode`).
//!
//! La CNIL dispense de consentement une mesure d'audience qui tient ses critères (outil
//! d'auto-évaluation, juillet 2025). `docs/sans-bandeau.md` les reprend un par un et dit ce que le
//! site doit faire de son côté. Les règles tiennent ici ; les autres modules les appliquent.
//!
//! - **À la réception**, quelle que soit l'entrée (traceur, compatibilité Matomo, imports) :
//!   l'empreinte du jour, propre au domaine, est la seule identité (`ingest::normalize`), les
//!   paramètres de l'adresse ne sont pas lus (ni campagne, ni identifiant de clic), le titre d'une
//!   page et les propriétés d'une action ne sont pas gardés ([`essential`]), la langue perd son pays,
//!   la largeur de l'écran et le pays ne sont pas gardés, et aucune visite n'est enregistrée.
//! - **À la lecture** : aucun filtre ; pas de canal ni de campagne ; ni personne, ni enregistrement, ni
//!   rétention ([`closed`]). Tout nombre qui porte un trait d'une visite (page, action, objectif,
//!   provenance, appareil, étape) est arrondi à la dizaine, et rien ne se montre sous [`MIN_COUNT`]
//!   ([`rounded`]) ; un ordre, un écart ou un taux se calcule sur les nombres arrondis et ne dit rien de
//!   plus qu'eux. Seuls les totaux d'une période restent exacts.
//! - **À l'archivage** : un jour de moins de cinq visites ne laisse que ses totaux (`store::pg::archive`).
//!
//! Le mode s'applique à toute lecture, même de ce qui a été reçu avant lui ; il n'efface rien.

use serde_json::{Value, json};

use crate::error::AppError;
use crate::store::MATOMO_GOAL;

/// Effectif en dessous duquel une ligne n'est pas montrée : son arrondi à la dizaine est nul.
pub const MIN_COUNT: i64 = 5;

/// Conservation la plus longue des visites détaillées, en jours : vingt-cinq mois.
pub const MAX_RETENTION_DAYS: i32 = 760;

/// À la dizaine la plus proche, 5 compris dans la dizaine au-dessus.
pub fn rounded(count: i64) -> i64 {
    (count + MIN_COUNT).div_euclid(10) * 10
}

/// Comme [`rounded`], pour les moteurs d'analyse.
pub fn rounded_u64(count: u64) -> u64 {
    count.saturating_add(MIN_COUNT.unsigned_abs()) / 10 * 10
}

/// La seule propriété gardée d'un événement : le numéro d'un objectif Matomo, qu'un objectif du site
/// peut viser. Aucune autre ne se lit dans ce mode ; un libellé ou une valeur peut nommer quelqu'un.
pub fn essential(name: &str, props: Option<&Value>) -> Option<Value> {
    let goal = props?.get("goal_id")?.as_i64().filter(|id| name == MATOMO_GOAL && *id > 0)?;
    Some(json!({ "goal_id": goal }))
}

/// Refus d'une lecture que le mode ferme ; `why` finit la phrase.
pub fn closed(why: &str) -> AppError {
    AppError::Closed(format!("Site mesuré sans bandeau de consentement : {why}"))
}

#[cfg(test)]
mod tests {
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
    fn only_the_number_of_a_matomo_goal_is_kept() {
        let sent = json!({"goal_id": 3, "revenue": 90, "label": "Demander un devis", "email": "a@b.test"});
        assert_eq!(essential(MATOMO_GOAL, Some(&sent)), Some(json!({ "goal_id": 3 })));
        assert_eq!(essential("Envoi", Some(&sent)), None, "un numéro posé sur une autre action");
        for other in [json!({"goal_id": "client-42"}), json!({"goal_id": -1}), json!({"goal_id": [3]}), json!([3])] {
            assert_eq!(essential(MATOMO_GOAL, Some(&other)), None, "{other}");
        }
        assert_eq!(essential(MATOMO_GOAL, None), None);
    }
}
