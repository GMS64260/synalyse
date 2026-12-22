//! Contenu d'un tableau de bord : ses réglages communs, ses groupes et ses tuiles.
//!
//! Une tuile montre une analyse enregistrée, un texte ou un lien. Le tableau ne copie pas la définition d'une
//! analyse : il en cite l'identifiant, et la même se montre dans plusieurs tableaux. Ce que le tableau ou la tuile
//! changent (période, pas, conditions) s'ajoute au moment du calcul ([`compose`]), sans toucher à l'analyse.
//!
//! Comme pour une analyse, un champ inconnu est refusé, et un champ absent garde le sens du jour où il est apparu.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::insight::{Condition, bounded, names_people};
use super::interval::Interval;
use super::period::Period;

const MAX_GROUPS: usize = 20;
pub const MAX_TILES: usize = 50;
/// Conditions communes, et propres à une tuile.
const MAX_FILTERS: usize = 10;
const MAX_ID_CHARS: usize = 32;
const MAX_LABEL_CHARS: usize = 100;
const MAX_TEXT_CHARS: usize = 2000;
const MAX_URL_CHARS: usize = 2000;
/// Un tableau se relit en entier à chaque ouverture, et se renvoie en entier à chaque changement : il tient dans
/// le corps d'une requête.
const MAX_BYTES: usize = 48 << 10;

/// Tableau de bord, sans son nom.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = DashboardContent)]
pub struct Content {
    #[serde(default, skip_serializing_if = "Settings::is_empty")]
    pub settings: Settings,
    /// Montre un groupe à la fois, par onglets.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tabs: bool,
    /// 20 groupes au plus, et 50 tuiles en tout.
    #[serde(default)]
    pub groups: Vec<Group>,
}

/// Réglages communs à toutes les analyses du tableau.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = DashboardSettings)]
pub struct Settings {
    /// À la place de celle de chaque analyse. Absente : chacune garde la sienne.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<Period>,
    /// Absent, avec une période : le pas qui donne une courbe lisible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<Interval>,
    /// Conditions en plus de celles de chaque analyse, toutes exigées ; dix au plus.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<Condition>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = DashboardGroup)]
pub struct Group {
    /// Donné par le serveur s'il manque.
    #[serde(default)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub tiles: Vec<Tile>,
}

/// Tuile : une analyse, un texte ou un lien, un seul des trois.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = DashboardTile)]
pub struct Tile {
    /// Donné par le serveur s'il manque.
    #[serde(default)]
    pub id: String,
    /// Largeur, en sixièmes : 2, 3, 4 ou 6.
    #[serde(default = "half")]
    pub width: u8,
    #[serde(default)]
    pub height: Height,
    /// Analyse enregistrée d'un site de la même organisation, par son identifiant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insight: Option<i64>,
    /// Ce que la tuile change pour cette analyse.
    #[serde(default, skip_serializing_if = "Own::is_empty")]
    pub own: Own,
    /// Texte, en Markdown simple, sans HTML ; 2 000 caractères au plus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// Tuile d'un site que l'appelant ne lit pas : son contenu ne lui est pas donné. Renvoyée telle quelle, elle
    /// le garde.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
}

fn half() -> u8 {
    3
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = TileHeight)]
pub enum Height {
    Small,
    #[default]
    Medium,
    Large,
}

/// Réglages d'une tuile, qui passent avant ceux du tableau.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = TileSettings)]
pub struct Own {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<Period>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<Interval>,
    /// Conditions en plus, toutes exigées ; dix au plus. L'une d'elles remplace celle du tableau qui porte sur la
    /// même propriété.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<Condition>,
    /// Laisse de côté les conditions du tableau ; sa période s'applique toujours.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alone: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = DashboardLink)]
pub struct Link {
    pub label: String,
    /// Adresse en `https://`, `http://` ou `mailto:`.
    pub url: String,
    /// Bouton discret.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
}

/// Réglages d'une tuile : les siens, puis ceux du tableau.
pub fn compose(common: &Settings, own: &Own) -> Settings {
    let (period, interval) = match own.period {
        // Le pas choisi pour la période du tableau n'est pas celui d'une autre.
        Some(period) => (Some(period), own.interval),
        None => (common.period, own.interval.or(common.interval)),
    };
    let replaced = |one: &Condition| own.filters.iter().any(|mine| (mine.on, &mine.key) == (one.on, &one.key));
    let kept = common.filters.iter().filter(|one| !own.alone && !replaced(one));
    Settings { period, interval, filters: kept.chain(&own.filters).cloned().collect() }
}

/// Vrai si l'une de ces conditions peut nommer quelqu'un.
pub fn personal(filters: &[Condition]) -> bool {
    filters.iter().any(|one| names_people(one.on, &one.key))
}

fn conditions(filters: Vec<Condition>) -> Result<Vec<Condition>, String> {
    if filters.len() > MAX_FILTERS {
        return Err(format!("{MAX_FILTERS} conditions au plus, pour le tableau comme pour une tuile."));
    }
    filters.into_iter().map(Condition::checked).collect()
}

impl Settings {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn checked(self) -> Result<Self, String> {
        let period = self.period.map(Period::checked).transpose()?;
        Ok(Self { period, filters: conditions(self.filters)?, ..self })
    }
}

impl Own {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn checked(self) -> Result<Self, String> {
        let period = self.period.map(Period::checked).transpose()?;
        Ok(Self { period, filters: conditions(self.filters)?, ..self })
    }
}

impl Link {
    fn checked(self) -> Result<Self, String> {
        let label = bounded(Some(&self.label), MAX_LABEL_CHARS).ok_or("Écrivez le texte du lien.")?;
        let url = self.url.trim().to_string();
        let lower = url.to_ascii_lowercase();
        let rest = ["https://", "http://", "mailto:"].iter().find_map(|scheme| lower.strip_prefix(scheme));
        if rest.is_none_or(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
            || url.chars().any(|c| c.is_whitespace() || c.is_control())
            || url.chars().count() > MAX_URL_CHARS
        {
            return Err("L'adresse d'un lien commence par https://, http:// ou mailto:, sans espace.".into());
        }
        Ok(Self { label, url, ..self })
    }
}

impl Tile {
    fn checked(self) -> Result<Self, String> {
        if [self.insight.is_some(), self.text.is_some(), self.link.is_some()].iter().filter(|given| **given).count()
            != 1
        {
            return Err("Une tuile montre une analyse, un texte ou un lien, un seul des trois.".into());
        }
        if self.closed {
            return Err("Cette tuile montre l'analyse d'un site qui ne vous est pas ouvert.".into());
        }
        if !matches!(self.width, 2 | 3 | 4 | 6) {
            return Err("La largeur d'une tuile est de 2, 3, 4 ou 6 sixièmes.".into());
        }
        let text = match self.text {
            Some(text) => {
                let text: String = text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
                if text.trim().is_empty() {
                    return Err("Écrivez le texte de la tuile.".into());
                }
                if text.chars().count() > MAX_TEXT_CHARS {
                    return Err(format!("Un texte fait {MAX_TEXT_CHARS} caractères au plus."));
                }
                Some(text)
            }
            None => None,
        };
        // Un texte et un lien n'ont rien à régler.
        let own = if self.insight.is_some() { self.own.checked()? } else { Own::default() };
        Ok(Self { text, own, link: self.link.map(Link::checked).transpose()?, ..self })
    }
}

/// Donne un identifiant à ce qui n'en a pas, et refuse un identifiant mal formé ou pris deux fois.
fn identified<'a>(letter: char, ids: impl Iterator<Item = &'a mut String>) -> Result<(), String> {
    let mut ids: Vec<&mut String> = ids.collect();
    let mut taken = HashSet::new();
    for id in ids.iter().filter(|id| !id.is_empty()) {
        let sound = id.len() <= MAX_ID_CHARS && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !sound || !taken.insert(id.to_string()) {
            let shown: String = id.chars().filter(|c| !c.is_control()).take(MAX_ID_CHARS).collect();
            return Err(format!("L'identifiant « {shown} » est mal formé, ou porté deux fois."));
        }
    }
    let mut free = (1..).map(|n: usize| format!("{letter}{n}")).filter(|id| !taken.contains(id));
    for id in ids.iter_mut().filter(|id| id.is_empty()) {
        **id = free.next().unwrap_or_default();
    }
    Ok(())
}

impl Content {
    /// Borne et normalise un contenu reçu. Le message d'erreur est destiné à l'utilisateur.
    pub fn checked(self) -> Result<Self, String> {
        if self.groups.len() > MAX_GROUPS {
            return Err(format!("{MAX_GROUPS} groupes au plus."));
        }
        if self.tiles().count() > MAX_TILES {
            return Err(format!("{MAX_TILES} tuiles au plus."));
        }
        let settings = self.settings.checked()?;
        let mut groups = self
            .groups
            .into_iter()
            .map(|one| {
                let name = bounded(Some(&one.name), MAX_LABEL_CHARS).unwrap_or_default();
                Ok(Group { name, tiles: one.tiles.into_iter().map(Tile::checked).collect::<Result<_, _>>()?, ..one })
            })
            .collect::<Result<Vec<_>, String>>()?;
        identified('g', groups.iter_mut().map(|one| &mut one.id))?;
        identified('t', groups.iter_mut().flat_map(|one| &mut one.tiles).map(|one| &mut one.id))?;
        let content = Self { settings, groups, ..self };
        if serde_json::to_vec(&content).map_or(usize::MAX, |body| body.len()) > MAX_BYTES {
            return Err("Ce tableau est trop long. Raccourcissez ses textes, ou faites-en deux.".into());
        }
        Ok(content)
    }

    pub fn tiles(&self) -> impl Iterator<Item = &Tile> {
        self.groups.iter().flat_map(|group| &group.tiles)
    }

    pub fn tiles_mut(&mut self) -> impl Iterator<Item = &mut Tile> {
        self.groups.iter_mut().flat_map(|group| &mut group.tiles)
    }

    pub fn tile(&self, id: &str) -> Option<&Tile> {
        self.tiles().find(|tile| tile.id == id)
    }

    /// Analyses montrées, chacune une fois.
    pub fn insights(&self) -> BTreeSet<i64> {
        self.tiles().filter_map(|tile| tile.insight).collect()
    }

    /// Rend aux tuiles fermées ce que `saved` en garde.
    pub fn restored(mut self, saved: &Self) -> Result<Self, String> {
        let known: HashMap<&str, &Tile> = saved.tiles().map(|tile| (tile.id.as_str(), tile)).collect();
        for tile in self.tiles_mut().filter(|tile| tile.closed) {
            let was = known.get(tile.id.as_str()).ok_or("Une tuile fermée a disparu. Rechargez le tableau.")?;
            let (width, height) = (tile.width, tile.height);
            *tile = Tile { width, height, ..(*was).clone() };
        }
        Ok(self)
    }

    /// Tuiles d'analyse nouvelles, ou qui montrent autre chose que dans `saved`.
    pub fn changed<'a>(&'a self, saved: Option<&'a Self>) -> impl Iterator<Item = &'a Tile> {
        let known: HashMap<&str, &Tile> =
            saved.into_iter().flat_map(Self::tiles).map(|tile| (tile.id.as_str(), tile)).collect();
        self.tiles().filter(move |tile| {
            tile.insight.is_some()
                && known.get(tile.id.as_str()).is_none_or(|was| (was.insight, &was.own) != (tile.insight, &tile.own))
        })
    }

    /// Vrai si les deux donnent à lire la même chose : les mêmes analyses, sous les mêmes conditions. Une place, un
    /// texte ou une période n'y changent rien.
    pub fn reads_like(&self, other: &Self) -> bool {
        fn read(content: &Content) -> Vec<(i64, bool, String)> {
            let one =
                |tile: &Tile| Some((tile.insight?, tile.own.alone, serde_json::json!(tile.own.filters).to_string()));
            let mut read: Vec<_> = content.tiles().filter_map(one).collect();
            // Deux tuiles d'une même analyse, sous d'autres conditions, peuvent échanger leurs places.
            read.sort_unstable();
            read
        }
        self.settings.filters == other.settings.filters && read(self) == read(other)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn content(value: Value) -> Content {
        serde_json::from_value(value).unwrap()
    }

    fn on(key: &str, value: &str) -> Value {
        json!({ "on": "session", "key": key, "op": "is", "values": [value] })
    }

    #[test]
    fn a_place_changes_nothing_to_what_is_read() {
        let board = |tiles: Value| content(json!({ "groups": [{ "tiles": tiles }] })).checked().unwrap();
        let tile = |id: &str, value: &str| json!({ "id": id, "insight": 7, "own": { "filters": [on("os", value)] } });
        let here = board(json!([tile("t1", "iOS"), tile("t2", "Android"), { "id": "t3", "text": "Bonjour" }]));
        assert!(here.reads_like(&board(json!([tile("t2", "Android"), tile("t1", "iOS")]))), "deux tuiles échangées");
        assert!(!here.reads_like(&board(json!([tile("t1", "iOS"), tile("t2", "Linux")]))), "une autre condition");
        assert!(!here.reads_like(&board(json!([tile("t1", "iOS")]))), "une tuile de moins");
    }

    #[test]
    fn a_board_is_bounded_and_named() {
        let board = content(json!({ "groups": [
            { "name": "  Ventes ", "tiles": [{ "insight": 7 }, { "id": "t1", "text": "# Bonjour" }] },
            { "tiles": [{ "link": { "label": "Le site", "url": "https://exemple.fr" } }] },
        ] }))
        .checked()
        .unwrap();
        let ids: Vec<&str> = board.tiles().map(|tile| tile.id.as_str()).collect();
        assert_eq!(ids, ["t2", "t1", "t3"], "un identifiant donné n'est jamais repris");
        assert_eq!((board.groups[0].name.as_str(), board.groups[1].id.as_str()), ("Ventes", "g2"));
        assert_eq!((board.groups[0].tiles[0].width, board.insights().len()), (3, 1));
        assert_eq!(content(json!(board)), board, "elle se relit telle qu'écrite");

        let refused = |tile: Value| content(json!({ "groups": [{ "tiles": [tile] }] })).checked().unwrap_err();
        assert!(refused(json!({})).contains("un seul des trois"));
        assert!(refused(json!({ "insight": 1, "text": "x" })).contains("un seul des trois"));
        assert!(refused(json!({ "insight": 1, "width": 5 })).contains("largeur"));
        assert!(refused(json!({ "text": " \n " })).contains("Écrivez"));
        assert!(refused(json!({ "text": "é".repeat(2001) })).contains("2000 caractères"));
        assert!(refused(json!({ "id": "a b", "insight": 1 })).contains("mal formé"));
        assert!(refused(json!({ "insight": 1, "closed": true })).contains("pas ouvert"));
        for url in ["javascript:alert(1)", "https://", "https:///x", "//exemple.fr", "https://a b", "data:text/html,x"]
        {
            assert!(refused(json!({ "link": { "label": "x", "url": url } })).contains("https://"), "{url}");
        }
        let many = |count: usize| content(json!({ "groups": [{ "tiles": vec![json!({ "insight": 1 }); count] }] }));
        assert!(many(50).checked().is_ok() && many(51).checked().is_err());
        let long = vec![json!({ "text": "x".repeat(2000) }); 30];
        assert!(content(json!({ "groups": [{ "tiles": long }] })).checked().unwrap_err().contains("trop long"));
        assert!(serde_json::from_value::<Content>(json!({ "groups": [], "couleur": "bleu" })).is_err());
    }

    #[test]
    fn a_tile_has_the_last_word() {
        let common: Settings = serde_json::from_value(
            json!({ "period": "90d", "interval": "week", "filters": [on("channel", "1"), on("os", "iOS")] }),
        )
        .unwrap();
        let own = |value: Value| compose(&common, &serde_json::from_value(value).unwrap());
        assert_eq!(own(json!({})), common);
        let year = own(json!({ "period": "12m" }));
        assert_eq!((year.interval, year.filters.len()), (None, 2), "le pas du tableau allait avec sa période");
        assert_eq!(own(json!({ "interval": "day" })).interval, Some(Interval::Day));
        let phones = own(json!({ "filters": [on("os", "Android")] }));
        assert_eq!(phones.filters.iter().map(|one| one.values[0].as_str()).collect::<Vec<_>>(), ["1", "Android"]);
        let alone = own(json!({ "alone": true, "filters": [on("lang", "fr")] }));
        assert_eq!((alone.filters.len(), alone.period), (1, common.period));
        let named = json!([{ "on": "person", "key": "email", "op": "set" }]);
        assert!(personal(&serde_json::from_value::<Vec<_>>(named).unwrap()) && !personal(&common.filters));
    }

    #[test]
    fn a_closed_tile_comes_back_untouched() {
        let saved = content(json!({ "groups": [{ "id": "g1", "tiles": [
            { "id": "a", "insight": 7, "own": { "alone": true } }, { "id": "b", "insight": 8 },
        ] }] }));
        let sent = content(json!({ "groups": [{ "id": "g1", "tiles": [
            { "id": "b", "insight": 8, "width": 6 }, { "id": "a", "closed": true, "width": 2 }, { "id": "c", "insight": 9 },
        ] }] }));
        let kept = sent.restored(&saved).unwrap().checked().unwrap();
        let tile = kept.tile("a").unwrap();
        assert_eq!((tile.insight, tile.own.alone, tile.width, tile.closed), (Some(7), true, 2, false));
        let changed: Vec<&str> = kept.changed(Some(&saved)).map(|tile| tile.id.as_str()).collect();
        assert_eq!(changed, ["c"], "déplacer ou élargir une tuile ne change pas ce qu'elle montre");
        assert_eq!(kept.changed(None).count(), 3);
        let unknown = content(json!({ "groups": [{ "tiles": [{ "id": "z", "closed": true }] }] }));
        assert!(unknown.restored(&saved).is_err());
    }
}
