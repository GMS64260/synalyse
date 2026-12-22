//! Entonnoirs : qui franchit une suite d'étapes, où l'on abandonne, et en combien de temps.
//!
//! Les événements arrivent triés, une personne (ou une visite) après l'autre, réduits à un masque d'étapes : la mémoire ne
//! dépend pas de leur nombre. Les règles, dites à l'utilisateur dans `docs/analyses.md` :
//!
//! - **Le chemin retenu est le plus profond ; à égalité, le premier arrivé ; puis celui dont la première étape est la plus
//!   tardive ; puis chaque étape au plus tôt.** Un événement n'y sert qu'une fois.
//! - **Une personne compte une fois dans l'ensemble, et une fois par pas où elle entre** : ses pas ne s'additionnent pas. Un
//!   chemin unique rangerait les abandons à leur première entrée et les réussites à la dernière : le taux paraîtrait monter.
//! - **Une exclusion n'influence pas le choix du chemin** ; elle fait sortir la personne en entier.
//! - **Site sans bandeau : les nombres d'une étape ne dépendent que d'elle et des étapes d'avant** ([`Rules::earliest`]).
//!   Sans quoi, ajouter à la fin une page que personne ne voit changerait les durées d'avant, et trahirait qui l'a vue.

use std::collections::{BTreeMap, VecDeque};

use super::spread::Spread;
use super::steps::{Attribution, Order};
use crate::exempt::Crowd;

/// Étapes au plus.
pub const MAX_STEPS: usize = 12;
/// Étapes au plus quand l'ordre ne compte pas : chaque ensemble d'étapes a son chemin.
pub const MAX_ANY_STEPS: usize = 8;

/// Durées gardées exactement, pour l'ensemble et pour une valeur de la répartition.
const EXACT: usize = 65_536;
const EXACT_VALUE: usize = 4096;

/// Ce qui fait une suite.
#[derive(Debug, Clone)]
pub struct Rules {
    pub steps: usize,
    pub order: Order,
    /// Délai après la première étape, en millisecondes.
    pub window: Option<i64>,
    /// Exclusions, dans l'ordre de leurs bits : après l'étape de ce rang, et avant celle-ci.
    pub exclude: Vec<(usize, usize)>,
    /// Valeur d'une répartition, et le rang de l'étape pour [`Attribution::Step`].
    pub attribution: Attribution,
    pub at: usize,
    /// Étapes entre lesquelles se mesurent les durées.
    pub timing: (usize, usize),
    /// Chaque étape prend le premier événement possible, sans regarder la suite.
    pub earliest: bool,
}

/// Un événement qui sert : une étape, une exclusion, ou, dans un ordre strict, n'importe quelle action.
#[derive(Debug, Clone, Copy, Default)]
pub struct Hit {
    /// Qui franchit les étapes : une visite, ou une personne.
    pub who: i64,
    pub visitor: i64,
    /// Visite de l'événement, lue pour [`Outcome::stops`] seulement.
    pub visit: i64,
    /// Faux : un anonyme, qu'on ne reconnaît pas d'un jour à l'autre. Il se compte à part.
    pub known: bool,
    pub ts: i64,
    /// Étapes qu'il remplit, une par bit.
    pub mask: u16,
    pub excluded: u8,
    /// Pas où sa visite peut entrer ; None : elle ne le peut pas.
    pub entry: Option<usize>,
    /// Rang de sa valeur, à partir de 1 ; 0 : parmi le reste.
    pub rank: usize,
    /// Aucun critère n'y est renseigné.
    pub blank: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Place {
    ts: i64,
    visit: i64,
    /// Ordre de lecture : deux événements peuvent avoir le même instant.
    seq: u64,
    rank: usize,
    blank: bool,
}

/// Événements qui ont validé les premières étapes, dans l'ordre.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Path {
    len: usize,
    out: bool,
    places: [Place; MAX_STEPS],
}

impl Path {
    fn and(mut self, place: Place) -> Self {
        self.places[self.len] = place;
        self.len += 1;
        self
    }

    fn steps(&self) -> &[Place] {
        &self.places[..self.len]
    }

    /// Vrai si la première étape de celui-ci est plus tardive.
    fn starts_after(&self, other: &Self) -> bool {
        self.places[0].seq > other.places[0].seq
    }
}

impl Rules {
    fn within(&self, start: i64, ts: i64) -> bool {
        self.window.is_none_or(|window| ts - start <= window)
    }

    /// Étape dont vient la valeur d'un chemin.
    fn valued(&self, path: &Path) -> Option<usize> {
        let given = |rank: &usize| !path.places[*rank].blank;
        match self.attribution {
            Attribution::First => (0..path.len).find(given).or(Some(0)),
            Attribution::Last => (0..path.len).rev().find(given).or(Some(path.len - 1)),
            Attribution::Step => (path.len > self.at).then_some(self.at),
            Attribution::Every => None,
        }
    }
}

/// Suit une personne et retient son meilleur chemin.
#[derive(Debug, Clone, Default)]
struct Machine {
    kept: Path,
    /// Ordre libre : pour chaque étape, le chemin qui y mène en partant le plus tard.
    best: Vec<Path>,
    /// Ordre strict : étapes atteintes par l'événement d'avant, et les derniers événements.
    reached: u16,
    recent: VecDeque<Place>,
    /// Sans ordre : pour chaque ensemble d'étapes, le chemin qui les réunit en partant le plus tard.
    sets: Vec<Path>,
    used: Vec<usize>,
}

impl Machine {
    fn clear(&mut self) {
        self.kept = Path::default();
        self.best.clear();
        self.reached = 0;
        self.recent.clear();
        for set in self.used.drain(..) {
            self.sets[set] = Path::default();
        }
    }

    /// `start` : une suite peut commencer à cet événement.
    fn push(&mut self, rules: &Rules, hit: &Hit, seq: u64, start: bool) {
        let place = Place { ts: hit.ts, visit: hit.visit, seq, rank: hit.rank, blank: hit.blank };
        match rules.order {
            Order::Loose => self.loose(rules, hit, place, start),
            Order::Strict => self.strict(rules, hit, place, start),
            Order::Any => self.any(rules, hit, place, start),
        }
        for (_, (after, before)) in rules.exclude.iter().enumerate().filter(|(bit, _)| hit.excluded >> bit & 1 == 1) {
            for path in self.best.iter_mut().chain([&mut self.kept]) {
                let between = path.len > *after && path.len <= *before && hit.ts > path.places[*after].ts;
                if between && path.places[path.len - 1].seq != seq && rules.within(path.places[0].ts, hit.ts) {
                    path.out = true;
                }
            }
        }
    }

    fn keep(&mut self, path: Path) {
        if path.len > self.kept.len {
            self.kept = path;
        }
    }

    /// De la dernière étape à la première : un événement n'en valide qu'une.
    fn loose(&mut self, rules: &Rules, hit: &Hit, place: Place, start: bool) {
        for rank in (0..rules.steps).rev().filter(|rank| hit.mask >> rank & 1 == 1) {
            let path = match rank.checked_sub(1).map(|before| self.best.get(before)) {
                None if start => Path::default().and(place),
                Some(Some(path)) if rules.within(path.places[0].ts, place.ts) => path.and(place),
                _ => continue,
            };
            match self.best.get_mut(rank) {
                Some(old) if !rules.earliest && path.starts_after(old) => *old = path,
                Some(_) => {}
                None => self.best.push(path),
            }
            self.keep(path);
        }
    }

    fn strict(&mut self, rules: &Rules, hit: &Hit, place: Place, start: bool) {
        self.recent.push_back(place);
        if self.recent.len() > rules.steps {
            self.recent.pop_front();
        }
        let mut reached = 0;
        for rank in (0..rules.steps).filter(|rank| hit.mask >> rank & 1 == 1) {
            let follows = match rank.checked_sub(1) {
                None => start,
                Some(before) => {
                    self.reached >> before & 1 == 1
                        && rules.within(self.recent[self.recent.len() - 1 - rank].ts, place.ts)
                }
            };
            if follows {
                reached |= 1 << rank;
                if rank + 1 > self.kept.len {
                    let run = self.recent.iter().skip(self.recent.len() - 1 - rank);
                    self.kept = run.fold(Path::default(), |path, place| path.and(*place));
                }
            }
        }
        self.reached = reached;
    }

    fn any(&mut self, rules: &Rules, hit: &Hit, place: Place, start: bool) {
        if hit.mask == 0 {
            return;
        }
        if self.sets.is_empty() {
            self.sets = vec![Path::default(); 1 << rules.steps];
        }
        // Du plus grand ensemble au plus petit : celui qu'un événement agrandit est déjà passé, il n'y sert pas deux fois.
        let mut known = self.used.clone();
        known.sort_unstable_by(|one, other| other.cmp(one));
        for set in known.into_iter().map(Some).chain([None]) {
            let path = match set {
                Some(set) if rules.within(self.sets[set].places[0].ts, place.ts) => self.sets[set],
                None if start => Path::default(),
                _ => continue,
            };
            let set = set.unwrap_or_default();
            for rank in (0..rules.steps).filter(|rank| hit.mask >> rank & 1 == 1 && set >> rank & 1 == 0) {
                let (bigger, path) = (set | 1 << rank, path.and(place));
                let old = &mut self.sets[bigger];
                if old.len == 0 {
                    self.used.push(bigger);
                    *old = path;
                } else if path.starts_after(old) {
                    *old = path;
                }
                self.keep(path);
            }
        }
    }
}

/// Une personne, ou une visite, en cours de lecture.
#[derive(Debug, Default)]
struct Unit {
    whole: Machine,
    /// Les seules entrées dont le délai est écoulé.
    settled: Machine,
    /// Un pas d'entrée, l'instant de sa dernière première étape, et la suite qui y commence.
    live: VecDeque<(usize, i64, Machine)>,
    /// Pas d'entrée d'une visite.
    entry: Option<usize>,
}

/// Ce que compte une ligne : l'ensemble, une valeur, ou le reste.
#[derive(Debug, Clone)]
struct Tally {
    reached: Vec<Crowd>,
    settled: Vec<u64>,
    gaps: Vec<Spread>,
    /// À chaque pas : qui y entre, et qui va au bout d'une suite qui y commence.
    entered: Vec<Crowd>,
    converted: Vec<Crowd>,
}

impl Tally {
    fn new(rules: &Rules, buckets: usize, exact: usize) -> Self {
        Self {
            reached: vec![Crowd::default(); rules.steps],
            settled: vec![0; rules.steps],
            gaps: vec![Spread::new(exact); rules.steps - 1],
            entered: vec![Crowd::default(); buckets],
            converted: vec![Crowd::default(); buckets],
        }
    }
}

/// Une ligne lue.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    /// Qui a franchi chaque étape.
    pub reached: Vec<u64>,
    /// La même chose, parmi les entrées dont le délai est écoulé.
    pub settled: Vec<u64>,
    /// Secondes depuis l'étape d'avant : médiane et moyenne. Une de moins que les étapes.
    pub median: Vec<Option<f64>>,
    pub average: Vec<Option<f64>>,
    pub entered: Vec<u64>,
    pub converted: Vec<u64>,
}

/// Quelqu'un qui s'arrête à l'étape choisie, et l'instant où il l'a franchie.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub visit: i64,
    pub visitor: i64,
    pub ts: i64,
}

/// Ce que donne une lecture.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub whole: Reading,
    /// Dans l'ordre des rangs.
    pub values: Vec<Reading>,
    pub rest: Reading,
    /// Entre les deux étapes choisies.
    pub timing: Spread,
    /// Anonymes qui ont fait la première étape, laissés de côté.
    pub unknown: u64,
    /// Sortis par une exclusion.
    pub excluded: u64,
    /// Pas au bout, mais leur délai court encore.
    pub running: u64,
    /// Combien tiennent leur valeur de chaque étape.
    pub valued_at: Vec<u64>,
    /// Vide si aucune étape n'est choisie.
    pub stops: Vec<Stop>,
}

pub struct Calculator {
    rules: Rules,
    /// Une visite n'entre que dans un pas ; une personne, dans plusieurs.
    single: bool,
    now: i64,
    exempt: bool,
    whole: Tally,
    values: Vec<Tally>,
    rest: Tally,
    timing: Spread,
    unknown: u64,
    excluded: u64,
    running: u64,
    valued_at: Vec<u64>,
    /// Étape dont on veut savoir qui s'y arrête.
    stop: Option<usize>,
    stops: Vec<Stop>,
    current: Option<(i64, bool)>,
    visitor: i64,
    seq: u64,
    unit: Unit,
    /// Une même valeur du début à la fin ([`Attribution::Every`]) : une suite par valeur.
    each: BTreeMap<usize, Unit>,
    /// Machines qui ont servi, à reprendre.
    spare: Vec<Machine>,
}

impl Calculator {
    /// `values` : valeurs d'une répartition ; `buckets` : pas de la période ; `now` : instant de la demande.
    pub fn new(rules: Rules, single: bool, values: usize, buckets: usize, now: i64, exempt: bool) -> Self {
        Self {
            whole: Tally::new(&rules, buckets, EXACT),
            values: vec![Tally::new(&rules, buckets, EXACT_VALUE); values],
            rest: Tally::new(&rules, buckets, EXACT_VALUE),
            timing: Spread::new(EXACT),
            unknown: 0,
            excluded: 0,
            running: 0,
            valued_at: vec![0; rules.steps],
            stop: None,
            stops: Vec::new(),
            current: None,
            visitor: 0,
            seq: 0,
            unit: Unit::default(),
            each: BTreeMap::new(),
            spare: Vec::new(),
            rules,
            single,
            now,
            exempt,
        }
    }

    /// Retient aussi qui s'arrête à l'étape de ce rang.
    pub fn stopping(mut self, rank: Option<usize>) -> Self {
        self.stop = rank;
        self
    }

    /// Les événements arrivent groupés par `who`, triés par instant ; au même instant, dans l'ordre des étapes.
    pub fn push(&mut self, hit: &Hit) {
        if self.current != Some((hit.who, hit.known)) {
            self.close();
            self.current = Some((hit.who, hit.known));
            self.unknown += u64::from(!hit.known);
        }
        if !hit.known {
            return;
        }
        self.visitor = hit.visitor;
        self.seq += 1;
        let mut unit = std::mem::take(&mut self.unit);
        self.advance(&mut unit, hit, 0);
        self.unit = unit;
        if self.rules.attribution != Attribution::Every || self.values.is_empty() {
            return;
        }
        if hit.mask != 0 && (1..=self.values.len()).contains(&hit.rank) {
            self.each.entry(hit.rank).or_default();
        }
        // Pour la suite d'une autre valeur, l'événement est là, mais ne valide rien.
        let mut each = std::mem::take(&mut self.each);
        for (rank, unit) in &mut each {
            let mask = if *rank == hit.rank { hit.mask } else { 0 };
            self.advance(unit, &Hit { mask, ..*hit }, *rank);
        }
        self.each = each;
    }

    /// `line` : la valeur que suit cette suite ; 0 pour l'ensemble.
    fn advance(&mut self, unit: &mut Unit, hit: &Hit, line: usize) {
        let (rules, seq) = (&self.rules, self.seq);
        if hit.mask == 0 && hit.excluded == 0 && rules.order != Order::Strict {
            return;
        }
        let begins = hit.entry.is_some() && (hit.mask & 1 == 1 || (rules.order == Order::Any && hit.mask != 0));
        unit.whole.push(rules, hit, seq, hit.entry.is_some());
        if let Some(window) = rules.window {
            unit.settled.push(rules, hit, seq, hit.entry.is_some() && hit.ts + window <= self.now);
        }
        if self.single {
            unit.entry = unit.entry.or(hit.entry);
            return;
        }
        let window = rules.window;
        let over = |last: i64| window.is_some_and(|window| hit.ts - last > window);
        while unit.live.front().is_some_and(|(_, last, _)| over(*last)) {
            let (bucket, _, machine) = unit.live.pop_front().expect("il vient d'être lu");
            self.bucket(bucket, machine, line);
        }
        if let Some(bucket) = hit.entry.filter(|_| begins) {
            match unit.live.back_mut() {
                Some((same, last, _)) if *same == bucket => *last = hit.ts,
                _ => unit.live.push_back((bucket, hit.ts, self.spare.pop().unwrap_or_default())),
            }
        }
        for (bucket, _, machine) in &mut unit.live {
            machine.push(&self.rules, hit, seq, hit.entry == Some(*bucket));
        }
    }

    /// Range une suite sous sa ligne, et sous celle de sa valeur.
    fn lines(&mut self, path: &Path, line: usize) -> Vec<&mut Tally> {
        if line > 0 {
            return self.values.get_mut(line - 1).into_iter().collect();
        }
        let split = !self.values.is_empty();
        let place = self.rules.valued(path).filter(|_| split);
        let value = place.map(|step| match path.places[step].rank {
            0 => &mut self.rest,
            rank => self.values.get_mut(rank - 1).unwrap_or(&mut self.rest),
        });
        [Some(&mut self.whole), value].into_iter().flatten().collect()
    }

    fn bucket(&mut self, bucket: usize, mut machine: Machine, line: usize) {
        let (path, steps) = (machine.kept, self.rules.steps);
        let visitor = self.exempt.then_some(self.visitor);
        if path.len > 0 && !path.out {
            for tally in self.lines(&path, line) {
                tally.entered[bucket].add(visitor);
                if path.len == steps {
                    tally.converted[bucket].add(visitor);
                }
            }
        }
        machine.clear();
        self.spare.push(machine);
    }

    /// Compte ce qu'a fait une personne, une fois lue en entier.
    fn count(&mut self, unit: &mut Unit, line: usize) {
        let path = unit.whole.kept;
        let visitor = self.exempt.then_some(self.visitor);
        if path.len > 0 && path.out {
            self.excluded += u64::from(line == 0);
        } else if path.len > 0 {
            let steps = path.steps().to_vec();
            let gap = |from: usize, to: usize| ((steps[to].ts - steps[from].ts).max(0) / 1000).unsigned_abs();
            for tally in self.lines(&path, line) {
                for (rank, _) in steps.iter().enumerate() {
                    tally.reached[rank].add(visitor);
                    if let Some(before) = rank.checked_sub(1) {
                        tally.gaps[before].add(gap(before, rank));
                    }
                }
            }
            if line == 0 {
                if let Some(Place { visit, ts, .. }) = steps.last().filter(|_| self.stop == Some(steps.len() - 1)) {
                    self.stops.push(Stop { visit: *visit, visitor: self.visitor, ts: *ts });
                }
                let open = self.rules.window.is_some_and(|window| steps[0].ts + window > self.now);
                self.running += u64::from(open && steps.len() < self.rules.steps);
                let (from, to) = self.rules.timing;
                if steps.len() > to {
                    self.timing.add(gap(from, to));
                }
                if let Some(step) = self.rules.valued(&path) {
                    self.valued_at[step] += 1;
                }
            }
        }
        let settled = unit.settled.kept;
        if !settled.out && settled.len > 0 {
            for tally in self.lines(&settled, line) {
                tally.settled[..settled.len].iter_mut().for_each(|count| *count += 1);
            }
        }
        if let Some(bucket) = unit.entry.take() {
            self.bucket(bucket, Machine { kept: path, ..Machine::default() }, line);
            self.spare.clear();
        }
        while let Some((bucket, _, machine)) = unit.live.pop_front() {
            self.bucket(bucket, machine, line);
        }
        unit.whole.clear();
        unit.settled.clear();
    }

    fn close(&mut self) {
        if self.current.take().is_none_or(|(_, known)| !known) {
            return;
        }
        let mut unit = std::mem::take(&mut self.unit);
        self.count(&mut unit, 0);
        self.unit = unit;
        for (rank, mut unit) in std::mem::take(&mut self.each) {
            self.count(&mut unit, rank);
        }
    }

    /// Les nombres tels qu'ils se montrent : en mode sans bandeau, à la dizaine, et rien sous cinq visiteurs.
    pub fn finish(mut self) -> Outcome {
        self.close();
        let exempt = self.exempt;
        let shown = |crowds: &[Crowd]| -> Vec<u64> {
            crowds.iter().map(|crowd| if exempt { crowd.shown() } else { crowd.visits }).collect()
        };
        let read = |tally: &Tally| Reading {
            reached: shown(&tally.reached),
            settled: tally.settled.clone(),
            median: (tally.gaps.iter().zip(&tally.reached[1..]))
                .map(|(gaps, reached)| gaps.quantile(0.5).filter(|_| !exempt || reached.enough()))
                .collect(),
            average: tally.gaps.iter().map(|gaps| gaps.average().filter(|_| !exempt)).collect(),
            entered: shown(&tally.entered),
            converted: shown(&tally.converted),
        };
        Outcome {
            whole: read(&self.whole),
            values: self.values.iter().map(read).collect(),
            rest: read(&self.rest),
            timing: self.timing,
            unknown: self.unknown,
            excluded: self.excluded,
            running: self.running,
            valued_at: self.valued_at,
            stops: self.stops,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Suite pseudo-aléatoire, la même à chaque essai.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, most: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % most
        }
    }

    fn rules(steps: usize, order: Order) -> Rules {
        Rules {
            steps,
            order,
            window: None,
            exclude: Vec::new(),
            attribution: Attribution::First,
            at: 0,
            timing: (0, steps - 1),
            earliest: false,
        }
    }

    /// Un événement de la seule personne lue : à cette seconde, ces étapes.
    fn at(second: i64, steps: &[usize]) -> Hit {
        let mask = steps.iter().fold(0, |mask, step| mask | 1 << step);
        Hit { who: 1, visitor: 1, known: true, ts: second * 1000, mask, entry: Some(0), ..Hit::default() }
    }

    fn run(rules: &Rules, single: bool, values: usize, buckets: usize, now: i64, hits: &[Hit]) -> Outcome {
        let mut calculator = Calculator::new(rules.clone(), single, values, buckets, now, false);
        hits.iter().for_each(|hit| calculator.push(hit));
        calculator.finish()
    }

    fn random(dice: &mut Dice, steps: usize, count: u64) -> Vec<Hit> {
        let mut second = 0;
        (0..dice.below(count) + 1)
            .map(|_| {
                second += 1 + dice.below(4) as i64;
                Hit { mask: (dice.below(1 << steps)) as u16, ..at(second, &[]) }
            })
            .collect()
    }

    /// Toutes les suites possibles, une par une : des rangs d'événements, un par étape.
    fn every(rules: &Rules, hits: &[Hit]) -> Vec<Vec<usize>> {
        let mut done: Vec<Vec<usize>> = Vec::new();
        let mut open: Vec<Vec<(usize, usize)>> = vec![Vec::new()];
        while let Some(path) = open.pop() {
            let taken = |step: usize| path.iter().any(|(_, other)| *other == step);
            let next = path.last().map_or(0, |(hit, _)| hit + 1);
            for (rank, hit) in hits.iter().enumerate().skip(next) {
                let near = rules.order != Order::Strict || path.is_empty() || rank == next;
                let start = path.first().map_or(hit.ts, |(first, _)| hits[*first].ts);
                if !near || !rules.within(start, hit.ts) {
                    continue;
                }
                let any = rules.order == Order::Any;
                for step in (0..rules.steps).filter(|step| if any { !taken(*step) } else { *step == path.len() }) {
                    if hit.mask >> step & 1 == 1 {
                        let mut path = path.clone();
                        path.push((rank, step));
                        done.push(path.iter().map(|(rank, _)| *rank).collect());
                        open.push(path);
                    }
                }
            }
        }
        done
    }

    /// Le chemin que la règle retient parmi toutes : le plus profond, le premier arrivé, parti le plus tard, puis
    /// chaque étape au plus tôt.
    fn expected(rules: &Rules, hits: &[Hit]) -> Vec<usize> {
        let key = |path: &Vec<usize>| {
            let (first, last) = (path[0], path[path.len() - 1]);
            (std::cmp::Reverse(path.len()), last, std::cmp::Reverse(first), path.clone())
        };
        every(rules, hits).into_iter().min_by_key(key).unwrap_or_default()
    }

    fn kept(rules: &Rules, hits: &[Hit]) -> Vec<usize> {
        let mut machine = Machine::default();
        hits.iter().enumerate().for_each(|(rank, hit)| machine.push(rules, hit, rank as u64 + 1, true));
        machine.kept.steps().iter().map(|place| place.seq as usize - 1).collect()
    }

    #[test]
    fn the_path_is_the_one_a_full_search_finds() {
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
        for round in 0..6000 {
            let order = [Order::Loose, Order::Strict, Order::Any][round % 3];
            let steps = 2 + dice.below(3) as usize;
            let window = (dice.below(3) > 0).then(|| (2 + dice.below(12) as i64) * 1000);
            let rules = Rules { window, ..rules(steps, order) };
            let hits = random(&mut dice, steps, 8);
            let (found, wanted) = (kept(&rules, &hits), expected(&rules, &hits));
            let masks: Vec<(i64, u16)> = hits.iter().map(|hit| (hit.ts / 1000, hit.mask)).collect();
            if order == Order::Any {
                // Entre deux étapes, seuls comptent le début, la fin et le nombre.
                let ends = |path: &[usize]| (path.len(), path.first().copied(), path.last().copied());
                assert_eq!(ends(&found), ends(&wanted), "{order:?} {window:?} {masks:?}");
            } else {
                assert_eq!(found, wanted, "{order:?} {window:?} {masks:?}");
            }
        }
    }

    /// Mode sans bandeau : ajouter une étape à la fin ne change aucun nombre des étapes d'avant.
    #[test]
    fn a_step_added_at_the_end_says_nothing_of_the_others() {
        let mut dice = Dice(42);
        for _ in 0..300 {
            let mut hits: Vec<Hit> = Vec::new();
            for who in 0..30 {
                hits.extend(random(&mut dice, 4, 10).into_iter().map(|hit| Hit { who, visitor: who, ..hit }));
            }
            let read = |steps: usize| {
                let rules = Rules { earliest: true, ..rules(steps, Order::Loose) };
                let mut calculator = Calculator::new(rules, true, 0, 1, i64::MAX, true);
                let all = (1 << steps) - 1;
                hits.iter().for_each(|hit| calculator.push(&Hit { mask: hit.mask & all, ..*hit }));
                calculator.finish().whole
            };
            let (short, long) = (read(3), read(4));
            assert_eq!(short.reached, long.reached[..3]);
            assert_eq!(short.median, long.median[..2]);
            assert_eq!(short.entered, long.entered);
        }
    }

    #[test]
    fn an_event_serves_only_once() {
        let twice = rules(2, Order::Loose);
        assert_eq!(run(&twice, true, 0, 1, 0, &[at(1, &[0, 1])]).whole.reached, [1, 0]);
        assert_eq!(run(&twice, true, 0, 1, 0, &[at(1, &[0, 1]), at(2, &[0, 1])]).whole.reached, [1, 1]);
        let any = rules(2, Order::Any);
        assert_eq!(run(&any, true, 0, 1, 0, &[at(1, &[0, 1])]).whole.reached, [1, 0]);
        assert_eq!(run(&any, true, 0, 1, 0, &[at(1, &[1]), at(2, &[0])]).whole.reached, [1, 1]);
    }

    #[test]
    fn a_strict_order_allows_nothing_between_two_steps() {
        let strict = rules(2, Order::Strict);
        assert_eq!(run(&strict, true, 0, 1, 0, &[at(1, &[0]), at(2, &[]), at(3, &[1])]).whole.reached, [1, 0]);
        assert_eq!(run(&strict, true, 0, 1, 0, &[at(1, &[0]), at(3, &[1])]).whole.reached, [1, 1]);
    }

    #[test]
    fn an_exclusion_takes_the_whole_person_out() {
        let rules = Rules { exclude: vec![(0, 1)], window: Some(10_000), ..rules(3, Order::Loose) };
        let out = |second: i64| Hit { excluded: 1, ..at(second, &[]) };
        let read = |hits: &[Hit]| {
            let outcome = run(&rules, false, 0, 1, i64::MAX, hits);
            (outcome.whole.reached, outcome.whole.entered, outcome.excluded)
        };
        let path = [at(1, &[0]), at(3, &[1]), at(5, &[2])];
        assert_eq!(read(&path), (vec![1, 1, 1], vec![1], 0));
        assert_eq!(read(&[path[0], out(2), path[1], path[2]]), (vec![0, 0, 0], vec![0], 1));
        assert_eq!(read(&[path[0], path[1], out(4), path[2]]), (vec![1, 1, 1], vec![1], 0), "après l'étape B");
        assert_eq!(read(&[out(0), path[0], path[1]]), (vec![1, 1, 0], vec![1], 0), "avant d'entrer");
        assert_eq!(
            read(&[path[0], out(9)]),
            (vec![0, 0, 0], vec![0], 1),
            "B n'est pas atteinte : jusqu'à la fin du délai"
        );
        assert_eq!(read(&[path[0], out(12)]), (vec![1, 0, 0], vec![1], 0), "le délai est passé");
    }

    #[test]
    fn a_person_counts_once_in_all_and_once_per_step_where_they_enter() {
        let rules = Rules { window: Some(100_000), ..rules(2, Order::Loose) };
        let on = |bucket: usize, hit: Hit| Hit { entry: Some(bucket), ..hit };
        let hits = [on(0, at(1, &[0])), on(1, at(200, &[0])), on(1, at(210, &[0])), on(2, at(220, &[1]))];
        let outcome = run(&rules, false, 0, 3, i64::MAX, &hits);
        assert_eq!(outcome.whole.reached, [1, 1]);
        assert_eq!((outcome.whole.entered, outcome.whole.converted), (vec![1, 1, 0], vec![0, 1, 0]));
        assert_eq!(outcome.whole.median, [Some(10.0)], "depuis la dernière entrée");
    }

    #[test]
    fn who_still_has_time_is_told_apart() {
        let rules = Rules { window: Some(10_000), ..rules(2, Order::Loose) };
        let late = run(&rules, false, 0, 1, 15_000, &[at(1, &[0]), at(12, &[0])]);
        assert_eq!(
            (late.whole.reached, late.whole.settled, late.running),
            (vec![1, 0], vec![1, 0], 0),
            "entrée aussi avant"
        );
        let only = run(&rules, false, 0, 1, 15_000, &[at(12, &[0])]);
        assert_eq!((only.whole.reached, only.whole.settled, only.running), (vec![1, 0], vec![0, 0], 1));
    }

    #[test]
    fn a_value_comes_from_the_chosen_step() {
        let mut given = rules(3, Order::Loose);
        let of = |rank: usize, hit: Hit| Hit { rank, ..hit };
        let hits = [Hit { blank: true, rank: 3, ..at(1, &[0]) }, of(1, at(2, &[1])), of(2, at(3, &[2]))];
        let mut read = |attribution: Attribution, step: usize| {
            (given.attribution, given.at) = (attribution, step);
            let outcome = run(&given, true, 3, 1, 0, &hits);
            let values: Vec<u64> = outcome.values.iter().map(|one| one.reached[0]).collect();
            (values, outcome.rest.reached[0], outcome.valued_at)
        };
        assert_eq!(read(Attribution::First, 0), (vec![1, 0, 0], 0, vec![0, 1, 0]), "la première étape renseignée");
        assert_eq!(read(Attribution::Last, 0), (vec![0, 1, 0], 0, vec![0, 0, 1]));
        assert_eq!(read(Attribution::Step, 1), (vec![1, 0, 0], 0, vec![0, 1, 0]));
        assert_eq!(
            read(Attribution::Every, 0),
            (vec![0, 0, 1], 0, vec![0, 0, 0]),
            "seule la valeur 3 a une première étape"
        );
        let short = run(&Rules { attribution: Attribution::Step, at: 2, ..given.clone() }, true, 3, 1, 0, &hits[..2]);
        assert_eq!(short.whole.reached, [1, 1, 0]);
        assert!(short.values.iter().all(|one| one.reached[0] == 0), "l'étape choisie n'est pas atteinte");
    }

    #[test]
    fn anonymous_people_are_counted_apart() {
        let rules = rules(2, Order::Loose);
        let unknown = |who: i64| Hit { who, known: false, ..at(1, &[0]) };
        let outcome = run(&rules, false, 0, 1, 0, &[at(1, &[0]), unknown(2), unknown(2), unknown(3)]);
        assert_eq!((outcome.whole.reached, outcome.unknown), (vec![1, 0], 2));
    }
}
