//! Entonnoirs : qui franchit une suite d'étapes, où l'on abandonne, et en combien de temps.
//!
//! Les événements arrivent triés, une personne (ou une visite) après l'autre, réduits à un masque d'étapes : la mémoire ne
//! dépend pas de leur nombre. Les règles, dites à l'utilisateur dans `docs/analyses.md` :
//!
//! - **Le chemin retenu est le plus profond ; à égalité, le premier arrivé ; puis celui dont la première étape est la plus
//!   tardive ; puis chaque étape au plus tôt.** Un événement n'y sert qu'une fois.
//! - **Au même instant, rien ne dit quel événement est venu d'abord** : ils se répartissent entre les étapes au mieux.
//! - **Une personne compte une fois dans l'ensemble, et une fois par pas où elle entre** : ses pas ne s'additionnent pas. Un
//!   chemin unique rangerait les abandons à leur première entrée et les réussites à la dernière : le taux paraîtrait monter.
//! - **Une exclusion n'influence pas le choix du chemin** ; elle fait sortir la personne en entier, de tous ses pas.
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

/// Visiteurs retrouvés, au plus : 8 Mio.
pub const MOST_FOUND: usize = 1_000_000;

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
    /// Visite de l'événement, et de quoi le reconnaître parmi ceux du même instant : lus pour [`Outcome::stops`] et
    /// [`Outcome::traces`] seulement.
    pub visit: i64,
    pub event: i64,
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
    event: i64,
    /// Ordre de lecture : deux événements peuvent avoir le même instant.
    seq: u32,
    rank: u16,
    blank: bool,
    /// Rang de la série franchie, sans ordre : ce n'est pas toujours celui de l'étape.
    series: u8,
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
        self.places[0].ts > other.places[0].ts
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
            Attribution::Last => (0..path.len).rev().find(given).or(path.len.checked_sub(1)),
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
    /// Événements de l'instant en cours : leurs étapes, et s'ils peuvent commencer une suite.
    tied: Vec<(u16, Place, bool)>,
    /// Ce que cet instant a changé, à défaire si un autre événement y arrive : un chemin par étape, et celui retenu.
    undo: Vec<(usize, Option<Path>)>,
    before: Path,
    /// Exclusions de cet instant, jugées quand on sait quels événements y ont servi d'étapes : instant, rang de lecture,
    /// bits.
    barred: Vec<(i64, u32, u8)>,
    /// Ordre strict : l'instant en cours et combien d'événements il compte, étapes ou non ; et les suites qui finissaient
    /// avec l'instant d'avant, une par étape atteinte. Celles de l'instant en cours sont dans `best`.
    crowd: (i64, usize),
    chain: Vec<Path>,
    /// Sans ordre : pour chaque ensemble d'étapes, le chemin qui les réunit en partant le plus tard.
    sets: Vec<Path>,
}

/// Donne une étape à l'un des événements d'un même instant, quitte à en déplacer d'autres. `given` : l'événement de
/// chaque étape.
fn give(tied: &[(u16, Place, bool)], step: usize, given: &mut [usize; MAX_STEPS], seen: &mut u128) -> bool {
    for (one, (mask, _, start)) in tied.iter().enumerate() {
        if mask >> step & 1 == 0 || (step == 0 && !start) || *seen >> one & 1 == 1 {
            continue;
        }
        *seen |= 1 << one;
        let holder = given.iter().position(|other| *other == one);
        if holder.is_none_or(|holder| give(tied, holder, given, seen)) {
            given[step] = one;
            return true;
        }
    }
    false
}

impl Machine {
    fn clear(&mut self) {
        self.kept = Path::default();
        self.best.clear();
        self.tied.clear();
        self.undo.clear();
        self.before = Path::default();
        self.barred.clear();
        self.crowd = (0, 0);
        self.chain.clear();
        self.sets.fill(Path::default());
    }

    /// `start` : une suite peut commencer à cet événement.
    fn push(&mut self, rules: &Rules, hit: &Hit, seq: u32, start: bool) {
        if self.barred.last().is_some_and(|(ts, ..)| *ts != hit.ts) {
            self.judge(rules);
        }
        let Hit { ts, visit, event, blank, .. } = *hit;
        let place = Place { ts, visit, event, seq, rank: hit.rank as u16, blank, series: 0 };
        match rules.order {
            Order::Loose => self.loose(rules, hit, place, start),
            Order::Strict => self.strict(rules, hit, place, start),
            Order::Any => self.any(rules, hit, place, start),
        }
        // Un chemin en contient un par étape, au plus : un de plus suffit à l'exclure.
        if hit.excluded != 0 && self.barred.iter().filter(|(.., bits)| *bits == hit.excluded).count() <= rules.steps {
            self.barred.push((hit.ts, seq, hit.excluded));
        }
    }

    /// Fait sortir les chemins où une exclusion tombe entre ses deux étapes, sans être elle-même une étape.
    fn judge(&mut self, rules: &Rules) {
        for (ts, seq, bits) in self.barred.drain(..) {
            for (_, (after, before)) in rules.exclude.iter().enumerate().filter(|(bit, _)| bits >> bit & 1 == 1) {
                for path in self.best.iter_mut().chain([&mut self.kept]) {
                    let between = path.len > *after && path.len <= *before && ts > path.places[*after].ts;
                    let step = path.steps().iter().any(|place| place.seq == seq);
                    if between && !step && rules.within(path.places[0].ts, ts) {
                        path.out = true;
                    }
                }
            }
        }
    }

    /// Le chemin retenu, une fois tout lu.
    fn result(&mut self, rules: &Rules) -> Path {
        self.judge(rules);
        self.kept
    }

    /// Le plus profond ; à la même profondeur et au même instant, celui qui part le plus tard.
    fn keep(&mut self, path: Path) {
        let end = |path: &Path| path.steps().last().map(|place| place.ts);
        let later = path.len == self.kept.len && end(&path) == end(&self.kept) && path.starts_after(&self.kept);
        if path.len > self.kept.len || later {
            self.kept = path;
        }
    }

    fn loose(&mut self, rules: &Rules, hit: &Hit, place: Place, start: bool) {
        if hit.mask == 0 {
            return;
        }
        if self.tied.first().is_some_and(|(_, one, _)| one.ts == place.ts) {
            for (rank, path) in self.undo.drain(..).rev() {
                match path {
                    Some(path) => self.best[rank] = path,
                    None => self.best.truncate(rank),
                }
            }
            self.kept = self.before;
        } else {
            self.tied.clear();
            self.undo.clear();
            self.before = self.kept;
        }
        // Au-delà d'un par étape, deux événements pareils ne servent à rien de plus.
        let same = self.tied.iter().filter(|(mask, _, from)| (*mask, *from) == (hit.mask, start)).count();
        if same < rules.steps && self.tied.len() < 128 {
            self.tied.push((hit.mask, place, start));
        }
        let all = self.tied.iter().fold(0, |all, (mask, ..)| all | mask);
        let mut found = [None::<Path>; MAX_STEPS];
        for from in (0..rules.steps).filter(|rank| all >> rank & 1 == 1) {
            let base = match from.checked_sub(1).map(|before| self.best.get(before)) {
                None => Path::default(),
                Some(Some(path)) if rules.within(path.places[0].ts, place.ts) => *path,
                _ => continue,
            };
            let mut given = [usize::MAX; MAX_STEPS];
            for rank in from..rules.steps {
                if !give(&self.tied, rank, &mut given, &mut 0) {
                    break;
                }
                let path = given[from..=rank].iter().fold(base, |path, one| path.and(self.tied[*one].1));
                if found[rank].is_none_or(|old| rules.earliest || !old.starts_after(&path)) {
                    found[rank] = Some(path);
                }
            }
        }
        for (rank, path) in found.into_iter().enumerate().filter_map(|(rank, path)| Some((rank, path?))) {
            match self.best.get_mut(rank) {
                Some(old) if !rules.earliest && path.starts_after(old) => {
                    self.undo.push((rank, Some(std::mem::replace(old, path))));
                }
                Some(_) => {}
                None => {
                    self.undo.push((rank, None));
                    self.best.push(path);
                }
            }
            self.keep(path);
        }
    }

    fn strict(&mut self, rules: &Rules, hit: &Hit, place: Place, start: bool) {
        if self.crowd.1 > 0 && self.crowd.0 == place.ts {
            self.kept = self.before;
        } else {
            self.crowd = (place.ts, 0);
            self.tied.clear();
            self.before = self.kept;
            std::mem::swap(&mut self.chain, &mut self.best);
        }
        self.best.clear();
        self.crowd.1 += 1;
        let same = self.tied.iter().filter(|(mask, _, from)| (*mask, *from) == (hit.mask, start)).count();
        if hit.mask != 0 && same < rules.steps && self.tied.len() < 128 {
            self.tied.push((hit.mask, place, start));
        }
        for from in 0..rules.steps {
            let base = match from.checked_sub(1).map(|before| self.chain.get(before)) {
                None => Path::default(),
                Some(Some(path)) if path.len > 0 && rules.within(path.places[0].ts, place.ts) => *path,
                _ => continue,
            };
            let mut given = [usize::MAX; MAX_STEPS];
            for rank in from..rules.steps {
                if !give(&self.tied, rank, &mut given, &mut 0) {
                    break;
                }
                let path = given[from..=rank].iter().fold(base, |path, one| path.and(self.tied[*one].1));
                self.keep(path);
                // Une suite continue après cet instant si rien n'y reste entre deux étapes : ce qui n'en est pas une est
                // venu avant qu'elle commence, ou bien l'instant entier lui a servi.
                if from > 0 && rank + 1 - from != self.crowd.1 {
                    continue;
                }
                if self.best.len() <= rank {
                    self.best.resize(rank + 1, Path::default());
                }
                if self.best[rank].len == 0 || path.starts_after(&self.best[rank]) {
                    self.best[rank] = path;
                }
            }
        }
    }

    fn any(&mut self, rules: &Rules, hit: &Hit, place: Place, start: bool) {
        if hit.mask == 0 {
            return;
        }
        if self.sets.is_empty() {
            self.sets = vec![Path::default(); 1 << rules.steps];
        }
        // Du plus grand ensemble au plus petit : celui qu'un événement agrandit est déjà passé, il n'y sert pas deux fois.
        for set in (0..self.sets.len()).rev() {
            let path = self.sets[set];
            let follows = if set == 0 { start } else { path.len > 0 && rules.within(path.places[0].ts, place.ts) };
            if !follows {
                continue;
            }
            for rank in (0..rules.steps).filter(|rank| hit.mask >> rank & 1 == 1 && set >> rank & 1 == 0) {
                let place = Place { series: rank as u8, ..place };
                let (old, path) = (&mut self.sets[set | 1 << rank], path.and(place));
                if old.len == 0 || path.starts_after(old) {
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
    /// Ce qu'ont donné les pas d'entrée déjà quittés, une fois chacun.
    done: Vec<Entry>,
    /// Pas d'entrée d'une visite.
    entry: Option<usize>,
    /// Instant de la dernière première étape.
    last: Option<i64>,
}

/// Le meilleur chemin commencé dans un pas, réduit à ce qui s'en compte.
#[derive(Debug, Clone, Copy)]
struct Entry {
    bucket: usize,
    len: usize,
    out: bool,
    /// Rang de sa valeur ; None : il n'en a pas.
    value: Option<usize>,
}

impl Unit {
    /// Deux suites d'un même pas n'en font qu'une : la plus profonde, ou la première.
    fn shelve(&mut self, one: Entry) {
        match self.done.iter_mut().find(|old| old.bucket == one.bucket) {
            Some(old) if one.len > old.len => *old = one,
            Some(_) => {}
            None => self.done.push(one),
        }
    }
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

    fn entries(&self) -> u64 {
        self.entered.iter().map(|one| one.visits).sum()
    }

    fn merge(&mut self, other: &Self) {
        let crowds = |all: &mut Vec<Crowd>, more: &[Crowd]| all.iter_mut().zip(more).for_each(|(a, b)| a.merge(b));
        crowds(&mut self.reached, &other.reached);
        crowds(&mut self.entered, &other.entered);
        crowds(&mut self.converted, &other.converted);
        self.settled.iter_mut().zip(&other.settled).for_each(|(all, more)| *all += more);
        self.gaps.iter_mut().zip(&other.gaps).for_each(|(all, more)| all.merge(more));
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

/// Une étape où l'on veut savoir qui passe.
#[derive(Debug, Clone, Copy)]
pub struct Halt {
    pub step: usize,
    /// Seulement ceux qui s'y arrêtent.
    pub missed: bool,
}

/// L'événement qui franchit une étape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pass {
    pub ts: i64,
    pub event: i64,
    /// Rang de la série franchie : celui de l'étape, sauf dans un entonnoir sans ordre.
    pub series: u8,
}

/// Quelqu'un qui passe par l'étape choisie ([`Halt`]), et quand.
#[derive(Debug, Clone, PartialEq)]
pub struct Stop {
    pub who: i64,
    pub visitor: i64,
    /// Visite où il la franchit.
    pub visit: i64,
    pub at: Pass,
    /// L'étape d'avant ; None pour la première.
    pub before: Option<Pass>,
    /// Étapes d'avant ces deux-là qui ont eu lieu au même instant que l'une d'elles, dans l'ordre du chemin.
    pub near: Box<[i64]>,
}

/// Passages retenus, au plus : 28 Mio. Un de plus dit qu'il en reste.
pub const MOST_STOPS: usize = 300_000;

/// Une visite ou une personne entrée, et ce qu'elle a parcouru : de sa première étape à la dernière si elle va au bout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trace {
    pub who: i64,
    /// Visite de sa première étape.
    pub visit: i64,
    pub from: i64,
    /// Instant de la dernière étape ; None si elle s'arrête avant.
    pub until: Option<i64>,
}

/// Des personnes à retrouver : celles que compte un nombre.
#[derive(Debug, Clone, Copy)]
pub struct Seek {
    /// Rang de l'étape qu'elles ont franchie.
    pub step: usize,
    /// Et pas la suivante.
    pub missed: bool,
    /// Pas où elles sont entrées ; toute la période si rien n'est dit.
    pub bucket: Option<usize>,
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
    /// Les entrées de l'ensemble, si on les a demandées ([`Calculator::tracing`]) ; avec un délai, celles qui l'ont eu en
    /// entier : parmi les autres, on ne connaît que les plus rapides.
    pub traces: Vec<Trace>,
    /// Visiteurs retrouvés, plusieurs fois peut-être ([`Calculator::seeking`]).
    pub found: Vec<i64>,
    /// D'autres valeurs existent, qui ne sont ni montrées ni dans le reste ([`Attribution::Every`]).
    pub more: bool,
}

pub struct Calculator {
    rules: Rules,
    /// Une visite n'entre que dans un pas ; une personne, dans plusieurs.
    single: bool,
    now: i64,
    exempt: bool,
    /// Vrai avec une répartition, même si aucune valeur n'en est montrée.
    split: bool,
    whole: Tally,
    values: Vec<Tally>,
    /// Valeurs de rang plus lointain : comptées dans le reste, et leurs seules entrées ici, pour savoir si l'une d'elles
    /// méritait mieux.
    far: Vec<u64>,
    rest: Tally,
    timing: Spread,
    unknown: u64,
    excluded: u64,
    running: u64,
    valued_at: Vec<u64>,
    stop: Option<Halt>,
    stops: Vec<Stop>,
    /// Au plus combien d'entrées retenir.
    trace: usize,
    traces: Vec<Trace>,
    seek: Option<Seek>,
    found: Vec<i64>,
    more: bool,
    current: Option<(i64, bool)>,
    who: i64,
    visitor: i64,
    seq: u32,
    unit: Unit,
    /// Une même valeur du début à la fin ([`Attribution::Every`]) : une suite par valeur.
    each: BTreeMap<usize, Unit>,
    /// Machines qui ont servi, à reprendre.
    spare: Vec<Machine>,
}

impl Calculator {
    /// `values` : valeurs d'une répartition, s'il y en a une ; `buckets` : pas de la période ; `now` : instant de la
    /// demande.
    pub fn new(rules: Rules, single: bool, values: Option<usize>, buckets: usize, now: i64, exempt: bool) -> Self {
        Self {
            split: values.is_some(),
            whole: Tally::new(&rules, buckets, EXACT),
            values: vec![Tally::new(&rules, buckets, EXACT_VALUE); values.unwrap_or_default()],
            far: Vec::new(),
            rest: Tally::new(&rules, buckets, EXACT_VALUE),
            timing: Spread::new(EXACT),
            unknown: 0,
            excluded: 0,
            running: 0,
            valued_at: vec![0; rules.steps],
            stop: None,
            stops: Vec::new(),
            trace: 0,
            traces: Vec::new(),
            seek: None,
            found: Vec::new(),
            more: false,
            current: None,
            who: 0,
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

    /// D'autres valeurs existent, que cette lecture n'a pas suivies.
    pub fn missing(&mut self) {
        self.more = true;
    }

    /// Compte aussi les entrées de ce nombre de valeurs, après les premières.
    pub fn watching(mut self, far: usize) -> Self {
        self.far = vec![0; far];
        self
    }

    /// Retient aussi qui passe par cette étape.
    pub fn stopping(mut self, halt: Option<Halt>) -> Self {
        self.stop = halt;
        self
    }

    /// Retient aussi le parcours de ce nombre d'entrées.
    pub fn tracing(mut self, most: usize) -> Self {
        self.trace = most;
        self
    }

    /// Retient aussi qui compte dans ce nombre : de l'ensemble, ou de la première valeur d'une répartition s'il y en a une.
    pub fn seeking(mut self, seek: Option<Seek>) -> Self {
        self.seek = seek;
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
        (self.who, self.visitor) = (hit.who, hit.visitor);
        self.seq += 1;
        let mut unit = std::mem::take(&mut self.unit);
        self.advance(&mut unit, hit);
        self.unit = unit;
        if self.rules.attribution != Attribution::Every || !self.split {
            return;
        }
        if hit.mask != 0 && (1..=self.values.len() + self.far.len()).contains(&hit.rank) {
            self.each.entry(hit.rank).or_default();
        }
        // Pour la suite d'une autre valeur, l'événement est là, mais ne valide rien.
        let mut each = std::mem::take(&mut self.each);
        for (rank, unit) in &mut each {
            let mask = if *rank == hit.rank { hit.mask } else { 0 };
            self.advance(unit, &Hit { mask, ..*hit });
        }
        self.each = each;
    }

    fn advance(&mut self, unit: &mut Unit, hit: &Hit) {
        let (rules, seq) = (&self.rules, self.seq);
        if hit.mask == 0 && hit.excluded == 0 && rules.order != Order::Strict {
            return;
        }
        let begins = hit.entry.is_some() && (hit.mask & 1 == 1 || (rules.order == Order::Any && hit.mask != 0));
        if begins {
            unit.last = Some(hit.ts);
        }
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
            let (bucket, _, mut machine) = unit.live.pop_front().expect("il vient d'être lu");
            unit.shelve(self.entry(bucket, &machine.result(&self.rules)));
            self.free(machine);
        }
        if let Some(bucket) = hit.entry.filter(|_| begins) {
            // Deux visites peuvent se croiser : le pas de l'une n'est pas toujours le dernier ouvert.
            match unit.live.iter_mut().find(|(same, ..)| *same == bucket) {
                Some((_, last, _)) => *last = hit.ts,
                None => unit.live.push_back((bucket, hit.ts, self.spare.pop().unwrap_or_default())),
            }
        }
        for (bucket, _, machine) in &mut unit.live {
            machine.push(&self.rules, hit, seq, hit.entry == Some(*bucket));
        }
    }

    /// Rang de la valeur d'un chemin ; None : il n'en a pas.
    fn value(&self, path: &Path) -> Option<usize> {
        let step = self.rules.valued(path).filter(|_| self.split && path.len > 0)?;
        Some(usize::from(path.places[step].rank))
    }

    fn entry(&self, bucket: usize, path: &Path) -> Entry {
        Entry { bucket, len: path.len, out: path.out, value: self.value(path) }
    }

    fn free(&mut self, mut machine: Machine) {
        machine.clear();
        self.spare.push(machine);
    }

    /// Les lignes où se compte une suite. `line` : la valeur qu'elle suit ; 0 pour l'ensemble, et la valeur de son
    /// chemin.
    fn lines(&mut self, value: Option<usize>, line: usize) -> Vec<&mut Tally> {
        if line > 0 {
            return self.values.get_mut(line - 1).into_iter().collect();
        }
        let value = value.map(|rank| match rank.checked_sub(1) {
            Some(rank) if rank < self.values.len() => &mut self.values[rank],
            _ => &mut self.rest,
        });
        [Some(&mut self.whole), value].into_iter().flatten().collect()
    }

    /// Compte ce qu'a fait une personne, une fois lue en entier. `line` : la valeur que suit cette suite ; 0 pour
    /// l'ensemble.
    fn count(&mut self, unit: &mut Unit, line: usize) {
        let (path, settled) = (unit.whole.result(&self.rules), unit.settled.result(&self.rules));
        while let Some((bucket, _, mut machine)) = unit.live.pop_front() {
            unit.shelve(self.entry(bucket, &machine.result(&self.rules)));
            self.free(machine);
        }
        if let Some(bucket) = unit.entry.take() {
            unit.shelve(self.entry(bucket, &path));
        }
        unit.whole.clear();
        unit.settled.clear();
        let (done, last) = (std::mem::take(&mut unit.done), unit.last.take());
        if path.len == 0 {
            return;
        }
        // Une exclusion la fait sortir partout : ses pas aussi.
        if path.out {
            self.excluded += u64::from(line == 0);
            return;
        }
        let visitor = self.exempt.then_some(self.visitor);
        let rank = if line > 0 { Some(line) } else { self.value(&path) };
        if let Some(far) = rank.and_then(|rank| self.far.get_mut(rank.checked_sub(self.values.len() + 1)?)) {
            *far += 1;
        }
        let steps = path.steps();
        let gap = |from: usize, to: usize| ((steps[to].ts - steps[from].ts).max(0) / 1000).unsigned_abs();
        for tally in self.lines(self.value(&path), line) {
            for rank in 0..steps.len() {
                tally.reached[rank].add(visitor);
                if let Some(before) = rank.checked_sub(1) {
                    tally.gaps[before].add(gap(before, rank));
                }
            }
        }
        self.sought(&path, &done, line);
        let whole = self.rules.steps;
        for one in done.iter().filter(|one| one.len > 0 && !one.out) {
            for tally in self.lines(one.value, line) {
                tally.entered[one.bucket].add(visitor);
                if one.len == whole {
                    tally.converted[one.bucket].add(visitor);
                }
            }
        }
        if settled.len > 0 && !settled.out {
            for tally in self.lines(self.value(&settled), line) {
                tally.settled[..settled.len].iter_mut().for_each(|count| *count += 1);
            }
        }
        if line > 0 {
            return;
        }
        if let Some(Halt { step, missed }) = self.stop
            && steps.len() > step
            && (!missed || steps.len() == step + 1)
            && self.stops.len() <= MOST_STOPS
        {
            let any = self.rules.order == Order::Any;
            let pass = |rank: usize| {
                let Place { ts, event, series, .. } = steps[rank];
                Pass { ts, event, series: if any { series } else { rank as u8 } }
            };
            let (at, before) = (pass(step), step.checked_sub(1).map(pass));
            let tied = |rank: &usize| {
                let ts = steps[*rank].ts;
                ts == at.ts || before.is_some_and(|before| rank + 1 < step && ts == before.ts)
            };
            let near = (0..step).filter(tied).map(|rank| steps[rank].event).collect();
            self.stops.push(Stop { who: self.who, visitor: self.visitor, visit: steps[step].visit, at, before, near });
        }
        let open = self.rules.window.zip(last).is_some_and(|(window, last)| last + window > self.now);
        self.running += u64::from(open && steps.len() < self.rules.steps);
        let traced = if self.rules.window.is_some() { &settled } else { &path };
        if self.traces.len() < self.trace
            && !traced.out
            && let [first, ..] = traced.steps()
        {
            let until = traced.steps().get(self.rules.steps - 1).map(|last| last.ts);
            self.traces.push(Trace { who: self.who, visit: first.visit, from: first.ts, until });
        }
        let (from, to) = self.rules.timing;
        if steps.len() > to {
            self.timing.add(gap(from, to));
        }
        if let Some(step) = self.rules.valued(&path) {
            self.valued_at[step] += 1;
        }
    }

    fn sought(&mut self, path: &Path, done: &[Entry], line: usize) {
        let Some(Seek { step, missed, bucket }) = self.seek.filter(|_| self.found.len() < MOST_FOUND) else { return };
        // Avec une même valeur du début à la fin, chaque valeur a sa propre suite.
        let every = self.split && self.rules.attribution == Attribution::Every;
        if line != usize::from(every) {
            return;
        }
        let fits = |len: usize, value: Option<usize>| {
            let deep = if missed { len == step + 1 } else { len > step };
            deep && (!self.split || every || value == Some(1))
        };
        let counted = match bucket {
            None => fits(path.len, self.value(path)),
            Some(bucket) => done.iter().any(|one| one.bucket == bucket && !one.out && fits(one.len, one.value)),
        };
        if counted {
            self.found.push(self.visitor);
        }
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

    /// Rangs des valeurs qui comptent le plus, dans cet ordre. Celles que personne ne porte n'en sont pas.
    pub fn best(&mut self, most: usize) -> Vec<usize> {
        self.close();
        // Une valeur sans suite retenue peut avoir des entrées : celles d'une personne revenue sous une autre.
        let near = self.values.iter().map(|one| (one.reached[0].visits, one.entries() + one.settled[0]));
        let weights: Vec<_> = near.chain(self.far.iter().map(|count| (*count, 0))).collect();
        let mut order: Vec<usize> = (0..weights.len()).filter(|rank| weights[*rank] != (0, 0)).collect();
        order.sort_by_key(|rank| std::cmp::Reverse(weights[*rank]));
        // Une personne peut y être sous plusieurs valeurs : elles ne s'additionnent pas.
        self.more |= self.rules.attribution == Attribution::Every && order.len() > most;
        order.truncate(most);
        order
    }

    /// Vrai si tout est connu de ces valeurs, et pas leurs seules entrées.
    pub fn knows(&self, ranks: &[usize]) -> bool {
        ranks.iter().all(|rank| *rank < self.values.len())
    }

    /// Garde ces valeurs, dans cet ordre, et réunit les autres au reste.
    pub fn keep(&mut self, ranks: &[usize]) {
        if self.rules.attribution != Attribution::Every {
            let others = (0..self.values.len()).filter(|rank| !ranks.contains(rank));
            others.for_each(|rank| self.rest.merge(&self.values[rank]));
        }
        self.values = ranks.iter().map(|rank| self.values[*rank].clone()).collect();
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
            traces: self.traces,
            found: self.found,
            more: self.more,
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
        let mut calculator =
            Calculator::new(rules.clone(), single, (values > 0).then_some(values), buckets, now, false);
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

    /// La même chose, avec des événements du même instant.
    fn tied(dice: &mut Dice, steps: usize, count: u64) -> Vec<Hit> {
        let mut second = 0;
        let mut hits = random(dice, steps, count);
        for hit in &mut hits {
            second += dice.below(2) as i64;
            hit.ts = second * 1000;
        }
        hits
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
        hits.iter().enumerate().for_each(|(rank, hit)| machine.push(rules, hit, rank as u32 + 1, true));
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

    /// Au même instant, dans un ordre inconnu : la profondeur est celle du meilleur ordre.
    #[test]
    fn events_of_one_instant_go_where_they_serve_best() {
        fn deepest(rules: &Rules, hits: &[Hit], path: &mut Vec<usize>) -> usize {
            let mut best = path.len();
            for (rank, hit) in hits.iter().enumerate() {
                let follows = path.last().is_none_or(|last| hits[*last].ts <= hit.ts);
                let near = path.first().is_none_or(|first| rules.within(hits[*first].ts, hit.ts));
                if path.len() < rules.steps
                    && hit.mask >> path.len() & 1 == 1
                    && follows
                    && near
                    && !path.contains(&rank)
                {
                    path.push(rank);
                    best = best.max(deepest(rules, hits, path));
                    path.pop();
                }
            }
            best
        }
        let mut dice = Dice(7);
        for _ in 0..6000 {
            let steps = 2 + dice.below(4) as usize;
            let window = (dice.below(2) > 0).then(|| dice.below(3) as i64 * 1000);
            let rules = Rules { window, earliest: window.is_none() && dice.below(2) > 0, ..rules(steps, Order::Loose) };
            let hits = tied(&mut dice, steps, 7);
            let masks: Vec<(i64, u16)> = hits.iter().map(|hit| (hit.ts / 1000, hit.mask)).collect();
            assert_eq!(kept(&rules, &hits).len(), deepest(&rules, &hits, &mut Vec::new()), "{window:?} {masks:?}");
        }
    }

    #[test]
    fn a_person_counts_once_in_a_step_even_after_the_window() {
        let rules = Rules { window: Some(10_000), exclude: vec![(0, 1)], ..rules(2, Order::Loose) };
        let on = |bucket: usize, hit: Hit| Hit { entry: Some(bucket), ..hit };
        let read = |hits: &[Hit]| {
            let whole = run(&rules, false, 0, 2, i64::MAX, hits).whole;
            (whole.reached, whole.entered, whole.converted)
        };
        let twice = [on(0, at(1, &[0])), on(0, at(50, &[0])), on(0, at(55, &[1]))];
        assert_eq!(read(&twice), (vec![1, 1], vec![1, 0], vec![1, 0]));
        // Deux visites qui se croisent de part et d'autre d'un pas.
        let crossed = [on(0, at(1, &[0])), on(1, at(2, &[0])), on(0, at(3, &[0]))];
        assert_eq!(read(&crossed), (vec![1, 0], vec![1, 1], vec![0, 0]));
        // Écartée par une exclusion, elle sort de tous ses pas.
        let out =
            [on(0, at(1, &[0])), on(1, at(50, &[0])), Hit { excluded: 1, ..on(1, at(51, &[])) }, on(1, at(52, &[1]))];
        assert_eq!(read(&out), (vec![0, 0], vec![0, 0], vec![0, 0]));
    }

    #[test]
    fn the_values_shown_are_those_that_count_most() {
        let given = rules(2, Order::Loose);
        let of = |who: i64, rank: usize, step: usize| Hit { who, visitor: who, rank, ..at(step as i64 + 1, &[step]) };
        // La valeur 1 n'est jamais retenue ; la 3 l'est deux fois, la 2 une fois, la 4 aussi.
        let mut calculator = Calculator::new(given, true, Some(4), 1, 0, false);
        for hit in [of(1, 3, 0), of(1, 1, 1), of(2, 3, 0), of(3, 2, 0), of(3, 1, 1), of(4, 4, 0), of(5, 0, 0)] {
            calculator.push(&hit);
        }
        let best = calculator.best(2);
        assert_eq!((&best[..], calculator.knows(&best)), (&[2, 1][..], true));
        calculator.keep(&best);
        let outcome = calculator.finish();
        let reached: Vec<_> = outcome.values.iter().map(|one| one.reached.clone()).collect();
        assert_eq!((reached, outcome.rest.reached, outcome.more), (vec![vec![2, 1], vec![1, 1]], vec![2, 0], false));
        // Sans valeur à montrer, tout est dans le reste.
        let mut none = Calculator::new(rules(2, Order::Loose), true, Some(0), 1, 0, false);
        none.push(&of(1, 0, 0));
        assert_eq!(none.finish().rest.reached, [1, 0]);
    }

    #[test]
    fn a_value_the_base_ranked_low_is_seen_when_it_counts() {
        for attribution in [Attribution::First, Attribution::Last, Attribution::Every] {
            let given = Rules { attribution, ..rules(2, Order::Loose) };
            let of =
                |who: i64, rank: usize, step: usize| Hit { who, visitor: who, rank, ..at(step as i64 + 1, &[step]) };
            let mut calculator = Calculator::new(given, true, Some(1), 1, 0, false).watching(2);
            for hit in [of(1, 3, 0), of(2, 3, 0), of(3, 1, 0), of(4, 2, 1), of(5, 4, 0)] {
                calculator.push(&hit);
            }
            let best = calculator.best(1);
            assert_eq!((&best[..], calculator.knows(&best)), (&[2][..], false), "{attribution:?}");
            assert_eq!(calculator.finish().more, attribution == Attribution::Every);
        }
    }

    /// Revenue par une autre campagne, une personne y entre aussi, même si son chemin garde la première.
    #[test]
    fn a_value_with_entries_only_is_not_lost() {
        let given = Rules { window: Some(10_000), ..rules(2, Order::Loose) };
        let of = |rank: usize, bucket: usize, second: i64| Hit { rank, entry: Some(bucket), ..at(second, &[0]) };
        let mut calculator = Calculator::new(given, false, Some(2), 2, i64::MAX, false);
        [of(1, 0, 1), of(2, 1, 500)].iter().for_each(|hit| calculator.push(hit));
        let best = calculator.best(5);
        calculator.keep(&best);
        let entered: Vec<_> = calculator.finish().values.into_iter().map(|one| (one.reached[0], one.entered)).collect();
        assert_eq!(entered, [(1, vec![1, 0]), (0, vec![0, 1])]);
    }

    /// Mode sans bandeau : ajouter une étape à la fin ne change aucun nombre des étapes d'avant.
    #[test]
    fn a_step_added_at_the_end_says_nothing_of_the_others() {
        let mut dice = Dice(42);
        for _ in 0..300 {
            let mut hits: Vec<Hit> = Vec::new();
            for who in 0..30 {
                hits.extend(tied(&mut dice, 4, 10).into_iter().map(|hit| Hit { who, visitor: who, ..hit }));
            }
            let read = |steps: usize| {
                let rules = Rules { earliest: true, ..rules(steps, Order::Loose) };
                let mut calculator = Calculator::new(rules, true, None, 1, i64::MAX, true);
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

    /// Dans un ordre strict, la profondeur est celle du meilleur ordre possible des événements d'un même instant.
    #[test]
    fn a_strict_order_takes_the_best_order_of_one_instant() {
        /// Tous les ordres possibles, un instant après l'autre.
        fn orders(hits: &[Hit], done: &mut Vec<Hit>, left: &mut Vec<usize>, see: &mut dyn FnMut(&[Hit])) {
            let Some(now) = left.iter().map(|rank| hits[*rank].ts).min() else { return see(done) };
            for at in 0..left.len() {
                if hits[left[at]].ts == now {
                    let rank = left.remove(at);
                    done.push(hits[rank]);
                    orders(hits, done, left, see);
                    done.pop();
                    left.insert(at, rank);
                }
            }
        }
        let mut dice = Dice(11);
        for _ in 0..4000 {
            let steps = 2 + dice.below(3) as usize;
            let window = (dice.below(2) > 0).then(|| dice.below(4) as i64 * 1000);
            let rules = Rules { window, ..rules(steps, Order::Strict) };
            let hits = tied(&mut dice, steps, 6);
            let mut best = 0;
            orders(&hits, &mut Vec::new(), &mut (0..hits.len()).collect(), &mut |hits| {
                best = best.max(every(&rules, hits).iter().map(Vec::len).max().unwrap_or_default());
            });
            let masks: Vec<(i64, u16)> = hits.iter().map(|hit| (hit.ts / 1000, hit.mask)).collect();
            assert_eq!(kept(&rules, &hits).len(), best, "{window:?} {masks:?}");
        }
    }

    #[test]
    fn a_step_never_reached_gives_no_value() {
        for attribution in [Attribution::First, Attribution::Last, Attribution::Step, Attribution::Every] {
            let given = Rules { attribution, ..rules(2, Order::Loose) };
            let outcome = run(&given, true, 1, 1, 0, &[Hit { rank: 1, ..at(1, &[1]) }]);
            assert_eq!((outcome.whole.reached, outcome.rest.reached), (vec![0, 0], vec![0, 0]), "{attribution:?}");
        }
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
            (vec![1, 0], vec![1, 0], 1),
            "sa première entrée est passée, la seconde court encore"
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

    #[test]
    fn at_the_same_instant_a_step_is_not_its_own_exclusion() {
        let rules = Rules { exclude: vec![(0, 2)], ..rules(3, Order::Loose) };
        let barred = |hit: Hit| Hit { excluded: 1, ..hit };
        // Deux événements exclus à l'instant de la dernière étape : l'un d'eux l'a franchie, rien n'est entre les deux.
        let twice = [at(1, &[0]), barred(at(2, &[1, 2])), barred(at(3, &[1, 2])), barred(at(3, &[1, 2]))];
        let done = run(&rules, true, 0, 1, 0, &twice);
        assert_eq!((done.whole.reached, done.excluded), (vec![1, 1, 1], 0));
        // Un seul, avant elle, et qui n'est pas une étape : la visite sort.
        let once = [at(1, &[0]), at(2, &[1]), barred(at(3, &[])), at(4, &[2])];
        let done = run(&rules, true, 0, 1, 0, &once);
        assert_eq!((done.whole.reached, done.excluded), (vec![0, 0, 0], 1));
    }

    #[test]
    fn in_any_order_the_latest_start_wins_at_the_same_instant() {
        let hits = [at(1, &[1]), at(5, &[0, 1]), at(5, &[1])];
        assert_eq!(run(&rules(2, Order::Any), true, 0, 1, 0, &hits).whole.median, [Some(0.0)]);
    }
}
