//! Moteur PostgreSQL : fonctions typées qui lisent et écrivent `events` et `sessions`.

pub mod archive;
pub mod audience;
pub mod behind;
pub mod catalog;
pub mod cohorts;
pub mod contrasts;
pub mod erase;
pub mod firsts;
pub mod goals;
pub mod journeys;
pub mod members;
pub mod partitions;
pub mod people;
pub mod product;
pub mod shapes;
pub mod trends;
pub mod v1;
pub mod verify;
pub mod walks;
pub mod write;

use tokio_postgres::types::ToSql;

use super::{DayRange, Filters, PAGEVIEW, ProjectScope};

/// Requête SQL en construction, avec ses paramètres numérotés.
pub struct Sql {
    pub text: String,
    pub params: Vec<Box<dyn ToSql + Sync + Send>>,
}

impl Sql {
    pub fn new() -> Self {
        Self { text: String::new(), params: Vec::new() }
    }

    /// Enregistre une valeur et renvoie son repère (`$1`, `$2`…). Aucune valeur
    /// venue de la requête HTTP n'est jamais écrite dans le texte SQL.
    pub fn bind<T: ToSql + Sync + Send + 'static>(&mut self, value: T) -> String {
        self.params.push(Box::new(value));
        format!("${}", self.params.len())
    }

    pub fn refs(&self) -> Vec<&(dyn ToSql + Sync)> {
        self.params.iter().map(|p| p.as_ref() as &(dyn ToSql + Sync)).collect()
    }
}

/// Clause WHERE sur `sessions s` : projet, période (jour local de l'ancre) et filtres.
/// Les bornes de la période sont des instants : la lecture est une plage de la clé primaire.
pub(crate) fn session_where(sql: &mut Sql, scope: &ProjectScope, range: &DayRange, filters: &Filters) -> String {
    let mut clauses = vec![
        format!("s.project_id = {}", sql.bind(scope.id)),
        format!("s.anchor_at >= {} AND s.anchor_at < {}", sql.bind(range.start), sql.bind(range.end)),
    ];
    for (dim, value) in &filters.text {
        let read = dim.expression();
        if value.is_empty() {
            clauses.push(format!("({read} IS NULL OR {read} = '')"));
        } else {
            clauses.push(format!("{read} = {}", sql.bind(value.clone())));
        }
    }
    for (dim, value) in &filters.int {
        clauses.push(format!("s.{} = {}", dim.column(), sql.bind(*value)));
    }
    if let Some(path) = &filters.page {
        clauses.push(format!(
            "EXISTS (SELECT 1 FROM events f WHERE f.project_id = s.project_id AND f.session_id = s.id
                      AND f.ts >= {} AND f.ts < {} AND f.name = '{PAGEVIEW}' AND f.path = {})",
            sql.bind(range.start),
            sql.bind(range.events_end()),
            sql.bind(path.clone()),
        ));
    }
    clauses.join(" AND ")
}

/// Jour local de l'ancre d'une visite, dans le fuseau donné par le repère `tz`.
pub(crate) fn session_day(tz: &str) -> String {
    format!("(s.anchor_at AT TIME ZONE {tz})::date")
}
