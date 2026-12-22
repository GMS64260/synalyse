//! Parcours : les suites de pages les plus fréquentes, niveau par niveau, sous la forme
//! d'un graphe prêt à dessiner (diagramme de flux).
//!
//! Chaque visite fournit la suite de ses pages ; les rechargements consécutifs d'une
//! même page comptent pour une seule. On garde les `depth` premières pages, depuis
//! l'entrée sur le site ou depuis la première occurrence de la page de départ demandée.

use std::collections::HashMap;

use serde::Serialize;

use crate::exempt::Crowd;

pub const OTHERS: &str = "__autres__";
pub const EXIT: &str = "__sortie__";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[schema(as = PathNode)]
pub struct Node {
    pub label: String,
    pub sessions: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[schema(as = PathLink)]
pub struct Link {
    pub level: usize,
    pub from: String,
    pub to: String,
    pub sessions: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct PathsResult {
    /// Visites de la période, toujours exactes.
    pub sessions_in_period: u64,
    /// Visites qui contiennent la page de départ (toutes, s'il n'y en a pas).
    pub matched: u64,
    pub levels: Vec<Vec<Node>>,
    pub links: Vec<Link>,
}

pub struct PathCalculator {
    depth: usize,
    max_nodes: usize,
    start: Option<String>,
    /// Mode sans bandeau : les pages de moins de cinq visiteurs rejoignent les autres, et les nombres sont
    /// à la dizaine.
    exempt: bool,
    matched: Crowd,
    nodes: Vec<HashMap<String, Crowd>>,
    links: Vec<HashMap<(String, String), Crowd>>,
    /// Visite en cours de lecture, et son visiteur.
    current: Option<(i64, i64)>,
    sequence: Vec<String>,
}

impl PathCalculator {
    /// `depth` : niveaux affichés (2 à 8). `max_nodes` : pages gardées par niveau (2 à 15),
    /// les autres sont regroupées. `start` : chemin de la page de départ, ou None.
    pub fn new(depth: usize, max_nodes: usize, start: Option<String>, exempt: bool) -> Self {
        let depth = depth.clamp(2, 8);
        Self {
            depth,
            max_nodes: max_nodes.clamp(2, 15),
            start: start.filter(|s| !s.is_empty()),
            exempt,
            matched: Crowd::default(),
            nodes: vec![HashMap::new(); depth],
            links: vec![HashMap::new(); depth],
            current: None,
            sequence: Vec::new(),
        }
    }

    /// Ajoute une page vue. Les pages doivent arriver groupées par session et triées par date.
    pub fn push(&mut self, session: i64, visitor: i64, path: &str) {
        if self.current.is_none_or(|(current, _)| current != session) {
            self.close_session();
            self.current = Some((session, visitor));
        }
        if self.sequence.last().map(String::as_str) != Some(path) {
            self.sequence.push(path.to_string());
        }
    }

    fn close_session(&mut self) {
        let Some((_, visitor)) = self.current else { return };
        let visitor = self.exempt.then_some(visitor);
        let mut seq = std::mem::take(&mut self.sequence);
        if let Some(start) = &self.start {
            match seq.iter().position(|p| p == start) {
                Some(pos) => {
                    seq.drain(..pos);
                }
                None => return,
            }
        }
        if seq.is_empty() {
            return;
        }
        self.matched.add(visitor);
        let ended = seq.len() <= self.depth;
        seq.truncate(self.depth);
        for level in 0..seq.len() {
            self.nodes[level].entry(seq[level].clone()).or_default().add(visitor);
            let to = if level + 1 < seq.len() {
                seq[level + 1].clone()
            } else if ended && level + 1 < self.depth {
                EXIT.to_string()
            } else {
                continue;
            };
            self.links[level].entry((seq[level].clone(), to)).or_default().add(visitor);
        }
    }

    /// `sessions` : visites de la période, avec ou sans page vue ; ce total reste exact. Le reste se
    /// calcule sur les nombres montrés, exacts ou à la dizaine selon le mode : leur ordre, et la page que
    /// la limite garde, n'en disent pas plus.
    pub fn finish(mut self, sessions: u64) -> PathsResult {
        self.close_session();
        let shown = |crowd: &Crowd| if self.exempt { crowd.shown() } else { crowd.visits };
        // Par niveau : garder les pages les plus vues, regrouper le reste.
        let mut kept: Vec<Vec<String>> = Vec::new();
        let mut levels = Vec::new();
        for counts in &self.nodes {
            let mut sorted: Vec<(u64, &String, &Crowd)> =
                counts.iter().map(|(p, crowd)| (shown(crowd), p, crowd)).collect();
            sorted.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
            let named = sorted.iter().take(self.max_nodes).take_while(|(n, ..)| *n > 0).count();
            let (top, left) = sorted.split_at(named);
            let mut rest = Crowd::default();
            left.iter().for_each(|(_, _, crowd)| rest.merge(crowd));
            let mut level: Vec<Node> =
                top.iter().map(|(n, label, _)| Node { label: (*label).clone(), sessions: *n }).collect();
            if shown(&rest) > 0 {
                level.push(Node { label: OTHERS.into(), sessions: shown(&rest) });
            }
            // Les niveaux suivants ont moins de visites encore.
            if level.is_empty() {
                break;
            }
            kept.push(top.iter().map(|(_, label, _)| (*label).clone()).collect());
            levels.push(level);
        }

        let mut merged: HashMap<(usize, String, String), Crowd> = HashMap::new();
        for (level, links) in self.links.iter().enumerate().take(kept.len()) {
            for ((from, to), crowd) in links {
                let from = if kept[level].contains(from) { from.clone() } else { OTHERS.to_string() };
                let to = if to == EXIT || kept.get(level + 1).is_some_and(|k| k.contains(to)) {
                    to.clone()
                } else {
                    OTHERS.to_string()
                };
                merged.entry((level, from, to)).or_default().merge(crowd);
            }
        }
        let mut links: Vec<Link> = merged
            .into_iter()
            .map(|((level, from, to), crowd)| Link { level, from, to, sessions: shown(&crowd) })
            .filter(|link| link.sessions > 0)
            .collect();
        // Par niveau, du plus fréquent au plus rare, puis par chemin.
        links.sort_by(|a, b| {
            a.level
                .cmp(&b.level)
                .then(b.sessions.cmp(&a.sessions))
                .then_with(|| a.from.cmp(&b.from))
                .then_with(|| a.to.cmp(&b.to))
        });
        PathsResult { sessions_in_period: sessions, matched: shown(&self.matched), levels, links }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(depth: usize, max_nodes: usize, start: Option<&str>, visits: &[&[&str]]) -> PathsResult {
        let mut calc = PathCalculator::new(depth, max_nodes, start.map(String::from), false);
        for (i, pages) in visits.iter().enumerate() {
            for page in *pages {
                calc.push(i as i64 + 1, i as i64 + 1, page);
            }
        }
        calc.finish(visits.len() as u64)
    }

    /// Mode sans bandeau : `(visites, pages)`, une visite par visiteur, ou toutes du même.
    fn exempt(depth: usize, max_nodes: usize, visits: &[(usize, &[&str])], alone: bool) -> PathsResult {
        let mut calc = PathCalculator::new(depth, max_nodes, None, true);
        let each = visits.iter().flat_map(|(n, pages)| std::iter::repeat_n(*pages, *n));
        for (session, pages) in (1..).zip(each) {
            pages.iter().for_each(|page| calc.push(session, if alone { 1 } else { session }, page));
        }
        calc.finish(visits.iter().map(|(n, _)| *n as u64).sum())
    }

    fn link(level: usize, from: &str, to: &str, sessions: u64) -> Link {
        Link { level, from: from.into(), to: to.into(), sessions }
    }

    #[test]
    fn levels_links_and_exits() {
        let r = run(3, 5, None, &[&["/", "/a", "/b", "/c"], &["/", "/a"], &["/", "/", "/b"], &["/x"]]);
        assert_eq!((r.sessions_in_period, r.matched), (4, 4));
        assert_eq!(
            r.levels[0],
            vec![Node { label: "/".into(), sessions: 3 }, Node { label: "/x".into(), sessions: 1 }]
        );
        assert_eq!(
            r.levels[1],
            vec![Node { label: "/a".into(), sessions: 2 }, Node { label: "/b".into(), sessions: 1 }]
        );
        assert_eq!(r.levels[2], vec![Node { label: "/b".into(), sessions: 1 }]);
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
                Node { label: "/a".into(), sessions: 2 },
                Node { label: "/b".into(), sessions: 1 },
                Node { label: OTHERS.into(), sessions: 2 }
            ]
        );
        assert_eq!(r.links, vec![link(0, "/", "/a", 2), link(0, "/", OTHERS, 2), link(0, "/", "/b", 1)]);
        assert_eq!(r.levels[1].iter().map(|n| n.sessions).sum::<u64>(), 5);
    }

    /// Mode sans bandeau : une page de moins de cinq visiteurs n'est pas nommée, et aucun nombre n'est exact.
    #[test]
    fn an_exempt_result_names_no_rare_page() {
        let visits: [(usize, &[&str]); 4] =
            [(14, &["/", "/a"]), (7, &["/", "/b"]), (4, &["/", "/c"]), (2, &["/", "/d", "/e"])];
        let r = exempt(3, 5, &visits, false);
        assert_eq!((r.sessions_in_period, r.matched), (27, 30), "le total de la période reste exact");
        let node = |label: &str, sessions| Node { label: label.into(), sessions };
        assert_eq!(
            r.levels,
            [vec![node("/", 30)], vec![node("/a", 10), node("/b", 10), node(OTHERS, 10)]],
            "/c et /d sont réunies ; le niveau de /e, deux visites, disparaît"
        );
        assert_eq!(
            r.links,
            [
                link(0, "/", "/a", 10),
                link(0, "/", "/b", 10),
                link(0, "/", OTHERS, 10),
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
            assert_eq!(names[limit..], [OTHERS]);
        }
    }

    #[test]
    fn starts_from_a_given_page() {
        let r = run(2, 5, Some("/a"), &[&["/", "/a", "/b"], &["/a"], &["/", "/c"]]);
        assert_eq!((r.sessions_in_period, r.matched), (3, 2));
        assert_eq!(r.levels[0], vec![Node { label: "/a".into(), sessions: 2 }]);
        assert_eq!(r.links, vec![link(0, "/a", "/b", 1), link(0, "/a", EXIT, 1)]);
    }

    #[test]
    fn empty_input() {
        let r = run(5, 5, None, &[]);
        assert_eq!((r.sessions_in_period, r.matched), (0, 0));
        assert!(r.levels.is_empty() && r.links.is_empty());
    }
}
