//! Parcours : ce que les visites enchaînent, étape par étape, sous la forme d'un graphe prêt à dessiner.
//!
//! Chaque visite fournit une suite de pages ou d'événements. Une page rechargée ne compte qu'une fois, comme les pages
//! d'un même regroupement qui se suivent ; un événement refait compte chaque fois. Une étape se désigne par sa distance au
//! bout fixe : le départ, ou l'arrivée quand seule elle est donnée ([`Rules::backward`]).
//!
//! La mémoire est bornée, en octets pour les noms : une adresse, que n'importe qui peut envoyer, en fait jusqu'à quatre
//! mille. D'une visite, seules restent les étapes qui se montrent. Au-delà de [`MOST_LINKS`] passages différents, une
//! seconde lecture ne compte que ceux des pages que la première a nommées.

use std::cmp::Reverse;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use serde::Serialize;
use utoipa::ToSchema;

use super::paths::{Stage, Through, fits};
use crate::error::AppError;
use crate::exempt;

/// Place des noms montrés à une étape ou une autre, au plus : 24 Mio, soit 170 000 adresses courtes.
const MOST_NAMES: usize = 24 << 20;
/// Place de ce qu'on retient des pages déjà vues, pour ne pas relire les motifs : 4 Mio.
const MOST_SEEN: usize = 4 << 20;
/// Ce que coûte un nom, en plus de ses lettres.
const NAME: usize = 128;
/// Étapes différentes, toutes distances réunies, au plus : environ 30 Mio.
const MOST_NODES: usize = 500_000;
/// Passages différents avant une seconde lecture, au plus : environ 20 Mio.
const MOST_LINKS: usize = 200_000;
/// Personnes retrouvées, au plus : 8 Mio.
pub const MOST_FOUND: usize = 1_000_000;

/// Ce qu'est une étape d'un parcours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PathOn)]
pub enum On {
    /// Une page, ou le motif qui en réunit plusieurs.
    Page,
    Event,
    /// Une étape de l'entonnoir suivi, par sa lettre.
    Step,
    /// Toutes les pages et tous les événements qui ne sont pas nommés à cette étape.
    Others,
    /// Ce qu'un parcours trop long passe sous silence entre son départ et son arrivée.
    More,
}

/// Ce qui fait un parcours.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    /// Ce qui s'enchaîne. Un départ ou une arrivée se voient toujours, même d'une autre sorte.
    pub through: Through,
    pub depth: usize,
    /// Pages nommées à chaque étape.
    pub nodes: usize,
    pub start: Option<Stage>,
    pub end: Option<Stage>,
    pub exclude: Vec<Stage>,
    pub groups: Vec<String>,
    /// Le bout fixe est l'arrivée : les étapes se comptent en reculant.
    pub backward: bool,
    /// Les deux bouts sont fixes : un parcours trop long se raccourcit au milieu.
    pub closed: bool,
    /// `*` n'y remplace rien.
    pub literal: bool,
    /// Mode sans bandeau : les pages de moins de cinq visiteurs rejoignent les autres, et les nombres sont à la dizaine.
    pub exempt: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = PathStop)]
pub struct Node {
    pub on: On,
    /// Chemin, motif, nom d'événement ou lettre d'étape ; vide pour `others` et `more`.
    pub value: String,
    pub count: u64,
}

/// Un passage d'une étape à la suivante.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[schema(as = PathFlow)]
pub struct Link {
    /// Rang de l'étape d'où il part.
    pub level: usize,
    /// Rang dans `levels[level]` ; null si la visite commence après cette étape-là.
    pub from: Option<usize>,
    /// Rang dans `levels[level + 1]` ; null si la visite finit là.
    pub to: Option<usize>,
    pub count: u64,
    /// Secondes de l'une à l'autre, en moyenne. Null aux bouts d'une visite, et sur un site mesuré sans bandeau ; entières
    /// dans un lien de partage.
    pub average: Option<f64>,
}

/// Les parcours suivis.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Walk {
    /// Parcours suivis.
    pub matched: u64,
    /// Dans l'ordre du temps.
    pub levels: Vec<Vec<Node>>,
    pub links: Vec<Link>,
}

/// Des personnes à retrouver : celles qui passent par là.
#[derive(Debug, Clone)]
pub struct Seek {
    /// Distance de `from` au bout fixe.
    pub step: usize,
    /// Ce qu'on y fait ; tous les parcours qui vont jusque-là si rien n'est dit.
    pub from: Option<(On, String)>,
    /// Ce qui vient aussitôt après.
    pub to: Option<(On, String)>,
    /// La visite finit là ; quand les étapes se comptent en reculant, elle y commence.
    pub missed: bool,
}

/// Des visites qui partagent un trait, et le temps qu'elles y mettent.
#[derive(Debug, Clone, Default)]
struct Flow {
    crowd: exempt::Crowd,
    millis: u64,
    timed: u64,
}

impl Flow {
    fn merge(&mut self, other: &Self) {
        self.crowd.merge(&other.crowd);
        self.millis += other.millis;
        self.timed += other.timed;
    }
}

/// Une étape d'une visite, sous le nom qui la compte.
#[derive(Debug, Clone)]
struct Stop {
    on: On,
    name: Arc<str>,
    /// La page que l'on y voit, dont un rechargement ne compte pas ; None pour un événement, ou si elle en réunit
    /// plusieurs.
    page: Option<Arc<str>>,
    visit: i64,
    ts: i64,
}

/// Ce que devient une page ou un événement.
#[derive(Debug, Clone)]
struct Seen {
    /// None : passé sous silence.
    name: Option<Arc<str>>,
    start: bool,
    end: bool,
}

const OTHERS: u32 = 0;
const MORE: u32 = 1;
/// Le bout d'une visite, à la place d'une étape.
const EDGE: u32 = u32::MAX;

pub struct Walker {
    rules: Rules,
    /// Rang de chaque nom ; les deux premiers sont réservés.
    names: Vec<(On, Arc<str>)>,
    ranks: HashMap<(On, Arc<str>), u32>,
    /// Pages, puis événements déjà vus.
    seen: [HashMap<Arc<str>, Seen>; 2],
    /// Place que prennent les noms, puis ce qu'on a déjà vu.
    weight: [usize; 2],
    matched: exempt::Crowd,
    /// Par distance au bout fixe.
    nodes: Vec<HashMap<u32, exempt::Crowd>>,
    /// Distance de l'étape la plus proche du bout fixe, son nom, et celui de l'autre.
    links: HashMap<(usize, u32, u32), Flow>,
    /// Seconde lecture : les noms gardés à chaque distance.
    kept: Option<Vec<Vec<u32>>>,
    /// Trop de passages différents : il en faut une seconde.
    full: bool,
    seek: Option<Seek>,
    found: Vec<i64>,
    /// La visite en cours, de son départ à son arrivée : ce qui s'en montre, et le nombre de ses étapes.
    way: VecDeque<Stop>,
    long: usize,
    /// Plus rien de ce qui suit ne compte : l'arrivée est atteinte, ou la dernière étape montrée passée.
    over: bool,
    /// Quelque chose est passé sous silence depuis la dernière étape.
    hushed: bool,
}

/// Une demande qui ne tiendrait pas dans la mémoire.
fn heavy() -> AppError {
    AppError::TooHeavy(
        "Trop de pages différentes pour suivre leur enchaînement : choisissez une période plus courte, ou une analyse \
         qui les réunit, par exemple /produit/*."
            .into(),
    )
}

impl Walker {
    pub fn new(rules: Rules, seek: Option<Seek>) -> Self {
        let names: Vec<(On, Arc<str>)> = vec![(On::Others, "".into()), (On::More, "".into())];
        Self {
            nodes: vec![HashMap::new(); rules.depth],
            ranks: names.iter().cloned().zip(0..).collect(),
            names,
            rules,
            seen: Default::default(),
            weight: [0; 2],
            matched: Default::default(),
            links: HashMap::new(),
            kept: None,
            full: false,
            seek,
            found: Vec::new(),
            way: VecDeque::new(),
            long: 0,
            over: false,
            hushed: false,
        }
    }

    fn name(&mut self, on: On, value: &Arc<str>) -> Result<u32, AppError> {
        let key = (on, value.clone());
        if let Some(rank) = self.ranks.get(&key) {
            return Ok(*rank);
        }
        self.weight[0] += value.len() + NAME;
        if self.weight[0] > MOST_NAMES {
            return Err(heavy());
        }
        let rank = self.names.len() as u32;
        self.names.push(key.clone());
        self.ranks.insert(key, rank);
        Ok(rank)
    }

    fn look(&mut self, page: bool, value: &str) -> Seen {
        if let Some(seen) = self.seen[usize::from(!page)].get(value) {
            return seen.clone();
        }
        let rules = &self.rules;
        let same = |wanted: &str| wanted == value || (!rules.literal && fits(wanted, value));
        let group = rules.groups.iter().filter(|_| page).find(|pattern| same(pattern));
        let is = |stage: &Stage| match stage {
            Stage::Page(wanted) => page && (same(wanted) || group == Some(wanted)),
            Stage::Event(wanted) => !page && wanted == value,
        };
        let (start, end) = (rules.start.as_ref().is_some_and(is), rules.end.as_ref().is_some_and(is));
        let read = match rules.through {
            Through::Pages => page,
            Through::Events => !page,
            Through::All => true,
        };
        // Un départ ou une arrivée se voient toujours.
        let shown = start || end || (read && !rules.exclude.iter().any(is));
        let value: Arc<str> = value.into();
        let seen = Seen { name: shown.then(|| group.map_or(value.clone(), |group| group.as_str().into())), start, end };
        let weight = value.len() + seen.name.as_ref().map_or(0, |name| name.len()) + NAME;
        if self.weight[1] + weight <= MOST_SEEN {
            self.weight[1] += weight;
            self.seen[usize::from(!page)].insert(value, seen.clone());
        }
        seen
    }

    /// Ajoute une page vue, ou un événement, au parcours en cours. Ils arrivent dans l'ordre ; `visit` : celle où il a lieu.
    pub fn push(&mut self, page: bool, value: &str, visit: i64, ts: i64) {
        if self.over {
            return;
        }
        let Seen { name, start, end } = self.look(page, value);
        let Some(name) = name else {
            self.hushed = true;
            return;
        };
        let (from, alone) = (self.rules.start.is_some(), self.long == 1);
        if from && self.long == 0 && !start {
            return;
        }
        let hushed = std::mem::take(&mut self.hushed);
        if let Some(last) = self.way.back_mut().filter(|last| page && last.visit == visit) {
            let again = last.page.as_deref() == Some(value);
            // Aller du départ à l'arrivée en fait deux, même sous un seul nom ; recharger la page du départ, non.
            let arrives = end && from && alone && (hushed || !again);
            if (again && last.on == On::Step) || (last.on == On::Page && last.name == name && !arrives) {
                if !again {
                    last.page = None;
                }
                if end && !(from && alone) {
                    (last.ts, self.over) = (ts, true);
                }
                return;
            }
        }
        // L'arrivée vient après le départ, même quand c'est la même page.
        let arrived = end && !(from && self.long == 0);
        let on = if page { On::Page } else { On::Event };
        self.add(Stop { on, name, page: page.then(|| value.into()), visit, ts });
        self.over |= arrived;
    }

    /// Ajoute une étape de l'entonnoir suivi, par sa lettre. `page` : celle qu'on y voit, dont un rechargement ne compte pas
    /// pour une page de plus.
    pub fn step(&mut self, letter: &str, page: Option<&str>, visit: i64, ts: i64) {
        let again = |last: &mut Stop| {
            last.on == On::Page && page.is_some() && last.page.as_deref() == page && last.visit == visit
        };
        if self.way.pop_back_if(again).is_some() {
            self.long -= 1;
        }
        self.hushed = false;
        self.add(Stop { on: On::Step, name: letter.into(), page: page.map(Into::into), visit, ts });
    }

    /// Ne garde que ce qui se montrera : les premières étapes, les dernières, ou, entre deux bouts, les premières et
    /// l'arrivée.
    fn add(&mut self, stop: Stop) {
        self.long += 1;
        let full = self.way.len() == self.rules.depth;
        if full && self.rules.closed {
            self.way.pop_back();
        } else if full && self.rules.backward {
            self.way.pop_front();
        } else if full {
            self.over = true;
            return;
        }
        self.way.push_back(stop);
    }

    /// Compte la visite en cours si elle passe par là, et passe à la suivante.
    pub fn close(&mut self, visitor: i64) -> Result<(), AppError> {
        let depth = self.rules.depth;
        let mut way = std::mem::take(&mut self.way);
        let long = std::mem::take(&mut self.long) > depth;
        let arrived = std::mem::take(&mut self.over) || self.rules.end.is_none();
        self.hushed = false;
        if way.is_empty() || !arrived {
            return Ok(());
        }
        if self.rules.backward {
            way.make_contiguous().reverse();
        }
        // Chacune par sa distance au bout fixe, et l'instant s'il se connaît.
        let mut stops: Vec<(u32, Option<i64>)> = Vec::with_capacity(way.len());
        for (rank, stop) in way.iter().enumerate() {
            stops.push(if long && self.rules.closed && rank + 2 == depth {
                (MORE, None)
            } else {
                (self.name(stop.on, &stop.name)?, Some(stop.ts))
            });
        }
        // Au-delà de la dernière étape montrée, on ne dit pas que la visite s'arrête.
        let over = !long && !self.rules.closed;
        if self.passes(&stops, over) && self.found.len() < MOST_FOUND {
            self.found.push(visitor);
        }
        let visitor = self.rules.exempt.then_some(visitor);
        self.matched.add(visitor);
        for (step, (name, ts)) in stops.iter().enumerate() {
            self.nodes[step].entry(*name).or_default().add(visitor);
            let (next, taken) = match stops.get(step + 1) {
                Some((next, at)) => (*next, ts.zip(*at).map(|(ts, at)| ts.abs_diff(at))),
                None if over && step + 1 < depth => (EDGE, None),
                None => continue,
            };
            let key = match &self.kept {
                Some(kept) => (step, gathered(kept, step, *name), gathered(kept, step + 1, next)),
                None => (step, *name, next),
            };
            if self.full || (self.links.len() >= MOST_LINKS && !self.links.contains_key(&key)) {
                self.full = true;
                continue;
            }
            let flow = self.links.entry(key).or_default();
            flow.crowd.add(visitor);
            flow.millis += taken.unwrap_or_default();
            flow.timed += u64::from(taken.is_some());
        }
        if self.nodes.iter().map(HashMap::len).sum::<usize>() > MOST_NODES { Err(heavy()) } else { Ok(()) }
    }

    /// Vrai si l'on cherche les personnes de ce parcours.
    fn passes(&self, stops: &[(u32, Option<i64>)], over: bool) -> bool {
        let Some(Seek { step, from, to, missed }) = &self.seek else { return false };
        let at = |rank: Option<usize>, (on, value): &(On, String)| {
            rank.and_then(|rank| stops.get(rank)).is_some_and(|(name, _)| {
                let (is, called) = &self.names[*name as usize];
                (*is, &**called) == (*on, value.as_str())
            })
        };
        let next = if self.rules.backward { step.checked_sub(1) } else { Some(step + 1) };
        stops.len() > *step
            && from.as_ref().is_none_or(|from| at(Some(*step), from))
            && to.as_ref().is_none_or(|to| at(next, to))
            && (!missed || (over && stops.len() == step + 1 && stops.len() < self.rules.depth))
    }

    /// Qui passe par là, plusieurs fois peut-être ([`Seek`]).
    pub fn found(self) -> Vec<i64> {
        self.found
    }

    fn shown(&self, crowd: &exempt::Crowd) -> u64 {
        if self.rules.exempt { crowd.shown() } else { crowd.visits }
    }

    /// Les parcours, une fois tout lu ; None s'il faut tout relire. Tout s'y calcule sur les nombres montrés, exacts ou à la
    /// dizaine selon le mode : leur ordre, et la page que la limite garde, n'en disent pas plus.
    pub fn finish(&mut self) -> Option<Walk> {
        // Par distance : les étapes nommées, et le reste.
        let mut kept: Vec<Vec<u32>> = Vec::new();
        let mut levels: Vec<Vec<Node>> = Vec::new();
        for counts in &self.nodes {
            let mut sorted: Vec<(u64, u32, &exempt::Crowd)> =
                counts.iter().map(|(name, crowd)| (self.shown(crowd), *name, crowd)).collect();
            sorted.sort_by(|a, b| {
                let name = |rank: u32| &self.names[rank as usize];
                (Reverse(a.0), name(a.1)).cmp(&(Reverse(b.0), name(b.1)))
            });
            // Une étape de l'entonnoir, et ce qu'on passe sous silence, se nomment toujours.
            let own = |name: u32| name == MORE || self.names[name as usize].0 == On::Step;
            let mut left = self.rules.nodes;
            let (top, rest): (Vec<_>, Vec<_>) = sorted.into_iter().partition(|(count, name, _)| {
                let named = *count > 0 && (own(*name) || left > 0);
                left -= usize::from(named && !own(*name));
                named
            });
            let mut others = exempt::Crowd::default();
            rest.iter().for_each(|(_, _, crowd)| others.merge(crowd));
            let mut level: Vec<Node> = Vec::with_capacity(top.len() + 1);
            for (count, name, _) in &top {
                let (on, value) = &self.names[*name as usize];
                level.push(Node { on: *on, value: value.to_string(), count: *count });
            }
            if self.shown(&others) > 0 {
                level.push(Node { on: On::Others, value: String::new(), count: self.shown(&others) });
            }
            // Les étapes suivantes ont moins de visites encore.
            if level.is_empty() {
                break;
            }
            kept.push(top.iter().map(|(_, name, _)| *name).collect());
            levels.push(level);
        }
        if self.full {
            self.nodes.iter_mut().for_each(HashMap::clear);
            self.links.clear();
            self.found.clear();
            (self.matched, self.kept, self.full) = (Default::default(), Some(kept), false);
            return None;
        }

        let mut merged: HashMap<(usize, u32, u32), Flow> = HashMap::new();
        for ((step, near, far), flow) in self.links.iter().filter(|((step, ..), _)| *step < kept.len()) {
            let key = (*step, gathered(&kept, *step, *near), gathered(&kept, *step + 1, *far));
            merged.entry(key).or_default().merge(flow);
        }
        let rank = |step: usize, name: u32| match name {
            EDGE => None,
            OTHERS => Some(kept[step].len()),
            name => kept[step].iter().position(|one| *one == name),
        };
        let last = levels.len().saturating_sub(1);
        let mut links = Vec::with_capacity(merged.len());
        for ((step, near, far), flow) in merged {
            let count = self.shown(&flow.crowd);
            // Au-delà de la dernière étape qui se montre, il n'y a rien à relier.
            if count == 0 || (far != EDGE && step + 1 >= kept.len()) {
                continue;
            }
            let (near, far) = (rank(step, near), rank(step + 1, far));
            let average =
                (flow.timed > 0 && !self.rules.exempt).then_some(flow.millis as f64 / flow.timed as f64 / 1000.0);
            links.push(if self.rules.backward {
                // La visite commence à la première étape : ce passage n'a pas d'étape d'avant à montrer.
                let level = last.checked_sub(step + 1);
                (level, Link { level: level.unwrap_or_default(), from: far, to: near, count, average })
            } else {
                (Some(step), Link { level: step, from: near, to: far, count, average })
            });
        }
        let mut links: Vec<Link> = links.into_iter().filter_map(|(level, link)| level.map(|_| link)).collect();
        if self.rules.backward {
            levels.reverse();
        }
        // Par étape, du plus fréquent au plus rare, puis par nom.
        let named = |level: usize, rank: Option<usize>| {
            let node = rank.map(|rank| &levels[level][rank]);
            (node.is_none(), node.map(|node| (node.on, &node.value)))
        };
        links.sort_by(|a, b| {
            let order = |link: &Link| (link.level, Reverse(link.count));
            order(a)
                .cmp(&order(b))
                .then_with(|| named(a.level, a.from).cmp(&named(b.level, b.from)))
                .then_with(|| named(a.level + 1, a.to).cmp(&named(b.level + 1, b.to)))
        });
        Some(Walk { matched: self.shown(&self.matched), levels, links })
    }
}

/// Le nom sous lequel une étape se montre à cette distance : le sien, ou le reste.
fn gathered(kept: &[Vec<u32>], step: usize, name: u32) -> u32 {
    if name == EDGE || kept.get(step).is_some_and(|kept| kept.contains(&name)) { name } else { OTHERS }
}

impl Walk {
    /// Ce qui en sort par un lien de partage : ni page, ni passage de moins de cinq visites. Le reste est à la dizaine :
    /// d'une étape à ses passages, ou d'une période à une autre, une soustraction rendrait ce qui se tait. Les temps moyens
    /// sont à la seconde : multipliés par le vrai nombre de visites, les exacts tomberaient juste, et le diraient.
    pub fn shared(self) -> Self {
        let few = |count: u64| exempt::rounded_u64(count) == 0;
        // Pour chaque étape : le nouveau rang de chacun de ses noms, dont le dernier réunit les plus petits.
        let mut ranks: Vec<Vec<usize>> = Vec::with_capacity(self.levels.len());
        let mut levels: Vec<Vec<Node>> = Vec::with_capacity(self.levels.len());
        for level in self.levels {
            let small = |node: &Node| node.on == On::Others || few(node.count);
            let mut kept: Vec<Node> = level.iter().filter(|node| !small(node)).cloned().collect();
            let last = kept.len();
            let mut next = 0..last;
            ranks.push(level.iter().map(|node| if small(node) { last } else { next.next().unwrap_or(last) }).collect());
            let count = level.iter().filter(|node| small(node)).map(|node| node.count).sum();
            if count > 0 {
                kept.push(Node { on: On::Others, value: String::new(), count });
            }
            levels.push(kept);
        }
        let mut merged: BTreeMap<(usize, Option<usize>, Option<usize>), Link> = BTreeMap::new();
        for link in self.links {
            let from = link.from.map(|rank| ranks[link.level][rank]);
            let to = link.to.map(|rank| ranks[link.level + 1][rank]);
            match merged.entry((link.level, from, to)) {
                Entry::Vacant(place) => {
                    place.insert(Link { from, to, ..link });
                }
                Entry::Occupied(mut place) => {
                    let one = place.get_mut();
                    let count = one.count + link.count;
                    let whole = |link: &Link| link.average.map(|average| average * link.count as f64);
                    one.average = whole(one).zip(whole(&link)).map(|(a, b)| (a + b) / count as f64);
                    one.count = count;
                }
            }
        }
        // Un reste trop petit se tait aussi, avec ce qui y mène. Ses étapes sont les dernières de la leur.
        let shown = |level: usize, rank: Option<usize>| rank.is_none_or(|rank| !few(levels[level][rank].count));
        let mut links: Vec<Link> = merged.into_values().collect();
        links.retain(|link| !few(link.count) && shown(link.level, link.from) && shown(link.level + 1, link.to));
        levels.iter_mut().for_each(|level| level.retain(|node| !few(node.count)));
        // L'ordre ne dit rien de plus que les nombres montrés.
        let mut order: Vec<Vec<usize>> = Vec::with_capacity(levels.len());
        for level in &mut levels {
            level.iter_mut().for_each(|node| node.count = exempt::rounded_u64(node.count));
            let mut ranks: Vec<usize> = (0..level.len()).collect();
            ranks.sort_by(|a, b| {
                let key = |rank: usize| (level[rank].on == On::Others, Reverse(level[rank].count), level[rank].on);
                key(*a).cmp(&key(*b)).then_with(|| level[*a].value.cmp(&level[*b].value))
            });
            *level = ranks.iter().map(|rank| level[*rank].clone()).collect();
            order.push(ranks);
        }
        let place =
            |level: usize, rank: Option<usize>| rank.and_then(|rank| order[level].iter().position(|one| *one == rank));
        for link in &mut links {
            link.count = exempt::rounded_u64(link.count);
            link.average = link.average.map(f64::round);
            (link.from, link.to) = (place(link.level, link.from), place(link.level + 1, link.to));
        }
        let last = usize::MAX;
        links.sort_by_key(|link| (link.level, Reverse(link.count), link.from.unwrap_or(last), link.to.unwrap_or(last)));
        // Une étape dont rien ne se montre, à l'un des bouts, n'a pas lieu d'être.
        let lead = levels.iter().take_while(|level| level.is_empty()).count();
        levels.drain(..lead);
        levels.truncate(levels.iter().rposition(|level| !level.is_empty()).map_or(0, |last| last + 1));
        links.retain(|link| link.level >= lead);
        links.iter_mut().for_each(|link| link.level -= lead);
        Self { matched: exempt::rounded_u64(self.matched), levels, links }
    }
}

/// Réponse de `GET /paths`, telle qu'elle est servie depuis la première version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PathsResult {
    /// Visites de la période, toujours exactes.
    pub sessions_in_period: u64,
    /// Visites qui contiennent la page de départ (toutes, s'il n'y en a pas).
    pub matched: u64,
    pub levels: Vec<Vec<PathNode>>,
    pub links: Vec<PathLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PathNode {
    pub label: String,
    pub sessions: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PathLink {
    pub level: usize,
    pub from: String,
    pub to: String,
    pub sessions: u64,
}

pub const OTHER_PAGES: &str = "__autres__";
pub const EXIT: &str = "__sortie__";

impl PathsResult {
    /// `sessions` : visites de la période, avec ou sans page vue ; ce total reste exact.
    pub fn new(walk: Walk, sessions: u64) -> Self {
        let label = |node: &Node| if node.on == On::Others { OTHER_PAGES.to_string() } else { node.value.clone() };
        let at =
            |level: usize, rank: Option<usize>| rank.map_or(EXIT.to_string(), |rank| label(&walk.levels[level][rank]));
        let links = walk.links.iter().map(|link| PathLink {
            level: link.level,
            from: at(link.level, link.from),
            to: at(link.level + 1, link.to),
            sessions: link.count,
        });
        let nodes = |level: &Vec<Node>| {
            level.iter().map(|node| PathNode { label: label(node), sessions: node.count }).collect()
        };
        Self {
            sessions_in_period: sessions,
            matched: walk.matched,
            links: links.collect(),
            levels: walk.levels.iter().map(nodes).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(depth: usize, max_nodes: usize, start: Option<&str>, visits: &[&[&str]]) -> PathsResult {
        let start = start.map(|start| Stage::Page(start.into()));
        let mut walker = Walker::new(Rules { depth, nodes: max_nodes, start, ..Default::default() }, None);
        for (who, pages) in (1..).zip(visits) {
            pages.iter().for_each(|page| walker.push(true, page, 0, 0));
            walker.close(who).unwrap();
        }
        PathsResult::new(walker.finish().unwrap(), visits.len() as u64)
    }

    /// Mode sans bandeau : `(visites, pages)`, une visite par visiteur, ou toutes du même.
    fn exempt(depth: usize, max_nodes: usize, visits: &[(usize, &[&str])], alone: bool) -> PathsResult {
        let mut walker = Walker::new(Rules { depth, nodes: max_nodes, exempt: true, ..Default::default() }, None);
        let each = visits.iter().flat_map(|(n, pages)| std::iter::repeat_n(*pages, *n));
        for (session, pages) in (1..).zip(each) {
            pages.iter().for_each(|page| walker.push(true, page, 0, 0));
            walker.close(if alone { 1 } else { session }).unwrap();
        }
        PathsResult::new(walker.finish().unwrap(), visits.iter().map(|(n, _)| *n as u64).sum())
    }

    fn link(level: usize, from: &str, to: &str, sessions: u64) -> PathLink {
        PathLink { level, from: from.into(), to: to.into(), sessions }
    }

    #[test]
    fn levels_links_and_exits() {
        let r = run(3, 5, None, &[&["/", "/a", "/b", "/c"], &["/", "/a"], &["/", "/", "/b"], &["/x"]]);
        assert_eq!((r.sessions_in_period, r.matched), (4, 4));
        assert_eq!(
            r.levels[0],
            vec![PathNode { label: "/".into(), sessions: 3 }, PathNode { label: "/x".into(), sessions: 1 }]
        );
        assert_eq!(
            r.levels[1],
            vec![PathNode { label: "/a".into(), sessions: 2 }, PathNode { label: "/b".into(), sessions: 1 }]
        );
        assert_eq!(r.levels[2], vec![PathNode { label: "/b".into(), sessions: 1 }]);
        assert_eq!(
            r.links,
            vec![
                link(0, "/", "/a", 2),
                link(0, "/", "/b", 1), // le rechargement de « / » est ignoré
                link(0, "/x", EXIT, 1),
                link(1, "/a", "/b", 1),
                link(1, "/a", EXIT, 1),
                link(1, "/b", EXIT, 1),
                // La première visite continue au-delà du troisième niveau : pas de sortie comptée.
            ]
        );
    }

    #[test]
    fn groups_rare_pages_and_keeps_totals() {
        let visits: Vec<Vec<&str>> =
            vec![vec!["/", "/a"], vec!["/", "/a"], vec!["/", "/b"], vec!["/", "/c"], vec!["/", "/d"]];
        let refs: Vec<&[&str]> = visits.iter().map(Vec::as_slice).collect();
        let r = run(2, 2, None, &refs);
        assert_eq!(
            r.levels[1],
            vec![
                PathNode { label: "/a".into(), sessions: 2 },
                PathNode { label: "/b".into(), sessions: 1 },
                PathNode { label: OTHER_PAGES.into(), sessions: 2 }
            ]
        );
        assert_eq!(r.links, vec![link(0, "/", "/a", 2), link(0, "/", OTHER_PAGES, 2), link(0, "/", "/b", 1)]);
        assert_eq!(r.levels[1].iter().map(|n| n.sessions).sum::<u64>(), 5);
    }

    /// Mode sans bandeau : une page de moins de cinq visiteurs n'est pas nommée, et aucun nombre n'est exact.
    #[test]
    fn an_exempt_result_names_no_rare_page() {
        let visits: [(usize, &[&str]); 4] =
            [(14, &["/", "/a"]), (7, &["/", "/b"]), (4, &["/", "/c"]), (2, &["/", "/d", "/e"])];
        let r = exempt(3, 5, &visits, false);
        assert_eq!((r.sessions_in_period, r.matched), (27, 30), "le total de la période reste exact");
        let node = |label: &str, sessions| PathNode { label: label.into(), sessions };
        assert_eq!(
            r.levels,
            [vec![node("/", 30)], vec![node("/a", 10), node("/b", 10), node(OTHER_PAGES, 10)]],
            "/c et /d sont réunies ; le niveau de /e, deux visites, disparaît"
        );
        assert_eq!(
            r.links,
            [
                link(0, "/", "/a", 10),
                link(0, "/", "/b", 10),
                link(0, "/", OTHER_PAGES, 10),
                link(1, "/a", EXIT, 10),
                link(1, "/b", EXIT, 10),
            ],
            "les quatre sorties depuis /c valent zéro"
        );
        // Les mêmes visites, faites par une seule personne : rien que leur nombre.
        let r = exempt(3, 5, &visits, true);
        assert_eq!((r.sessions_in_period, r.matched), (27, 0));
        assert!(r.levels.is_empty() && r.links.is_empty());
    }

    /// Sept pages d'entrée montrées à 10 : la limite garde les premières par chemin, pas les plus vues.
    #[test]
    fn an_exempt_limit_does_not_follow_the_exact_order() {
        let pages: [(usize, &[&str]); 7] =
            [(12, &["/a"]), (14, &["/b"]), (13, &["/c"]), (11, &["/d"]), (10, &["/e"]), (9, &["/f"]), (8, &["/g"])];
        for limit in 2..=6 {
            let first = exempt(2, limit, &pages, false).levels.remove(0);
            let names: Vec<&str> = first.iter().map(|node| node.label.as_str()).collect();
            assert_eq!(names[..limit], ["/a", "/b", "/c", "/d", "/e", "/f"][..limit]);
            assert_eq!(names[limit..], [OTHER_PAGES]);
        }
    }

    #[test]
    fn starts_from_a_given_page() {
        let r = run(2, 5, Some("/a"), &[&["/", "/a", "/b"], &["/a"], &["/", "/c"]]);
        assert_eq!((r.sessions_in_period, r.matched), (3, 2));
        assert_eq!(r.levels[0], vec![PathNode { label: "/a".into(), sessions: 2 }]);
        assert_eq!(r.links, vec![link(0, "/a", "/b", 1), link(0, "/a", EXIT, 1)]);
    }

    #[test]
    fn empty_input() {
        let r = run(5, 5, None, &[]);
        assert_eq!((r.sessions_in_period, r.matched), (0, 0));
        assert!(r.levels.is_empty() && r.links.is_empty());
    }

    /// Un parcours en une ligne : ses étapes, ses passages, et combien. `~` commence une autre visite.
    fn told(rules: Rules, visits: &[&str]) -> (u64, Vec<String>, Vec<String>) {
        let mut walker = Walker::new(rules, None);
        for (who, visit) in (1..).zip(visits) {
            let mut session = 0;
            for (at, one) in (0..).zip(visit.split(' ').filter(|one| !one.is_empty())) {
                match one.strip_prefix('!') {
                    // Une étape, et la page qu'on y voit : « !B/tarifs ».
                    Some(step) => {
                        let (letter, page) = step.split_at(1);
                        walker.step(letter, Some(page).filter(|page| !page.is_empty()), session, at * 1000);
                    }
                    None if one == "~" => session += 1,
                    None => walker.push(one.starts_with('/'), one, session, at * 1000),
                }
            }
            walker.close(who).unwrap();
        }
        let walk = walker.finish().unwrap();
        let name = |level: usize, rank: Option<usize>| match rank.map(|rank| &walk.levels[level][rank]) {
            None => "|".to_string(),
            Some(node) if node.on == On::Others => "*".into(),
            Some(node) if node.on == On::More => "…".into(),
            Some(node) => node.value.clone(),
        };
        let levels = walk.levels.iter().enumerate().map(|(level, nodes)| {
            (0..nodes.len())
                .map(|rank| format!("{} {}", name(level, Some(rank)), nodes[rank].count))
                .collect::<Vec<_>>()
                .join(", ")
        });
        let links = walk.links.iter().map(|link| {
            let (from, to) = (name(link.level, link.from), name(link.level + 1, link.to));
            let average = link.average.map(|average| format!(" en {average}")).unwrap_or_default();
            format!("{} {from} > {to} {}{average}", link.level, link.count)
        });
        (walk.matched, levels.collect(), links.collect())
    }

    fn rules(depth: usize) -> Rules {
        Rules { through: Through::All, depth, nodes: 6, ..Default::default() }
    }

    fn page(path: &str) -> Option<Stage> {
        Some(Stage::Page(path.into()))
    }

    #[test]
    fn an_arrival_tells_what_leads_to_it() {
        let rules = Rules { end: page("/c"), backward: true, ..rules(3) };
        let (matched, levels, links) = told(rules, &["/ /a /b /c /d", "/b /c /b /c", "/c /a", "/ /a"]);
        assert_eq!(matched, 3, "la dernière n'y passe pas");
        assert_eq!(levels, ["/a 1", "/b 2", "/c 3"]);
        assert_eq!(links, ["0 /a > /b 1 en 1", "0 | > /b 1", "1 /b > /c 2 en 1", "1 | > /c 1"]);
    }

    #[test]
    fn between_two_pages_a_long_way_is_shortened() {
        let rules = Rules { start: page("/a"), end: page("/z"), closed: true, ..rules(4) };
        let visits = ["/ /a /z /a /z", "/a /b /c /d /e /z", "/a /b /c /z", "/z /a", "/a /b"];
        let (matched, levels, links) = told(rules, &visits);
        assert_eq!(matched, 3);
        assert_eq!(levels, ["/a 3", "/b 2, /z 1", "/c 1, … 1", "/z 2"]);
        assert_eq!(
            links,
            [
                "0 /a > /b 2 en 1",
                "0 /a > /z 1 en 1",
                "1 /b > /c 1 en 1",
                "1 /b > … 1",
                "2 /c > /z 1 en 1",
                "2 … > /z 1"
            ],
            "l'arrivée n'est pas une sortie"
        );
        let same = Rules {
            start: page("/a"),
            end: page("/a"),
            closed: true,
            ..Rules { depth: 4, nodes: 6, ..Default::default() }
        };
        assert_eq!(told(same, &["/a /b /a /c", "/a"]).1, ["/a 1", "/b 1", "/a 1"], "revenir au départ");
    }

    #[test]
    fn patterns_gather_and_exclusions_hide() {
        let rules = Rules {
            groups: vec!["/p/*".into(), "/*/z".into()],
            exclude: vec![Stage::Page("/x*".into()), Stage::Event("Clic".into())],
            ..rules(4)
        };
        let visits = ["/ /p/1 /p/2 /x /p/3 /fin", "/ /p/z Clic Achat /", "/x1 /xx"];
        let (matched, levels, links) = told(rules.clone(), &visits);
        assert_eq!(matched, 2, "une visite dont tout est exclu ne compte pas");
        assert_eq!(levels, ["/ 2", "/p/* 2", "/fin 1, Achat 1", "/ 1"]);
        assert_eq!(links[1..], ["1 /p/* > /fin 1 en 4", "1 /p/* > Achat 1 en 2", "2 /fin > | 1", "2 Achat > / 1 en 1"]);
        let from = |start: Option<Stage>| told(Rules { start, ..rules.clone() }, &visits).1[0].clone();
        assert_eq!(from(page("/p/2")), "/p/* 1", "un départ se cherche parmi les pages elles-mêmes");
        assert_eq!(from(page("/p/*")), "/p/* 2");
        assert_eq!(from(Some(Stage::Event("Clic".into()))), "Clic 1", "et se voit même exclu");
        let literal = Rules { start: page("/*"), literal: true, ..Rules { depth: 4, nodes: 6, ..Default::default() } };
        assert_eq!(told(literal, &["/ /a", "/*"]).0, 1);
    }

    #[test]
    fn an_event_made_twice_counts_twice() {
        let levels = |rules: Rules| told(rules, &["/ Achat Achat /merci", "/ Achat"]).1;
        assert_eq!(levels(rules(4)), ["/ 2", "Achat 2", "Achat 1", "/merci 1"]);
        let events = Rules { through: Through::Events, ..rules(4) };
        assert_eq!(
            told(events.clone(), &["/ Achat Achat /merci", "/ Achat"]).2,
            ["0 Achat > Achat 1 en 1", "0 Achat > | 1", "1 Achat > | 1"]
        );
        let buy = || Some(Stage::Event("Achat".into()));
        let twice = Rules { start: buy(), end: buy(), closed: true, ..events };
        assert_eq!(told(twice, &["/ Achat Achat /merci", "/ Achat"]).0, 1);
    }

    /// Un départ ou une arrivée d'une autre sorte que ce qui s'enchaîne se voit quand même, et rien d'autre de sa sorte.
    #[test]
    fn a_departure_is_seen_whatever_is_followed() {
        let visit = ["/ Clic Achat /merci Clic /fin", "/ /a"];
        let pages = Rules { through: Through::Pages, ..rules(4) };
        let from = Rules { start: Some(Stage::Event("Achat".into())), ..pages.clone() };
        assert_eq!(told(from, &visit).1, ["Achat 1", "/merci 1", "/fin 1"]);
        let to = Rules { end: Some(Stage::Event("Achat".into())), backward: true, ..pages };
        assert_eq!(told(to, &visit).1, ["/ 1", "Achat 1"]);
        let events = Rules { through: Through::Events, start: page("/"), ..rules(4) };
        assert_eq!(told(events, &visit).1, ["/ 2", "Clic 1", "Achat 1", "Clic 1"]);
    }

    /// Réunir des pages, ou en passer sous silence, ne change pas qui va du départ à l'arrivée, ni en combien de temps.
    #[test]
    fn gathering_does_not_lose_the_two_ends() {
        let visit = ["/ /p/1 /p/2 /fin"];
        let between = |start: &str, end: &str| Rules { start: page(start), end: page(end), closed: true, ..rules(4) };
        let group = |rules: Rules| Rules { groups: vec!["/P/*".into()], ..rules };
        assert_eq!(told(group(between("/p/1", "/p/2")), &visit).2, ["0 /P/* > /P/* 1 en 1"]);
        assert_eq!(told(group(between("/p/1", "/p/2")), &["/p/1 /p/3 /p/3 /p/2"]).2, ["0 /P/* > /P/* 1 en 3"]);
        assert_eq!(told(group(Rules { start: page("/p/2"), ..rules(4) }), &visit).2[0], "0 /P/* > /fin 1 en 1");
        assert_eq!(
            told(group(Rules { end: page("/p/2"), backward: true, ..rules(4) }), &visit).2,
            ["0 / > /P/* 1 en 2"]
        );
        let hidden = Rules { exclude: vec![Stage::Page("/x".into())], ..between("/a", "/a") };
        assert_eq!(told(hidden.clone(), &["/a /x /a /fin"]).0, 1);
        assert_eq!(told(hidden, &["/a /a", "/a /a /fin"]).0, 0, "recharger n'est pas revenir");
        let long = Rules { depth: 3, ..between("/a", "/z") };
        assert_eq!(told(long, &["/a /b /c /d /z /b /z", "/a /b /c /d"]).1, ["/a 1", "… 1", "/z 1"]);
        let back = Rules { end: page("/z"), backward: true, ..rules(2) };
        assert_eq!(told(back, &["/a /b /c /z /z /q", "/z"]).2, ["0 /c > /z 1 en 1", "0 | > /z 1"]);
    }

    /// Des adresses de quatre mille octets ne remplissent pas la mémoire : la lecture s'arrête avant.
    #[test]
    fn long_names_are_bounded_by_their_size() {
        let long = |n: usize| format!("/{n}-{}", "é".repeat(2000));
        let mut walker = Walker::new(rules(3), None);
        let failed = (0..20_000).position(|n| {
            walker.push(true, &long(n), 0, 0);
            walker.close(1).is_err()
        });
        assert!(failed.is_some_and(|n| (5000..7000).contains(&n)), "{failed:?}");
        assert!(walker.weight[1] <= MOST_SEEN);
        // Ce qui n'est pas suivi n'y compte pas.
        let mut walker = Walker::new(Rules { start: page("/7"), ..rules(3) }, None);
        for n in 0..20_000 {
            walker.push(true, &long(n), 0, 0);
            walker.push(true, if n == 9 { "/7" } else { "/8" }, 0, 0);
            walker.push(true, &long(n), 0, 0);
            walker.close(1).unwrap();
        }
        assert_eq!((walker.names.len(), walker.finish().unwrap().matched), (4, 1));
    }

    #[test]
    fn steps_of_a_funnel_are_always_named() {
        let (_, levels, links) = told(Rules { nodes: 2, ..rules(3) }, &["!B /a", "!B /a", "!B /b", "!B /c", "!B"]);
        assert_eq!(levels, ["B 5", "/a 2, /b 1, * 1"]);
        assert_eq!(links[..4], ["0 B > /a 2 en 1", "0 B > /b 1 en 1", "0 B > * 1 en 1", "0 B > | 1"]);
        let between = Rules { nodes: 2, closed: true, ..rules(3) };
        let visits = ["!A !B", "!A /a !B", "!A /b !B", "!A /c !B", "!A /d /e !B", "!A /a !B", "!A /b !B"];
        assert_eq!(told(between, &visits).1, ["A 7", "/a 2, /b 2, B 1, … 1, * 1", "B 6"]);
        let same = told(rules(4), &["/ /b !B/b /b /b /a"]).1;
        assert_eq!(same, ["/ 1", "B 1", "/a 1"], "un rechargement de la page d'une étape n'en est pas une autre");
        assert_eq!(told(rules(4), &["/ /b !B/c /b /a"]).1, ["/ 1", "/b 1", "B 1", "/b 1"], "une autre page, si");
        let days = told(rules(4), &["!A/a /b ~ /b /a !B/c"]).1;
        assert_eq!(days, ["A 1", "/b 1", "/b 1", "/a 1"], "la même page à une autre visite n'est pas un rechargement");
    }

    /// Un site aux pages sans nombre : la seconde lecture rend ce qu'une seule aurait rendu.
    #[test]
    fn a_second_reading_gives_the_same_paths() {
        let mut state = 7_u64;
        let mut draw = |n: u64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % n
        };
        let visits: Vec<Vec<String>> = (0..500)
            .map(|_| {
                (0..1 + draw(6))
                    .map(|_| if draw(2) == 0 { format!("/{}", draw(4)) } else { format!("/r{}", draw(900)) })
                    .collect()
            })
            .collect();
        for rules in [rules(5), Rules { end: page("/2"), backward: true, ..rules(4) }] {
            let read = |walker: &mut Walker| {
                for (who, visit) in (1..).zip(&visits) {
                    visit.iter().zip(0..).for_each(|(one, at)| walker.push(true, one, 0, at * 1000));
                    walker.close(who).unwrap();
                }
            };
            let mut once = Walker::new(rules.clone(), None);
            read(&mut once);
            let mut twice = Walker::new(rules, None);
            read(&mut twice);
            twice.full = true;
            assert_eq!(twice.finish(), None);
            read(&mut twice);
            assert!(twice.links.len() < 8 * 8 * 5);
            assert_eq!(twice.finish(), once.finish());
        }
    }

    #[test]
    fn a_shared_path_says_nothing_of_a_few_visits() {
        let node = |value: &str, count| Node { on: On::Page, value: value.into(), count };
        let others = |count| Node { on: On::Others, value: String::new(), count };
        let link = |level, from, to, count, average| Link { level, from, to, count, average };
        let walk = Walk {
            matched: 34,
            levels: vec![
                vec![node("/", 34)],
                vec![node("/z", 13), node("/a", 12), node("/b", 4), node("/c", 3), others(2)],
                vec![node("/d", 9), node("/e", 3)],
                vec![node("/f", 2)],
            ],
            links: vec![
                link(0, Some(0), Some(0), 13, Some(6.0)),
                link(0, Some(0), Some(1), 12, Some(4.0)),
                link(0, Some(0), Some(2), 4, Some(1.0)),
                link(0, Some(0), Some(3), 3, Some(2.0)),
                link(0, Some(0), Some(4), 2, Some(5.0)),
                link(1, Some(0), None, 13, None),
                link(1, Some(1), Some(0), 5, Some(7.0)),
                link(1, Some(2), Some(0), 4, Some(3.0)),
                link(1, Some(1), Some(1), 3, Some(3.0)),
                link(2, Some(0), Some(0), 2, Some(3.0)),
                link(2, Some(0), None, 7, None),
            ],
        };
        let shared = walk.shared();
        assert_eq!(shared.matched, 30);
        assert_eq!(
            shared.levels,
            [vec![node("/", 30)], vec![node("/a", 10), node("/z", 10), others(10)], vec![node("/d", 10)]],
            "à la dizaine, et rangées par ce qui se lit : leur ordre d'avant comparerait ce qui se tait"
        );
        assert_eq!(
            shared.links,
            [
                link(0, Some(0), Some(0), 10, Some(4.0)),
                link(0, Some(0), Some(1), 10, Some(6.0)),
                link(0, Some(0), Some(2), 10, Some(2.0)),
                link(1, Some(0), Some(0), 10, Some(7.0)),
                link(1, Some(1), None, 10, None),
                link(2, Some(0), None, 10, None),
            ]
        );
        // Une arrivée où presque rien ne mène : la première étape se tait, et les rangs suivent.
        let walk = Walk {
            matched: 12,
            levels: vec![vec![node("/a", 2)], vec![node("/b", 8)], vec![node("/z", 12)]],
            links: vec![
                link(0, Some(0), Some(0), 2, Some(1.0)),
                link(0, None, Some(0), 6, None),
                link(1, Some(0), Some(0), 8, Some(1.0)),
                link(1, None, Some(0), 4, None),
            ],
        };
        let shared = walk.shared();
        assert_eq!(shared.levels, [vec![node("/b", 10)], vec![node("/z", 10)]]);
        assert_eq!(shared.links, [link(0, Some(0), Some(0), 10, Some(1.0))]);
        let few = Walk { matched: 3, levels: vec![vec![node("/a", 3)]], links: vec![link(0, Some(0), None, 3, None)] };
        assert_eq!(few.shared(), Walk::default(), "ni nombre, ni page");
    }

    #[test]
    fn people_are_found_where_they_pass() {
        let visits = ["/ /a /b", "/ /a", "/ /b /a", "/a /b /c /d"];
        let page = |path: &str| Some((On::Page, path.to_string()));
        let found = |rules: Rules, step: usize, from: Option<(On, String)>, to: Option<(On, String)>, missed: bool| {
            let mut walker = Walker::new(rules, Some(Seek { step, from, to, missed }));
            for (who, visit) in (1..).zip(visits) {
                visit.split(' ').for_each(|one| walker.push(true, one, 0, 0));
                walker.close(who).unwrap();
            }
            walker.found()
        };
        assert_eq!(found(rules(3), 0, None, None, false), [1, 2, 3, 4]);
        assert_eq!(found(rules(3), 2, None, None, false), [1, 3, 4], "ceux qui vont jusque-là");
        assert_eq!(found(rules(3), 1, page("/a"), None, false), [1, 2]);
        assert_eq!(found(rules(3), 1, page("/a"), page("/b"), false), [1]);
        assert_eq!(found(rules(3), 1, page("/a"), None, true), [2]);
        assert_eq!(found(rules(3), 2, page("/c"), None, true), [0; 0], "la suite ne se voit pas, elle existe");
        let back = || Rules { end: Some(Stage::Page("/b".into())), backward: true, ..rules(3) };
        assert_eq!(found(back(), 1, page("/a"), page("/b"), false), [1, 4]);
        assert_eq!(found(back(), 1, page("/a"), None, true), [4], "sa visite commence là");
    }
}
