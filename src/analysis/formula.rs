//! Formules entre séries d'une analyse : `A/B*100`, où `A` est la lettre d'une série.
//!
//! Quatre opérations, des parenthèses, des nombres (point ou virgule décimale) et les lettres des
//! séries. Une valeur absente le reste, et une division par zéro n'a pas de résultat : un taux de
//! conversion n'est pas « zéro » un jour sans visite.

/// Longueur d'une formule. Elle borne aussi la profondeur de l'analyse, qui est récursive.
pub const MAX_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Number(f64),
    Series(usize),
    Negate(Box<Node>),
    Binary(char, Box<Node>, Box<Node>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Formula(Node);

struct Parser<'a> {
    rest: std::iter::Peekable<std::str::Chars<'a>>,
    /// Lettres des séries, dans leur ordre.
    letters: &'a str,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<char> {
        while self.rest.next_if(|c| c.is_whitespace()).is_some() {}
        self.rest.peek().copied()
    }

    fn take(&mut self, wanted: &[char]) -> Option<char> {
        let next = self.peek()?;
        wanted.contains(&next).then(|| self.rest.next()).flatten()
    }

    fn sum(&mut self) -> Result<Node, String> {
        let mut left = self.product()?;
        while let Some(op) = self.take(&['+', '-', '−']) {
            let op = if op == '+' { '+' } else { '-' };
            left = Node::Binary(op, Box::new(left), Box::new(self.product()?));
        }
        Ok(left)
    }

    fn product(&mut self) -> Result<Node, String> {
        let mut left = self.factor()?;
        while let Some(op) = self.take(&['*', '×', '/', '÷']) {
            let op = if matches!(op, '*' | '×') { '*' } else { '/' };
            left = Node::Binary(op, Box::new(left), Box::new(self.factor()?));
        }
        Ok(left)
    }

    fn factor(&mut self) -> Result<Node, String> {
        if self.take(&['-', '−']).is_some() {
            return Ok(Node::Negate(Box::new(self.factor()?)));
        }
        if self.take(&['(']).is_some() {
            let inner = self.sum()?;
            return self.take(&[')']).map(|_| inner).ok_or_else(|| "il manque une parenthèse fermante".into());
        }
        match self.peek() {
            None => Err("elle s'arrête trop tôt".into()),
            Some(c) if c.is_ascii_digit() || c == '.' || c == ',' => self.number(),
            Some(c) if c.is_ascii_alphabetic() => {
                self.rest.next();
                let letter = c.to_ascii_uppercase();
                if self.rest.peek().is_some_and(|c| c.is_alphanumeric()) {
                    return Err("une série se désigne par une seule lettre".into());
                }
                let rank = self.letters.chars().position(|known| known == letter);
                rank.map(Node::Series).ok_or_else(|| format!("la série {letter} n'existe pas"))
            }
            Some(c) => Err(format!("« {c} » n'y a pas sa place")),
        }
    }

    fn number(&mut self) -> Result<Node, String> {
        let mut text = String::new();
        while let Some(c) = self.rest.next_if(|c| c.is_ascii_digit() || matches!(c, '.' | ',')) {
            text.push(if c == ',' { '.' } else { c });
        }
        text.parse().map(Node::Number).map_err(|_| format!("« {text} » n'est pas un nombre"))
    }
}

impl Formula {
    /// Lit une formule qui porte sur les séries de ces lettres. Le message d'erreur est destiné à l'utilisateur.
    pub fn parse(text: &str, letters: &str) -> Result<Self, String> {
        let refused =
            |why: String| format!("Formule « {} » illisible : {why}.", text.chars().take(40).collect::<String>());
        if text.trim().is_empty() {
            return Err("Écrivez la formule, par exemple A/B*100.".into());
        }
        if text.chars().count() > MAX_CHARS {
            return Err(refused(format!("elle dépasse {MAX_CHARS} caractères")));
        }
        let mut parser = Parser { rest: text.chars().peekable(), letters };
        let root = parser.sum().map_err(refused)?;
        match parser.peek() {
            Some(c) => Err(refused(format!("« {c} » n'y a pas sa place"))),
            None => Ok(Self(root)),
        }
    }

    /// Rang des séries qu'elle cite.
    pub fn series(&self) -> Vec<usize> {
        fn walk(node: &Node, ranks: &mut Vec<usize>) {
            match node {
                Node::Number(_) => {}
                Node::Series(rank) => ranks.push(*rank),
                Node::Negate(inner) => walk(inner, ranks),
                Node::Binary(_, left, right) => {
                    walk(left, ranks);
                    walk(right, ranks);
                }
            }
        }
        let mut ranks = Vec::new();
        walk(&self.0, &mut ranks);
        ranks
    }

    /// Valeur de la formule pour une valeur de chaque série, dans l'ordre des lettres.
    pub fn eval(&self, values: &[Option<f64>]) -> Option<f64> {
        fn walk(node: &Node, values: &[Option<f64>]) -> Option<f64> {
            let value = match node {
                Node::Number(n) => *n,
                Node::Series(rank) => values.get(*rank).copied().flatten()?,
                Node::Negate(inner) => -walk(inner, values)?,
                Node::Binary(op, left, right) => {
                    let (left, right) = (walk(left, values)?, walk(right, values)?);
                    match op {
                        '+' => left + right,
                        '-' => left - right,
                        '*' => left * right,
                        _ if right == 0.0 => return None,
                        _ => left / right,
                    }
                }
            };
            value.is_finite().then_some(value)
        }
        walk(&self.0, values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(text: &str, values: &[f64]) -> Option<f64> {
        let values: Vec<Option<f64>> = values.iter().map(|v| Some(*v)).collect();
        Formula::parse(text, &"ABCDEF"[..values.len()]).unwrap().eval(&values)
    }

    #[test]
    fn the_usual_order_of_operations() {
        assert_eq!(eval("A/B*100", &[3.0, 12.0]), Some(25.0));
        assert_eq!(eval("a - b - 1", &[10.0, 4.0]), Some(5.0), "de gauche à droite, minuscules admises");
        assert_eq!(eval("2 + 3 * A", &[4.0]), Some(14.0));
        assert_eq!(eval("(2 + 3) * -A", &[4.0]), Some(-20.0));
        assert_eq!(eval("A × 0,5 ÷ 2 − 1", &[8.0]), Some(1.0), "signes et virgule tels qu'on les tape");
        assert_eq!(eval("--A", &[2.0]), Some(2.0));
    }

    #[test]
    fn a_missing_value_or_a_division_by_zero_has_no_result() {
        let rate = Formula::parse("A/B", "AB").unwrap();
        assert_eq!(rate.eval(&[Some(1.0), Some(0.0)]), None);
        assert_eq!(rate.eval(&[Some(0.0), Some(4.0)]), Some(0.0));
        assert_eq!(rate.eval(&[None, Some(4.0)]), None);
        assert_eq!(eval("A*A*A*A", &[1e100]), None, "un nombre infini ne se montre pas");
    }

    #[test]
    fn a_faulty_formula_says_why() {
        for (text, why) in [
            ("", "par exemple"),
            ("A+", "s'arrête trop tôt"),
            ("(A", "parenthèse"),
            ("A)", "« ) »"),
            ("A B", "« B »"),
            ("AB", "une seule lettre"),
            ("C", "série C"),
            ("A^2", "« ^ »"),
            ("1.2.3", "n'est pas un nombre"),
            ("A;DROP TABLE events", "« ; »"),
        ] {
            let message = Formula::parse(text, "AB").unwrap_err();
            assert!(message.contains(why), "{text} : {message}");
        }
        assert!(Formula::parse(&"(".repeat(MAX_CHARS), "A").is_err());
        assert!(Formula::parse(&format!("A{}", "+A".repeat(100)), "A").unwrap_err().contains("200 caractères"));
    }

    /// Retirer une série ne fait pas glisser les autres : la formule garde son sens, ou elle est refusée.
    #[test]
    fn a_letter_follows_its_series() {
        let values = [Some(3.0), Some(12.0)];
        assert_eq!(Formula::parse("C/D", "CD").unwrap().eval(&values), Some(0.25));
        assert_eq!(Formula::parse("-(D+2)*D", "CD").unwrap().series(), [1, 1]);
        assert!(Formula::parse("A/C", "CD").unwrap_err().contains("série A"));
    }
}
