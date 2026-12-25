//! Durées réunies au fil d'une lecture, sans que leur nombre fasse grandir la mémoire : exactes tant qu'elles sont peu,
//! puis à deux pour cent près.

/// Écart relatif entre deux tranches, une fois passé le nombre gardé exactement.
const STEP: f64 = 1.02;

/// Largeurs de tranche qui se lisent, en secondes.
const WIDTHS: [u64; 24] = [
    1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10_800, 21_600, 43_200, 86_400, 172_800, 604_800,
    1_209_600, 2_592_000, 5_184_000, 7_776_000,
];
/// Tranches d'un histogramme, au plus, avant celle qui réunit la fin.
const MOST_BINS: u64 = 20;

#[derive(Debug, Clone, Default)]
pub struct Spread {
    exact: Vec<u32>,
    /// Durées gardées exactement, au plus.
    limit: usize,
    coarse: Vec<u32>,
    count: u64,
    sum: f64,
}

/// Une tranche d'un histogramme, en secondes ; `to` null : et au-delà.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
pub struct Bin {
    pub from: u64,
    /// Borne exclue.
    pub to: Option<u64>,
    pub count: u64,
}

fn rank_of(seconds: u32) -> usize {
    (f64::from(seconds) + 1.0).log(STEP) as usize
}

/// Milieu d'une tranche.
fn value_of(rank: usize) -> f64 {
    (STEP.powf(rank as f64 + 0.5) - 1.0).round()
}

impl Spread {
    pub fn new(limit: usize) -> Self {
        Self { limit, ..Self::default() }
    }

    pub fn add(&mut self, seconds: u64) {
        let seconds = u32::try_from(seconds).unwrap_or(u32::MAX);
        self.count += 1;
        self.sum += f64::from(seconds);
        if self.coarse.is_empty() && self.exact.len() < self.limit {
            self.exact.push(seconds);
            return;
        }
        for seconds in std::mem::take(&mut self.exact).into_iter().chain([seconds]) {
            self.gather(rank_of(seconds), 1);
        }
    }

    fn gather(&mut self, rank: usize, count: u32) {
        if self.coarse.len() <= rank {
            self.coarse.resize(rank + 1, 0);
        }
        self.coarse[rank] += count;
    }

    /// Réunit les durées d'une autre lecture aux siennes.
    pub fn merge(&mut self, other: &Self) {
        let (count, sum) = (self.count + other.count, self.sum + other.sum);
        if !other.coarse.is_empty() {
            for seconds in std::mem::take(&mut self.exact) {
                self.gather(rank_of(seconds), 1);
            }
            other.coarse.iter().enumerate().for_each(|(rank, count)| self.gather(rank, *count));
        }
        other.exact.iter().for_each(|seconds| self.add(u64::from(*seconds)));
        (self.count, self.sum) = (count, sum);
    }

    pub fn average(&self) -> Option<f64> {
        (self.count > 0).then_some(self.sum / self.count as f64)
    }

    /// Les durées, de la plus courte à la plus longue, et combien de fois chacune.
    fn sorted(&self) -> Vec<(f64, u64)> {
        let mut exact = self.exact.clone();
        exact.sort_unstable();
        let coarse = self.coarse.iter().enumerate().filter(|(_, count)| **count > 0);
        exact
            .into_iter()
            .map(|seconds| (f64::from(seconds), 1))
            .chain(coarse.map(|(rank, count)| (value_of(rank), u64::from(*count))))
            .collect()
    }

    /// Durée sous laquelle se trouve cette part des autres. Entre deux durées, leur milieu.
    pub fn quantile(&self, part: f64) -> Option<f64> {
        if self.count == 0 {
            return None;
        }
        let sorted = self.sorted();
        let at = |rank: u64| {
            let mut seen = 0;
            sorted
                .iter()
                .find(|(_, count)| {
                    seen += count;
                    seen > rank
                })
                .map_or(0.0, |(seconds, _)| *seconds)
        };
        let place = part * (self.count - 1) as f64;
        let (low, high) = (at(place.floor() as u64), at(place.ceil() as u64));
        Some(low + (high - low) * place.fract())
    }

    /// Histogramme : des tranches de même largeur, que l'on sait lire, et une dernière pour les plus longues durées.
    pub fn bins(&self) -> Vec<Bin> {
        let Some(long) = self.quantile(0.95) else { return Vec::new() };
        let last = WIDTHS[WIDTHS.len() - 1];
        let width = WIDTHS.into_iter().find(|width| long < (width * MOST_BINS) as f64).unwrap_or(last);
        let sorted = self.sorted();
        let most = sorted.last().map_or(0.0, |(seconds, _)| *seconds) as u64;
        let wanted = (long as u64 / width + 1).min(MOST_BINS);
        let mut counts = vec![0; wanted as usize];
        let mut beyond = 0;
        for (seconds, count) in &sorted {
            match counts.get_mut((*seconds as u64 / width) as usize) {
                Some(bin) => *bin += count,
                None => beyond += count,
            }
        }
        let mut bins: Vec<Bin> = (0..wanted)
            .zip(counts)
            .map(|(rank, count)| Bin { from: rank * width, to: Some((rank + 1) * width), count })
            .collect();
        if most >= wanted * width {
            bins.push(Bin { from: wanted * width, to: None, count: beyond });
        }
        bins
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spread(limit: usize, seconds: impl IntoIterator<Item = u64>) -> Spread {
        let mut spread = Spread::new(limit);
        seconds.into_iter().for_each(|one| spread.add(one));
        spread
    }

    #[test]
    fn a_few_durations_are_exact() {
        let one = spread(100, [30, 10, 20, 40]);
        assert_eq!((one.quantile(0.5), one.average(), one.count), (Some(25.0), Some(25.0), 4));
        assert_eq!((one.quantile(0.0), one.quantile(1.0)), (Some(10.0), Some(40.0)));
        assert_eq!((spread(100, []).quantile(0.5), spread(100, []).average()), (None, None));
        assert!(spread(100, []).bins().is_empty());
    }

    #[test]
    fn many_durations_stay_within_two_percent() {
        let one = spread(50, (0..10_000).map(|n| n * n % 900_001));
        let exact = spread(20_000, (0..10_000).map(|n| n * n % 900_001));
        for part in [0.1, 0.5, 0.9] {
            let (near, true_one) = (one.quantile(part).unwrap(), exact.quantile(part).unwrap());
            assert!((near - true_one).abs() <= true_one * 0.02 + 1.0, "{part} : {near} au lieu de {true_one}");
        }
        assert_eq!(one.average(), exact.average(), "la moyenne reste exacte");
        assert!(one.coarse.len() < 1000 && one.exact.is_empty());
        let long = spread(1, [7_776_000; 3]).quantile(0.5).unwrap();
        assert!((long / 7_776_000.0 - 1.0).abs() < 0.02, "quatre-vingt-dix jours : {long}");
    }

    #[test]
    fn bins_have_a_width_one_can_read_and_lose_nothing() {
        let one = spread(1000, (0..100).map(|n| n * 7));
        let bins = one.bins();
        assert_eq!((bins[0].from, bins[0].to), (0, Some(60)), "95 % sous onze minutes : des tranches d'une minute");
        assert!(bins.len() as u64 <= MOST_BINS + 1);
        assert_eq!(bins.iter().map(|bin| bin.count).sum::<u64>(), 100);
        let far = spread(1000, (0..99).map(|_| 5).chain([400_000]));
        let bins = far.bins();
        assert_eq!(
            bins.last().map(|bin| (bin.to, bin.count)),
            Some((None, 1)),
            "une durée hors norme n'écrase pas les autres"
        );
        assert_eq!(bins.iter().map(|bin| bin.count).sum::<u64>(), 100);
        assert_eq!(spread(10, [0, 0]).bins(), [Bin { from: 0, to: Some(1), count: 2 }]);
    }
}
