//! Ce qui distingue ceux qui vont au bout d'un entonnoir de ceux qui s'arrêtent en chemin.
//!
//! Un écart se montre s'il est grand assez pour compter, et si le hasard seul ne le donnerait pas. Le test est exact
//! (Fisher) : il vaut aussi pour de petits groupes. Plus on compare de choses, plus il est exigeant, sans quoi en essayer
//! mille donnerait toujours des « découvertes ».

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Visites ou personnes qu'il faut de chaque côté, et chez qui un geste doit se voir pour être comparé.
pub const FEWEST: u64 = 10;
/// Écarts rendus, au plus.
pub const MOST_LINES: usize = 50;
/// Écart entre les deux parts, au moins : un cinquantième, soit deux points.
const GAP: u128 = 50;
/// Chance qu'aurait le hasard de donner un tel écart, au plus : pour un seul, et pour l'ensemble de ceux qu'on essaie.
const LEVEL: f64 = 0.001;
const FAMILY: f64 = 0.05;

/// Ce qu'on compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ContrastAmong)]
pub enum Among {
    /// Les pages vues et les événements faits en chemin.
    #[default]
    Actions,
    /// La visite où l'on entre : canal, appareil, langue, campagne, page d'entrée…
    Visit,
    /// Les propriétés des personnes reconnues.
    Person,
    /// Les propriétés d'un événement fait en chemin, que nomme `event`.
    Event,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = ContrastOn)]
pub enum On {
    /// Page vue en chemin.
    Page,
    /// Événement fait en chemin.
    Event,
    /// Trait de la visite où l'on entre, dont `key` est le nom.
    Session,
    /// Propriété de la personne, dont `key` est le nom.
    Person,
    /// Propriété de l'événement choisi, dont `key` est le nom.
    Property,
}

/// Ce qui se voit plus souvent d'un côté que de l'autre.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[schema(as = ContrastLine)]
pub struct Line {
    pub on: On,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub value: String,
    /// Combien l'ont, parmi ceux qui vont au bout.
    pub done: u64,
    /// Combien l'ont, parmi ceux qui s'arrêtent en chemin.
    pub lost: u64,
}

/// Ce qui distingue ceux qui vont au bout.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Contrast {
    /// Combien vont au bout, et combien s'arrêtent en chemin. Sous dix d'un côté, rien ne se compare.
    pub done: u64,
    pub lost: u64,
    /// Combien sont entrés trop récemment pour avoir eu tout leur délai : même au bout, ils ne se comparent pas. Null sans
    /// délai.
    pub recent: Option<u64>,
    /// Combien de pages, d'événements ou de valeurs ont été comparés.
    pub compared: u64,
    /// Du plus grand écart au plus petit, cinquante au plus.
    pub lines: Vec<Line>,
}

impl Contrast {
    /// Garde de `found` les écarts qui ne doivent rien au hasard.
    pub fn new(done: u64, lost: u64, found: Vec<Line>) -> Self {
        let compared = found.len() as u64;
        let level = LEVEL.min(FAMILY / compared.max(1) as f64);
        let gap = |line: &Line| line.done as f64 / done as f64 - line.lost as f64 / lost as f64;
        // En nombres entiers : deux points tout juste en sont deux.
        let wide = |line: &Line| {
            let apart = (u128::from(line.done) * u128::from(lost)).abs_diff(u128::from(line.lost) * u128::from(done));
            apart * GAP >= u128::from(done) * u128::from(lost)
        };
        let mut lines: Vec<Line> = found;
        lines.retain(|line| wide(line) && chance((line.done, line.lost), (done, lost)) < level);
        // De deux valeurs qui se partagent tout le monde, l'une dit déjà l'autre : reste celle de ceux qui vont au bout. Un
        // événement refait peut porter les deux : son compte ne prouve pas un partage.
        let told: Vec<bool> = lines
            .iter()
            .map(|line| {
                let whole = |other: &Line| line.done + other.done == done && line.lost + other.lost == lost;
                let one = matches!(line.on, On::Session | On::Person);
                let same = |other: &Line| one && (line.on, &line.key) == (other.on, &other.key);
                gap(line) < 0.0 && lines.iter().any(|other| same(other) && whole(other))
            })
            .collect();
        let mut told = told.into_iter();
        lines.retain(|_| !told.next().unwrap_or_default());
        lines.sort_by(|a, b| gap(b).abs().total_cmp(&gap(a).abs()).then_with(|| a.value.cmp(&b.value)));
        lines.truncate(MOST_LINES);
        Self { done, lost, recent: None, compared, lines }
    }
}

/// Logarithme de `n!`.
fn ln_factorial(n: u64) -> f64 {
    if n < 16 {
        return (2..=n).map(|k| (k as f64).ln()).sum();
    }
    let n = n as f64;
    let inverse = 1.0 / n;
    let series = inverse * (1.0 / 12.0 - inverse * inverse * (1.0 / 360.0 - inverse * inverse / 1260.0));
    n * n.ln() - n + 0.5 * (std::f64::consts::TAU * n).ln() + series
}

/// Chance qu'un écart au moins aussi grand vienne du hasard : `with` ont le trait, sur `of`, d'un côté et de l'autre.
/// Le double de la queue du côté observé.
fn chance(with: (u64, u64), of: (u64, u64)) -> f64 {
    let ((a, c), (n, m)) = (with, of);
    let k = a + c;
    let choose = |n: u64, k: u64| ln_factorial(n) - ln_factorial(k) - ln_factorial(n - k);
    let more = a as f64 * m as f64 >= c as f64 * n as f64;
    // Du côté observé, un de plus d'un côté est un de moins de l'autre : les deux queues se lisent pareil.
    let (mut x, mut y, n, m) = if more { (a, c, n, m) } else { (c, a, m, n) };
    let mut term = (choose(n, x) + choose(m, y) - choose(n + m, k)).exp();
    let mut tail = term;
    while y > 0 && x < n {
        term *= ((n - x) as f64 * y as f64) / ((x + 1) as f64 * (m - y + 1) as f64);
        (x, y) = (x + 1, y - 1);
        tail += term;
        if term < tail * 1e-12 {
            break;
        }
    }
    (2.0 * tail).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(value: &str, done: u64, lost: u64) -> Line {
        Line { on: On::Page, key: None, value: value.into(), done, lost }
    }

    #[test]
    fn the_test_is_exact() {
        // Valeurs de la loi hypergéométrique, comptées à la main : 8 sur 10 contre 1 sur 6, le thé de Fisher.
        let near =
            |found: f64, wanted: f64| assert!((found - wanted).abs() < 1e-9 * wanted.max(1e-3), "{found} {wanted}");
        near(chance((8, 1), (10, 6)), 2.0 * (45.0 * 6.0 + 10.0) / 11440.0);
        near(chance((1, 8), (6, 10)), 2.0 * (45.0 * 6.0 + 10.0) / 11440.0);
        near(chance((4, 0), (4, 4)), 2.0 / 70.0);
        near(chance((3, 1), (4, 4)), 2.0 * 17.0 / 70.0);
        near(chance((5, 5), (10, 10)), 1.0);
        near(chance((0, 0), (10, 10)), 1.0);
        near(chance((10, 10), (10, 10)), 1.0);
        // Autant qu'une somme directe, même pour de grands nombres.
        let direct = |a: u64, c: u64, n: u64, m: u64| {
            let choose = |n: u64, k: u64| (1..=k).map(|i| ((n - k + i) as f64 / i as f64).ln()).sum::<f64>();
            let terms =
                (a..=(a + c).min(n)).map(|x| (choose(n, x) + choose(m, a + c - x) - choose(n + m, a + c)).exp());
            2.0 * terms.sum::<f64>()
        };
        for (a, c, n, m) in [(300, 200, 1000, 1000), (40, 900, 300, 9000), (17, 3, 25, 30)] {
            let (found, wanted) = (chance((a, c), (n, m)), direct(a, c, n, m));
            assert!((found / wanted - 1.0).abs() < 1e-8, "{found} {wanted}");
        }
        assert!(chance((600_000, 100), (1_000_000, 1_000_000)) >= 0.0);
    }

    #[test]
    fn only_what_chance_would_not_give_is_kept() {
        let found = vec![
            line("/tarifs", 62, 130),
            line("/aide", 20, 104),
            line("/blog", 30, 160),
            line("/contact", 12, 2),
            line("/rare", 3, 1),
        ];
        let kept = Contrast::new(200, 1000, found);
        assert_eq!((kept.done, kept.lost, kept.compared), (200, 1000, 5));
        assert_eq!(kept.lines.iter().map(|one| one.value.as_str()).collect::<Vec<_>>(), ["/tarifs", "/contact"]);
        // Significatif, mais trop petit pour compter.
        assert!(Contrast::new(1_000_000, 1_000_000, vec![line("/a", 510_000, 500_000)]).lines.is_empty());
        assert_eq!(Contrast::new(1_000_000, 1_000_000, vec![line("/a", 530_000, 500_000)]).lines.len(), 1);
        assert_eq!(Contrast::new(1500, 1500, vec![line("/a", 45, 15)]).lines.len(), 1, "deux points, tout juste");
        assert!(Contrast::new(1500, 1500, vec![line("/a", 44, 15)]).lines.is_empty());
    }

    #[test]
    fn a_trait_with_two_values_is_said_once() {
        let device = |key: &str, value: &str, done, lost| Line {
            on: On::Session,
            key: Some(key.into()),
            ..line(value, done, lost)
        };
        let kept = Contrast::new(
            200,
            1000,
            vec![
                device("device", "1", 150, 400),
                device("device", "2", 50, 600),
                device("os", "Linux", 50, 600),
                device("lang", "fr", 60, 700),
                device("lang", "en", 130, 200),
            ],
        );
        let said: Vec<_> = kept.lines.iter().map(|one| one.value.as_str()).collect();
        assert_eq!((kept.compared, said), (5, vec!["en", "fr", "1", "Linux"]));
        let offer = |value: &str, done, lost| Line { on: On::Property, ..device("offre", value, done, lost) };
        let kept = Contrast::new(20, 100, vec![offer("or", 15, 10), offer("argent", 5, 90)]);
        assert_eq!(kept.lines.len(), 2, "un événement refait porte parfois les deux");
    }

    #[test]
    fn trying_many_things_does_not_find_any() {
        // Deux mille pages vues au hasard, sans lien avec l'issue.
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut dice = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as f64 / u64::MAX as f64
        };
        let mut wrong = 0;
        for _ in 0..20 {
            let found = (0..2000).map(|page| {
                let part = 0.01 + 0.3 * dice();
                let mut count = |of: u64| (0..of).filter(|_| dice() < part).count() as u64;
                line(&page.to_string(), count(150), count(400))
            });
            wrong += Contrast::new(150, 400, found.collect()).lines.len();
        }
        assert!(wrong <= 4, "{wrong} écarts qui n'en sont pas, sur vingt lectures");
    }
}
