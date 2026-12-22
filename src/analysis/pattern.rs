//! Motifs (expressions régulières) des conditions d'une analyse. PostgreSQL les exécute ; ce module dit avant lui
//! lesquels il peut lire sans risque.
//!
//! - **Un motif dit la même chose dans chaque moteur**, ou il est refusé : pas de groupe spécial, et seules
//!   passent les lettres échappées qui ont le même sens partout.
//! - **Sa taille est bornée.** PostgreSQL déplie chaque répétition en copies, puis relie toutes celles qu'un
//!   morceau facultatif permet de sauter : `((x?){100}){16}`, seize caractères, demanderait 200 Mio, de quoi faire
//!   tuer la base d'une petite machine et arrêter la mesure. Les limites (`^`, `$`, `\b`) coûtent plus encore
//!   quand elles se suivent sans caractère entre elles : il en essaie toutes les suites, et `(\b|a){17}` prend
//!   autant. [`Size`] compte ces copies, ces liens et ces suites sans rien déplier. La crate `regex` ne le dirait
//!   pas : sa taille à elle reste proportionnelle au motif.

use std::collections::HashSet;

use regex_syntax::ast::{Ast, ClassSet, ClassSetItem, RepetitionKind, RepetitionRange, parse::Parser};

const MAX_CHARS: usize = 200;
/// Copies et liens des motifs d'une analyse, une fois dépliés. Sur mille motifs tirés au hasard jusqu'au triple,
/// PostgreSQL 17 n'a pas pris plus de 3 Mio ni de 10 ms pour en lire un. Chaque connexion garde les derniers lus.
pub const MAX_SIZE: u64 = 10_000;
/// Ce que pèse une limite dans une suite : PostgreSQL la lit comme deux chemins, et en garde les morceaux.
const GUARD: u64 = 3;
/// La plus grande répétition que lit PostgreSQL.
const MAX_COPIES: u32 = 255;

/// Taille d'un motif, à comparer à [`MAX_SIZE`]. Un motif illisible est refusé ailleurs, et ne pèse rien.
pub fn size(text: &str) -> u64 {
    Parser::new().parse(text).ok().and_then(|ast| measured(text, &ast)).unwrap_or_default()
}

/// None pour une écriture que PostgreSQL lirait autrement.
fn measured(text: &str, ast: &Ast) -> Option<u64> {
    // Autant de sortes de caractères que le motif en distingue : une classe a un lien pour chacune.
    let kinds = text.chars().collect::<HashSet<_>>().len() as u64;
    // Un motif se cherche au milieu d'un texte : il y a un caractère avant, et un après.
    let around = Size { nodes: 0, ..Size::one(1) };
    let size = around.then(Size::of(ast, kinds)?).then(around);
    Some(size.nodes.saturating_add(size.links))
}

/// Le motif tel que PostgreSQL le lit, ou pourquoi il est refusé ; le message finit une phrase. Une limite de mot
/// s'écrit `\b` ici et `\y` là-bas, où `\b` serait un retour arrière.
pub fn portable(text: &str) -> Result<String, &'static str> {
    const FOREIGN: &str = "ce motif emploie une écriture qui n'est pas admise";
    const HEAVY: &str = "ce motif répète trop de choses, écrivez .* pour « n'importe quelle suite »";
    if text.chars().count() > MAX_CHARS {
        return Err("ce motif dépasse deux cents caractères");
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        out.push(c);
        rest = &rest[c.len_utf8()..];
        if c == '(' && rest.starts_with('?') && !rest.starts_with("?:") {
            return Err(FOREIGN);
        }
        if c == '\\' {
            let escaped = rest.chars().next().ok_or("ce motif finit par une barre oblique inverse seule")?;
            rest = &rest[escaped.len_utf8()..];
            out.push(match escaped {
                // `\b{start}`, `\<` et `\>` sont ici des limites de mot, là-bas des caractères.
                'b' if rest.starts_with('{') => return Err(FOREIGN),
                '<' | '>' => return Err(FOREIGN),
                'b' => 'y',
                'B' => 'Y',
                c if "dwsDWS".contains(c) || !c.is_alphanumeric() => c,
                _ => return Err(FOREIGN),
            });
        }
    }
    let ast =
        Parser::new().parse(text).map_err(|_| "ce motif est incomplet, vérifiez ses parenthèses et ses crochets")?;
    if measured(text, &ast).ok_or(FOREIGN)? > MAX_SIZE { Err(HEAVY) } else { Ok(out) }
}

/// Taille d'un motif déplié, comptée sans le déplier.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Size {
    /// Il peut ne rien contenir : ce qui le précède touche alors ce qui le suit.
    empty: bool,
    /// Suites de limites par lesquelles il se traverse sans lire un caractère.
    guarded: u64,
    /// Liens qui y entrent depuis un caractère d'avant.
    first: u64,
    /// Caractères par lesquels il peut finir.
    last: u64,
    links: u64,
    nodes: u64,
}

impl Size {
    /// Un caractère, d'autant de sortes.
    fn one(kinds: u64) -> Self {
        Self { empty: false, guarded: 0, first: kinds, last: 1, links: 0, nodes: 1 }
    }

    /// Façons de le traverser sans lire un caractère.
    fn through(self) -> u64 {
        self.guarded.saturating_add(u64::from(self.empty))
    }

    /// None pour une classe de caractères que PostgreSQL lirait autrement (`[a&&b]`, `[[a]b]`).
    fn of(ast: &Ast, kinds: u64) -> Option<Self> {
        Some(match ast {
            Ast::Empty(_) | Ast::Flags(_) => Self { empty: true, last: 0, ..Self::one(0) },
            Ast::Assertion(_) => Self { guarded: GUARD, last: 0, ..Self::one(0) },
            Ast::Literal(_) => Self::one(1),
            Ast::Dot(_) | Ast::ClassPerl(_) | Ast::ClassUnicode(_) => Self::one(kinds),
            Ast::ClassBracketed(class) => {
                let ClassSet::Item(item) = &class.kind else { return None };
                let nested = |item: &ClassSetItem| matches!(item, ClassSetItem::Bracketed(_));
                let several = matches!(item, ClassSetItem::Union(union) if union.items.iter().any(nested));
                if nested(item) || several {
                    return None;
                }
                Self::one(kinds)
            }
            Ast::Group(group) => Self::of(&group.ast, kinds)?,
            // PostgreSQL refuse de répéter une répétition (`a**`) ou une limite (`^*`) sans parenthèses.
            Ast::Repetition(one) if matches!(*one.ast, Ast::Repetition(_) | Ast::Assertion(_)) => return None,
            Ast::Repetition(one) => {
                let (least, most) = match &one.op.kind {
                    RepetitionKind::ZeroOrOne => (0, Some(1)),
                    RepetitionKind::ZeroOrMore => (0, None),
                    RepetitionKind::OneOrMore => (1, None),
                    RepetitionKind::Range(RepetitionRange::Exactly(n)) => (*n, Some(*n)),
                    RepetitionKind::Range(RepetitionRange::AtLeast(n)) => (*n, None),
                    RepetitionKind::Range(RepetitionRange::Bounded(least, most)) => (*least, Some(*most)),
                };
                Self::of(&one.ast, kinds)?.repeated(least, most)
            }
            Ast::Alternation(list) => {
                let mut sizes = list.asts.iter().map(|ast| Self::of(ast, kinds));
                let first = sizes.next()??;
                sizes.try_fold(first, |sum, one| one.map(|one| sum.or(one)))?
            }
            Ast::Concat(list) => {
                let mut sizes = list.asts.iter().map(|ast| Self::of(ast, kinds));
                let first = sizes.next()??;
                sizes.try_fold(first, |sum, one| one.map(|one| sum.then(one)))?
            }
        })
    }

    fn or(self, other: Self) -> Self {
        Self {
            empty: self.empty || other.empty,
            guarded: self.guarded.saturating_add(other.guarded),
            first: self.first.saturating_add(other.first),
            last: self.last.saturating_add(other.last),
            links: self.links.saturating_add(other.links),
            nodes: self.nodes.saturating_add(other.nodes),
        }
    }

    fn then(self, next: Self) -> Self {
        let empty = self.empty && next.empty;
        Self {
            empty,
            guarded: self.through().saturating_mul(next.through()).saturating_sub(u64::from(empty)),
            first: self.first.saturating_add(self.through().saturating_mul(next.first)),
            last: next.last.saturating_add(next.through().saturating_mul(self.last)),
            links: self.links.saturating_add(next.links).saturating_add(self.last.saturating_mul(next.first)),
            nodes: self.nodes.saturating_add(next.nodes),
        }
    }

    /// `least` copies à la suite, jusqu'à `most` ; sans maximum, la dernière se répète. On peut s'arrêter après
    /// chaque copie au-delà de la dernière obligatoire.
    fn repeated(self, least: u32, most: Option<u32>) -> Self {
        let copies = most.unwrap_or(least).max(1);
        if copies > MAX_COPIES {
            return Self { nodes: u64::MAX, ..self };
        }
        let mut chain = self;
        let (mut ends, mut guards) = (0u64, 0u64);
        for copy in 1..=copies {
            if copy > 1 {
                chain = chain.then(self);
            }
            if copy >= least && copy < copies {
                ends = ends.saturating_add(chain.last);
                guards = guards.saturating_add(chain.guarded);
            }
        }
        // Une boucle se retraverse : ses limites suivent alors les siennes.
        let again = if most.is_none() { self.guarded.saturating_add(1) } else { 1 };
        let looped = if most.is_none() { chain.last.saturating_mul(self.first).saturating_mul(again) } else { 0 };
        Self {
            empty: chain.empty || least == 0,
            guarded: chain.guarded.saturating_add(guards).saturating_mul(again),
            last: chain.last.saturating_add(ends),
            links: chain.links.saturating_add(looped),
            ..chain
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un motif dit la même chose partout, ou il est refusé.
    #[test]
    fn a_pattern_is_portable() {
        for (written, read) in [
            (r"^/blog/\d+$", r"^/blog/\d+$"),
            (r"\bprix\B", r"\yprix\Y"),
            (r"(?:a|b)\.html", r"(?:a|b)\.html"),
            ("été", "été"),
            (r"[^/\]]+|[]a]", r"[^/\]]+|[]a]"),
        ] {
            assert_eq!(portable(written).as_deref(), Ok(read));
        }
        for bad in [
            r"(a)\1",
            r"(?i)a",
            r"(?=a)",
            r"(?P<n>a)",
            r"\x41",
            r"\pL",
            "[a&&b]",
            "[[a]b]",
            "a**",
            "a{2}+b",
            "^*",
            r"\b+",
            r"\<a\>",
            r"\b{start}a",
        ] {
            assert!(portable(bad).unwrap_err().contains("pas admise"), "{bad}");
        }
        for bad in ["(", "[a", "a)", "a{3,1}", "[z-a]"] {
            assert!(portable(bad).unwrap_err().contains("incomplet"), "{bad}");
        }
        assert!(portable(r"a\").unwrap_err().contains("barre oblique"));
        assert!(portable(&"a".repeat(MAX_CHARS + 1)).unwrap_err().contains("deux cents"));
    }

    #[test]
    fn a_pattern_stays_small_once_unfolded() {
        // Deux liens de plus que le motif seul : avec ce qui le précède et ce qui le suit.
        assert_eq!(size("abc"), 3 + 2 + 2);
        assert_eq!(size("(ab){3}"), 6 + 5 + 2);
        assert_eq!(size("a{0,4}"), 4 + 3 + 1 + 4 + 1, "on finit après chaque copie, ou avant la première");
        assert_eq!(size("(a?){4}"), 4 + 6 + 4 + 4 + 1, "chaque copie se saute");
        assert_eq!(size("a*b"), 2 + 1 + 1 + 2 + 1);
        assert_eq!(size(r"\b"), 1 + GUARD);
        assert_eq!(size(r"\b\b"), 2 + GUARD * GUARD, "des limites qui se suivent se multiplient");
        assert_eq!(size(r"\ba\b"), 3 + 2 * GUARD, "un caractère les sépare");
        for usual in [
            r"^/(blog|actualites)/[0-9]{4}/[0-9]{2}/[a-z0-9-]{1,80}/?$",
            r"^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$",
            r"^[\w.+-]+@([\w-]+\.)+[a-z]{2,}$",
            r".{0,200}devis.{0,200}",
            r"(\bmot\b ?){30}",
            r"(^|[/ ,])(prix|tarifs?)($|[/ ,.])",
            &vec![r"\bmot\b"; 25].join("|"),
            &vec!["mot"; 50].join("|"),
        ] {
            assert!(portable(usual).is_ok(), "{usual} : {}", size(usual));
        }
        for heavy in [
            "((x?){100}){16}",
            "((a{1,255}){1,255}){1,255}",
            "((a?){255}){255}",
            "(((){255}){255}){255}",
            r"((\w?){60}){10}",
            r"(\w{0,20}){40}",
            "a{256}",
            "a{4000000000}",
            &r"(\W{0,9}){9}".repeat(16),
            // Mesurés dans PostgreSQL 17 : de 30 à 180 Mio, ou plus d'une seconde et demie.
            r"(\b|a){14}",
            r"(\b|a){17}",
            &r"(\b|a)".repeat(14),
            r"((\b)?){20}",
            "(^|$|a){16}",
            "(^|$|a){20}",
        ] {
            assert!(portable(heavy).unwrap_err().contains("trop de choses"), "{heavy} : {}", size(heavy));
        }
    }
}
