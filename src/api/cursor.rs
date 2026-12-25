//! Curseurs de pagination opaques (`cursor` en paramètre, `next_cursor` en réponse).
//!
//! Une liste paginée est triée par instant décroissant puis par identifiant : le curseur nomme
//! la dernière ligne d'une page, et la page suivante commence juste après elle. Une ligne
//! arrivée entre deux pages n'en décale aucune autre, et deux lignes du même instant ne se
//! perdent pas à la jointure de deux pages.
//!
//! Le curseur porte le nom de sa liste, l'instant de la ligne en microsecondes et son
//! identifiant, encodés en base64 (alphabet des URL, sans remplissage). Le client le rend tel
//! quel, sans l'interpréter : sa forme peut changer. Il ne donne accès à rien : la requête qui le
//! lit garde ses propres filtres et son contrôle d'accès. Un curseur illisible, ou pris à une
//! autre liste, donne 400.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Datelike, Utc};

use crate::error::AppError;

/// Liste à laquelle appartient un curseur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    /// Personnes d'un projet, par dernière visite.
    Visitors,
    /// Personnes derrière un nombre d'une analyse, par dernière visite.
    Behind,
    /// Groupes d'un type, par dernière visite.
    Groups,
    /// Fil d'une personne ou d'un groupe, par instant de l'événement.
    Feed,
    /// Enregistrements d'un projet, par début.
    Recordings,
    /// Journal d'audit d'une organisation, par instant de l'entrée.
    Audit,
    /// Sites d'une organisation, par création.
    Sites,
    /// Analyses enregistrées d'un projet, par dernière modification.
    Insights,
    /// Tableaux de bord d'un projet, par dernière modification.
    Dashboards,
    /// Notes d'un projet, par date de la note, lue comme si elle était en UTC.
    Annotations,
}

impl List {
    fn tag(self) -> &'static str {
        match self {
            Self::Visitors => "v",
            Self::Behind => "b",
            Self::Groups => "g",
            Self::Feed => "f",
            Self::Recordings => "r",
            Self::Audit => "a",
            Self::Sites => "s",
            Self::Insights => "i",
            Self::Dashboards => "d",
            Self::Annotations => "n",
        }
    }
}

/// Position d'une ligne dans sa liste : son instant et son identifiant (texte, pour couvrir
/// les entiers, les uuid et les identifiants d'enregistrement).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub at: DateTime<Utc>,
    pub id: String,
}

impl Cursor {
    pub fn encode(list: List, at: DateTime<Utc>, id: impl std::fmt::Display) -> String {
        URL_SAFE_NO_PAD.encode(format!("{}1.{}.{id}", list.tag(), at.timestamp_micros()))
    }

    /// Lit le curseur d'une requête ; None s'il est absent ou vide (première page).
    pub fn decode(list: List, text: Option<&str>) -> Result<Option<Self>, AppError> {
        let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) else { return Ok(None) };
        let invalid = || AppError::bad("Curseur invalide : reprenez la valeur de next_cursor telle quelle.");
        if text.len() > 200 {
            return Err(invalid());
        }
        let raw = URL_SAFE_NO_PAD.decode(text).map_err(|_| invalid())?;
        let raw = String::from_utf8(raw).map_err(|_| invalid())?;
        let rest = raw.strip_prefix(list.tag()).and_then(|r| r.strip_prefix("1.")).ok_or_else(invalid)?;
        let (micros, id) = rest.split_once('.').ok_or_else(invalid)?;
        // Années 1 à 9999 : chrono lit plus large que PostgreSQL (rien avant 4713 av. J.-C.), et un
        // instant hors de ses bornes ferait échouer la requête en 500 au lieu d'un 400.
        let at = micros
            .parse::<i64>()
            .ok()
            .and_then(DateTime::from_timestamp_micros)
            .filter(|at| (1..=9999).contains(&at.year()))
            .ok_or_else(invalid)?;
        if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(invalid());
        }
        Ok(Some(Self { at, id: id.to_string() }))
    }

    /// Identifiant entier (personnes, journal, sites, analyses, tableaux).
    pub fn int_id(&self) -> Result<i64, AppError> {
        self.id.parse().map_err(|_| AppError::bad("Curseur invalide : reprenez la valeur de next_cursor telle quelle."))
    }
}

/// Bornes du paramètre `limit` : défaut, puis plafond.
pub fn limit(asked: Option<i64>, default: i64, max: i64) -> i64 {
    asked.unwrap_or(default).clamp(1, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    #[test]
    fn a_cursor_reads_back_what_it_wrote() {
        let when = at("2026-12-05T10:11:12.123456Z");
        let text = Cursor::encode(List::Visitors, when, 4_611_686_018_427_387_904_i64);
        assert!(text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'), "{text}");
        let cursor = Cursor::decode(List::Visitors, Some(&text)).unwrap().unwrap();
        assert_eq!(cursor, Cursor { at: when, id: "4611686018427387904".into() });
        assert_eq!(cursor.int_id().unwrap(), 4_611_686_018_427_387_904);
        let uuid = "0193a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b";
        let feed = Cursor::decode(List::Feed, Some(&Cursor::encode(List::Feed, when, uuid))).unwrap().unwrap();
        assert_eq!(feed.id, uuid);
        assert!(feed.int_id().is_err());
    }

    #[test]
    fn a_missing_cursor_is_the_first_page() {
        assert_eq!(Cursor::decode(List::Audit, None).unwrap(), None);
        assert_eq!(Cursor::decode(List::Audit, Some("  ")).unwrap(), None);
    }

    #[test]
    fn a_foreign_or_damaged_cursor_is_refused() {
        let when = at("2026-12-05T10:00:00Z");
        let visitors = Cursor::encode(List::Visitors, when, 7);
        assert!(Cursor::decode(List::Recordings, Some(&visitors)).is_err(), "curseur d'une autre liste");
        for bad in ["%%%", "bm9uLWN1cnNldXI", &visitors[..visitors.len() - 2], &"A".repeat(300)] {
            let error = Cursor::decode(List::Visitors, Some(bad)).unwrap_err();
            assert!(matches!(error, AppError::BadRequest(_)), "{bad}");
        }
        // Un identifiant hors de l'alphabet attendu ne passe pas, même bien encodé.
        let forged = URL_SAFE_NO_PAD.encode("v1.0.1;DROP");
        assert!(Cursor::decode(List::Visitors, Some(&forged)).is_err());
        let beyond = URL_SAFE_NO_PAD.encode(format!("v1.{}.1", i64::MAX));
        assert!(Cursor::decode(List::Visitors, Some(&beyond)).is_err(), "instant hors du calendrier");
        // Lisible par chrono mais pas par PostgreSQL (avant 4713 av. J.-C.) : refusé ici, pas en 500.
        let ancient = URL_SAFE_NO_PAD.encode(format!("v1.{}.1", -250_000_000_000_000_000_i64));
        assert!(Cursor::decode(List::Visitors, Some(&ancient)).is_err(), "instant trop ancien");
    }

    #[test]
    fn limits_are_clamped() {
        assert_eq!(limit(None, 50, 200), 50);
        assert_eq!(limit(Some(0), 50, 200), 1);
        assert_eq!(limit(Some(5000), 50, 200), 200);
    }
}
