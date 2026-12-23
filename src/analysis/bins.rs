//! Tranches de nombres : celles d'une répartition, que la base remplit à peu près autant l'une que l'autre, et celles d'un
//! histogramme, toutes de même largeur. Leurs bornes sont des nombres ronds.
//!
//! Une tranche s'écrit `10|20` : de 10 compris à 20 exclu. `|10` est tout ce qui est en dessous, `20|` tout ce qui suit.

use serde::Serialize;
use utoipa::ToSchema;

/// Tranches d'un histogramme, au plus, avant et après celles qui réunissent les extrêmes.
const MOST: f64 = 20.0;
/// Tranches de plus, à chaque bout, pour montrer aussi les extrêmes quand ils sont tout près.
const MORE: usize = 2;
/// En combien de fractions se lit une part : une borne s'arrondit à une fraction près, avant ou après.
pub const SLOTS: i64 = 8;

/// Une tranche d'un histogramme.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, ToSchema)]
#[schema(as = HistogramBin)]
pub struct Slice {
    /// Borne comprise ; null : tout ce qui est en dessous.
    pub from: Option<f64>,
    /// Borne exclue ; null : tout ce qui suit.
    pub to: Option<f64>,
    pub count: u64,
}

/// Puissance de dix juste en dessous.
fn magnitude(number: f64) -> f64 {
    10f64.powi(number.log10().floor() as i32)
}

/// Multiple de `unit` le plus proche, sans les décimales parasites d'un calcul binaire.
fn round_to(number: f64, unit: f64) -> f64 {
    let rounded = if unit < 1.0 {
        (number * (1.0 / unit).round()).round() / (1.0 / unit).round()
    } else {
        (number / unit).round() * unit
    };
    // Pas de zéro négatif : il s'écrirait « -0 ».
    rounded + 0.0
}

/// Un nombre, et combien de fois il vient.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mass {
    pub value: f64,
    pub count: i64,
}

/// Le nombre où s'arrête une part égale de tous les autres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub own: Mass,
    /// Combien il y en a jusqu'à lui, lui compris.
    pub upto: i64,
    /// Ses voisins, s'il en a.
    pub before: Option<Mass>,
    pub after: Option<Mass>,
    /// Les nombres où s'arrêtent la fraction de part juste avant, et la suivante.
    pub sooner: f64,
    pub later: f64,
}

/// Le nombre le plus rond au-dessus de `low`, jusqu'à `high` compris.
fn roundest(low: f64, high: f64) -> f64 {
    let mut unit = magnitude(high - low) * 10.0;
    for _ in 0..12 {
        let round = round_to((high / unit + 1e-9).floor() * unit, unit);
        if round > low && round <= high {
            return round;
        }
        unit /= 10.0;
    }
    high
}

/// Une borne à choisir : le nombre le plus rond au-dessus de `low`, jusqu'à `high` compris.
struct Opening {
    low: f64,
    high: f64,
    /// Combien de nombres la précèdent, en `parts` de tous : la part voulue, ou juste avant ou après un nombre qui revient
    /// si souvent que la borne ne peut pas s'en écarter.
    place: i64,
    fixed: bool,
}

/// Bornes rondes qui partagent `total` nombres en parts à peu près égales. `marks` : où s'arrête chaque part, sauf la
/// dernière.
pub fn cuts(marks: &[Mark], total: i64) -> Vec<f64> {
    let parts = marks.len() as i64 + 1;
    let mut opened: Vec<Opening> = Vec::with_capacity(marks.len());
    for (rank, mark) in marks.iter().enumerate() {
        let wanted = (rank as i64 + 1) * total;
        let far = |count: i64| (count * parts - wanted).abs();
        let below = mark.upto - mark.own.count;
        // Avant ce nombre ou après lui, selon ce qui approche le plus la part voulue ; rien ne s'ouvre au plus petit.
        let (low, high, place) = if below > 0 && far(below) <= far(mark.upto) {
            (mark.before, Some(mark.own), below)
        } else if below > 0 || far(mark.upto) <= far(0) {
            (Some(mark.own), mark.after, mark.upto)
        } else {
            (None, None, 0)
        };
        let Some((low, high)) = low.zip(high) else { continue };
        let one = if low.count.max(high.count) * parts * 4 > total {
            Opening { low: low.value, high: high.value, place: place * parts, fixed: true }
        } else {
            Opening { low: mark.sooner, high: mark.later, place: wanted, fixed: false }
        };
        // Deux bornes trop proches ne laisseraient presque rien entre elles : celle qui isole un nombre fréquent reste.
        match opened.last_mut() {
            Some(last) if (one.place - last.place) * 4 < total => {
                if one.fixed && !last.fixed {
                    *last = one;
                }
            }
            _ => opened.push(one),
        }
    }
    opened.iter().map(|one| roundest(one.low, one.high)).collect()
}

/// Nom de chaque tranche que font ces bornes, la première étant tout ce qui est en dessous d'elles.
pub fn names(cuts: &[f64]) -> Vec<String> {
    let bound = |rank: usize| cuts.get(rank).map(f64::to_string).unwrap_or_default();
    (0..=cuts.len())
        .map(|rank| format!("{}|{}", rank.checked_sub(1).map(bound).unwrap_or_default(), bound(rank)))
        .collect()
}

/// Bornes d'une tranche, d'après son nom ; None si ce n'en est pas un.
pub fn bounds(name: &str) -> Option<(Option<f64>, Option<f64>)> {
    let (from, to) = name.split_once('|')?;
    let read = |text: &str| match text {
        "" => Some(None),
        _ => text.parse::<f64>().ok().filter(|number| number.is_finite()).map(Some),
    };
    let (from, to) = (read(from)?, read(to)?);
    from.zip(to).is_none_or(|(from, to)| from < to).then_some((from, to))
}

/// Bornes d'un histogramme, de même largeur, entre les deux nombres qui laissent de côté les plus rares. `whole` : tous les
/// nombres sont entiers.
pub fn edges(low: f64, high: f64, whole: bool) -> Vec<f64> {
    let size = high.abs().max(low.abs());
    let ideal = match (whole, high > low) {
        (true, _) => ((high - low) / (MOST - 1.0)).max(1.0),
        (false, true) => ((high - low) / (MOST - 1.0)).max(size * 1e-9),
        // Tous pareils : le centième de ce nombre.
        (false, false) => (if size > 0.0 { size } else { 100.0 }) / 100.0,
    };
    let unit = magnitude(ideal);
    let width = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|n| n * unit)
        .find(|width| *width >= ideal * (1.0 - 1e-9))
        .unwrap_or(10.0 * unit);
    // Une division tombe parfois juste sous l'entier : les bornes se jugent telles qu'elles s'écrivent.
    let bound = |rank: f64| round_to(rank * width, unit);
    let mut first = (low / width).floor();
    if bound(first + 1.0) <= low {
        first += 1.0;
    } else if bound(first) > low {
        first -= 1.0;
    }
    let mut out = vec![bound(first)];
    while out[out.len() - 1] <= high && out.len() <= MOST as usize + 2 {
        out.push(bound(first + out.len() as f64));
    }
    out
}

/// Les mêmes, avec quelques tranches de plus si elles suffisent à contenir le plus petit nombre, ou le plus grand.
pub fn stretched(mut edges: Vec<f64>, least: f64, most: f64) -> Vec<f64> {
    let [first, second, ..] = edges[..] else { return edges };
    let (width, last) = (second - first, edges[edges.len() - 1]);
    let bound = |from: f64, rank: usize| round_to(from + rank as f64 * width, magnitude(width * 1.000_001));
    if let Some(count) = (1..=MORE).find(|count| most >= last && most < bound(last, *count)) {
        edges.extend((1..=count).map(|rank| bound(last, rank)));
    }
    let under = |rank: usize| round_to(first - rank as f64 * width, magnitude(width * 1.000_001));
    if let Some(count) = (1..=MORE).find(|count| least < first && least >= under(*count)) {
        edges.splice(0..0, (1..=count).rev().map(under));
    }
    edges
}

/// Réunit chaque tranche de moins de `few` nombres à ses voisines, vides comprises.
pub fn gathered(bins: Vec<Slice>, few: u64) -> Vec<Slice> {
    let mut out: Vec<Slice> = Vec::new();
    let mut open: Option<Slice> = None;
    for bin in bins {
        let one = match open.take() {
            Some(before) => Slice { from: before.from, to: bin.to, count: before.count + bin.count },
            None => bin,
        };
        if one.count < few { open = Some(one) } else { out.push(one) }
    }
    if let (Some(rest), Some(last)) = (open, out.last_mut()) {
        (last.to, last.count) = (rest.to, last.count + rest.count);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les tranches de ces nombres, et combien il y en a dans chacune.
    fn cut(numbers: &[(f64, i64)], wanted: i64) -> Vec<(String, i64)> {
        let mut masses: Vec<Mass> = Vec::new();
        let mut sorted = numbers.to_vec();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (value, count) in sorted {
            match masses.last_mut() {
                Some(last) if last.value == value => last.count += count,
                _ => masses.push(Mass { value, count }),
            }
        }
        let total: i64 = masses.iter().map(|one| one.count).sum();
        let stop = |slot: i64| {
            let mut upto = 0;
            let rank = masses.iter().position(|one| {
                upto += one.count;
                upto * wanted * SLOTS >= slot * total
            })?;
            Some((rank, upto))
        };
        let mark = |part: i64| {
            let (rank, upto) = stop(part * SLOTS)?;
            let near = |slot: i64| stop(part * SLOTS + slot).map(|(rank, _)| masses[rank].value);
            let before = rank.checked_sub(1).map(|rank| masses[rank]);
            let after = masses.get(rank + 1).copied();
            Some(Mark { own: masses[rank], upto, before, after, sooner: near(-1)?, later: near(1)? })
        };
        let cuts = cuts(&(1..wanted).filter_map(mark).collect::<Vec<_>>(), total);
        let within = |from: Option<f64>, to: Option<f64>| {
            let kept = masses.iter().filter(|one| from.is_none_or(|from| one.value >= from));
            kept.filter(|one| to.is_none_or(|to| one.value < to)).map(|one| one.count).sum()
        };
        let names = names(&cuts);
        names.into_iter().map(|name| (name.clone(), bounds(&name).map_or(0, |(from, to)| within(from, to)))).collect()
    }

    #[track_caller]
    fn cuts_as(numbers: &[(f64, i64)], wanted: i64, expected: &[(&str, i64)]) {
        let found = cut(numbers, wanted);
        assert_eq!(found.iter().map(|(name, count)| (name.as_str(), *count)).collect::<Vec<_>>(), expected);
    }

    #[test]
    fn cuts_are_round_and_share_evenly() {
        let each = |list: &[f64]| list.iter().map(|one| (*one, 1)).collect::<Vec<_>>();
        let spread: Vec<(f64, i64)> = (0..1000).map(|n| (f64::from(n) * 0.37 + 0.13, 1)).collect();
        cuts_as(&spread, 4, &[("|100", 270), ("100|190", 244), ("190|280", 243), ("280|", 243)]);
        cuts_as(
            &each(&[2020.0, 2024.0, 2025.0, 2026.0]),
            4,
            &[("|2024", 1), ("2024|2025", 1), ("2025|2026", 1), ("2026|", 1)],
        );
        cuts_as(&[(-30.0, 5), (0.0, 5), (30.0, 5)], 3, &[("|0", 5), ("0|30", 5), ("30|", 5)]);
        cuts_as(&[(7.0, 12)], 4, &[("|", 12)]);
    }

    /// Un prix qui revient souvent reste du bon côté de la borne ronde qui le sépare des autres.
    #[test]
    fn a_frequent_number_stays_on_its_side() {
        cuts_as(&[(9.99, 30), (19.99, 70)], 3, &[("|10", 30), ("10|", 70)]);
        cuts_as(&[(19.9, 40), (39.9, 40), (59.9, 40)], 3, &[("|30", 40), ("30|50", 40), ("50|", 40)]);
        cuts_as(&[(19.0, 30), (49.0, 30), (96.0, 30)], 3, &[("|40", 30), ("40|90", 30), ("90|", 30)]);
        cuts_as(&[(19.0, 40), (96.0, 60)], 5, &[("|90", 40), ("90|", 60)]);
        cuts_as(&[(1.0, 50), (2.0, 30), (9.5, 20)], 2, &[("|2", 50), ("2|", 50)]);
    }

    /// Loin des autres, un groupe serré se partage quand même : une borne s'arrondit d'après les nombres qui l'entourent.
    #[test]
    fn a_tight_group_is_shared_too() {
        let from = |start: f64, step: f64, count: i64| (0..count).map(move |n| (start + n as f64 * step, 1));
        let with_zero = |rest: Vec<(f64, i64)>| std::iter::once((0.0, 1)).chain(rest).collect::<Vec<_>>();
        let even = |numbers: &[(f64, i64)], wanted: i64| {
            let (found, total) = (cut(numbers, wanted), numbers.iter().map(|one| one.1).sum::<i64>());
            assert_eq!(found.len() as i64, wanted, "{found:?}");
            // Un huitième de part à chaque bout, et le nombre qui tombe juste sur la borne.
            let near = |count: i64| (count * wanted - total).abs() * 4 <= total + 4 * wanted;
            assert!(found.iter().all(|one| near(one.1)), "{found:?}");
        };
        even(&with_zero(from(36.5, 0.04, 60).collect()), 2);
        even(&with_zero(from(1010.0, 1.0, 80).collect()), 2);
        even(&with_zero(from(20_260_000.0, 3.0, 70).collect()), 2);
        even(&from(1.0, 0.4, 50).chain(from(1040.0, 0.7, 60)).collect::<Vec<_>>(), 3);
        for wanted in 2..=20 {
            even(&from(-3.0, 0.017, 700).collect::<Vec<_>>(), wanted);
            even(&(1..900).map(|n| (f64::from(n).powi(3), 1)).collect::<Vec<_>>(), wanted);
        }
    }

    /// Le plus petit nombre, ou le plus grand, peut en faire l'essentiel : les autres s'en séparent quand même.
    #[test]
    fn a_number_that_prevails_stands_alone() {
        let few = |from: i64, step: i64, count: i64| (0..count).map(move |n| ((from + n * step) as f64, 1));
        let least: Vec<_> = std::iter::once((1.0, 80)).chain(few(2, 1, 20)).collect();
        assert_eq!(cut(&least, 2), [("|2".into(), 80), ("2|".into(), 20)]);
        let most: Vec<_> = std::iter::once((100.0, 80)).chain(few(0, 5, 20)).collect();
        assert_eq!(cut(&most, 2), [("|100".into(), 20), ("100|".into(), 80)]);
        let zeros: Vec<_> = std::iter::once((0.0, 60)).chain(few(5, 5, 40)).collect();
        let found = cut(&zeros, 5);
        assert_eq!((found[0].1, found.len()), (60, 3), "{found:?}");
        // Les deux ou trois qui le suivent ne font pas une tranche à eux seuls.
        let zeros: Vec<_> = std::iter::once((0.0, 58)).chain(few(5, 5, 42)).collect();
        let found = cut(&zeros, 5);
        assert_eq!((found[0].1, found.len()), (58, 3), "{found:?}");
    }

    #[test]
    fn names_read_back() {
        assert_eq!(names(&[10.0, 20.5]), ["|10", "10|20.5", "20.5|"]);
        assert_eq!(names(&[]), ["|"]);
        for cuts in [vec![], vec![0.1, 0.3], vec![-5.0, 0.0, 1e21]] {
            for name in names(&cuts) {
                let (from, to) = bounds(&name).unwrap();
                let own: Vec<f64> = from.into_iter().chain(to).collect();
                assert!(names(&own).contains(&name), "{name}");
            }
        }
        assert!(["", "10", "a|b", "20|10", "NaN|", "|inf"].iter().all(|name| bounds(name).is_none()));
    }

    #[test]
    fn edges_have_one_width() {
        assert_eq!(edges(1.0, 6.0, true), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0], "un entier par tranche");
        assert_eq!(edges(3.0, 3.0, true), [3.0, 4.0]);
        assert_eq!(edges(0.0, 95.0, true).len(), 21);
        assert_eq!(edges(0.0, 1.0, false)[..3], [0.0, 0.1, 0.2]);
        assert_eq!(edges(-12.0, 230.0, false)[..3], [-20.0, 0.0, 20.0]);
        assert_eq!(edges(12.5, 12.5, false), [12.4, 12.6], "une seule valeur a une tranche à sa mesure");
        assert_eq!((edges(19.9, 19.9, false), edges(0.0, 0.0, false)), (vec![19.8, 20.0], vec![0.0, 1.0]));
        assert_eq!(edges(500.0, 500.0, true), [500.0, 501.0]);
        let all = [
            [(0.0, 0.0), (5.5, 5.5), (0.001, 0.0011), (1e9, 1e9 + 3.0), (-3.0, 1e6), (17.0, 18.0), (0.0, 1.9)],
            [(19.9, 19.9), (0.1, 0.3), (2.8, 3.0), (7.25, 7.25), (0.0005, 0.0005), (-12.0, 230.0), (-0.3, -0.1)],
        ];
        for (low, high) in all.into_iter().flatten() {
            let edges = edges(low, high, false);
            assert!(edges.len() >= 2 && edges.len() <= 22, "{low} {high} : {}", edges.len());
            assert!(edges[0] <= low && low < edges[1], "le plus petit est dans la première : {low} {high} : {edges:?}");
            let last = edges.len() - 1;
            assert!(edges[last - 1] <= high && high < edges[last], "et le plus grand dans la dernière : {edges:?}");
            assert!(edges.windows(2).all(|pair| pair[0] < pair[1]), "{edges:?}");
        }
    }

    #[test]
    fn near_extremes_get_a_bin_of_their_own() {
        let edges = || edges(2.0, 9.0, true);
        assert_eq!(edges(), [2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
        let whole = stretched(edges(), 1.0, 11.0);
        assert_eq!((whole[0], whole[whole.len() - 1], whole.len()), (1.0, 12.0, 12));
        assert_eq!(stretched(edges(), 2.0, 9.0), edges());
        assert_eq!(stretched(edges(), -50.0, 4000.0), edges(), "un extrême lointain n'écrase pas les autres");
        assert_eq!(stretched(vec![0.1, 0.2, 0.3], 0.0, 0.45), [0.0, 0.1, 0.2, 0.3, 0.4, 0.5]);
    }
}
