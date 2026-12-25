//! Analyses (`crate::analysis::insight`) : séries dans le temps, assiduité et cycle de vie.
//!
//! - **Une visite et tout ce qu'elle contient comptent au moment où elle commence**, comme dans le reste de
//!   Synalyse : une même question a la même réponse sur tous les écrans. En mode sans bandeau, deux rapports
//!   exacts ne se soustraient donc pas pour isoler une visite qui passe minuit.
//! - **Une série qui porte sur tout le site ou sur les pages vues se lit sur les visites seules** : plusieurs
//!   fois moins de lignes. Les journées archivées, dont il ne reste que des totaux, s'y ajoutent.
//! - **Rien n'est inventé** : un pas dont le détail est effacé, ou d'avant la mesure, n'a pas de valeur ; ce
//!   n'est pas zéro.
//! - Toute valeur venue d'une définition est un paramètre lié, noms de propriétés compris. Les traits d'une
//!   visite passent par la liste blanche de l'audience.
//!
//! Les textes tirés des propriétés se lisent avant la jointure des visites (`OFFSET 0`) : sinon, PostgreSQL
//! emporterait dans ses fichiers temporaires toutes les propriétés de chaque événement.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use tokio_postgres::{GenericClient, Row};

use super::audience::{self, Dimension};
use super::behind::Who;
use super::firsts;
use super::goals::{self, Goal};
use super::{Sql, journeys, session_where};
use crate::analysis::bins::{self, Mark, Mass};
use crate::analysis::cohort::{IN, OUT};
use crate::analysis::insight::{
    self, Condition, GROUP_KEY, GROUP_NAME, Matching, Math, On, Op, Property, Series, What, Where, group_property,
};
use crate::analysis::interval::{Buckets, Interval};
use crate::analysis::pattern;
use crate::error::AppError;
use crate::exempt;
use crate::meta::groups::Kind;
use crate::store::{DayRange, Filters, PAGE_TITLE, PAGEVIEW, QueryContext, day_start};

/// Ce que lit une analyse : ses jours, ses pas, et ce que ses séries ont en commun.
pub struct Frame<'a> {
    pub range: DayRange,
    pub buckets: Buckets,
    pub filters: &'a Filters,
    /// Conditions en plus de celles de la définition, toutes exigées.
    pub extra: &'a [Condition],
    pub conditions: &'a Where,
    pub by: &'a [Property],
    /// Valeurs montrées par une répartition ; le reste est réuni.
    pub limit: i64,
    /// Bornes des tranches où la répartition range des nombres ; None : chaque valeur est la sienne.
    pub cuts: Option<Vec<f64>>,
    pub kept: Kept,
    /// Types de groupes du site, si l'analyse en cite.
    pub kinds: &'a [Kind],
}

/// Ce que le site a gardé.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kept {
    /// Premier jour mesuré ; None si le site n'a encore rien reçu.
    pub measured_from: Option<NaiveDate>,
    /// Premier jour dont le détail existe encore ; None si aucun jour n'est archivé.
    pub detail_from: Option<NaiveDate>,
}

/// Une courbe et son total sur la période, calculé à part : des visiteurs ne s'additionnent pas.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pub values: Vec<Option<f64>>,
    pub total: Option<f64>,
    /// Des visiteurs de journées archivées y sont additionnés : un majorant.
    pub estimated: bool,
    /// Premier jour que compte son total, None s'il n'y en a aucun : le détail des précédents est effacé, ou la
    /// mesure n'avait pas commencé. Pour des actifs, None aussi si leur fenêtre n'est pas mesurée en entier.
    pub since: Option<NaiveDate>,
}

/// Les courbes d'une série : une par valeur de la répartition, dans l'ordre de `labels`, ou une seule.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawn {
    pub labels: Vec<Vec<String>>,
    pub lines: Vec<Line>,
    /// Tout ce qui n'est pas dans les valeurs montrées ; None s'il n'y a rien.
    pub rest: Option<Line>,
    /// La courbe de cette série quand rien n'a eu lieu.
    pub blank: Line,
    /// Événements dont la propriété à calculer est donnée, mais n'est pas un nombre.
    pub unread: i64,
}

/// Premier jour mesuré et premier jour encore détaillé du site.
pub async fn kept(client: &impl GenericClient, scope: &QueryContext) -> Result<Kept, AppError> {
    let row = client
        .query_one(
            "SELECT LEAST((SELECT MIN(day) FROM audience_archive_days WHERE project_id = $1),
                          (SELECT (MIN(anchor_at) AT TIME ZONE $2::text)::date FROM sessions WHERE project_id = $1)),
                    (SELECT MAX(day) + 1 FROM audience_archive_days WHERE project_id = $1)",
            &[&scope.id, &scope.tz.name()],
        )
        .await?;
    Ok(Kept { measured_from: row.get(0), detail_from: row.get(1) })
}

impl Frame<'_> {
    /// Pas sans réponse possible : pas encore venu, d'avant la mesure, ou dont le détail est effacé. `archives` :
    /// la lecture se complète des journées archivées, qui n'ont plus leurs heures.
    pub fn unknown(&self, archives: bool) -> Vec<bool> {
        let steps = &self.buckets;
        let midnight = |day: NaiveDate| day.and_time(NaiveTime::MIN);
        let detailed = !archives || steps.interval == Interval::Hour;
        let mut unknown: Vec<bool> = steps
            .starts
            .iter()
            .map(|start| {
                // Un pas que la période entame ne se lit qu'à partir d'elle.
                let read = (*start).max(midnight(self.range.from));
                self.kept.measured_from.is_none_or(|first| steps.interval.next(*start) <= midnight(first))
                    || (detailed && self.kept.detail_from.is_some_and(|first| read < midnight(first)))
            })
            .collect();
        steps.void.iter().for_each(|rank| unknown[*rank] = true);
        unknown
    }

    /// Premier jour que compte le total d'une lecture ; None si elle n'en connaît aucun.
    pub fn since(&self, archives: bool) -> Option<NaiveDate> {
        let first = self.kept.measured_from?.max(self.range.from);
        let first = self.kept.detail_from.filter(|_| !archives).map_or(first, |detailed| detailed.max(first));
        let begun = self.buckets.void.len() < self.buckets.starts.len();
        (begun && first <= self.range.to).then_some(first)
    }

    /// Courbe vide : zéro pour un compte, rien pour une moyenne, et rien là où l'on ne sait pas.
    fn blank(&self, math: Math, archives: bool) -> Line {
        let zero = math.counts().then_some(0.0);
        let since = self.since(archives);
        let values = self.unknown(archives).into_iter().map(|unknown| zero.filter(|_| !unknown)).collect();
        Line { values, total: zero.filter(|_| since.is_some()), estimated: false, since }
    }
}

/// Lecture en construction : les visites, avec leurs événements si une expression les demande, et la fiche de
/// leurs personnes.
pub(super) struct Scan<'a> {
    pub(super) scope: &'a QueryContext,
    pub(super) frame: &'a Frame<'a>,
    pub(super) sql: Sql,
    /// Conditions sur l'événement, vérifiées avant la jointure. None : les visites suffisent.
    events: Option<Vec<String>>,
    /// Conditions vérifiées après la jointure.
    pub(super) visits: Vec<String>,
    /// Textes lus sur l'événement (`e.x0`…) et sur la personne (`p.x0`…) pour servir après la jointure.
    pub(super) read: Vec<String>,
    pub(super) person: Vec<String>,
    /// Textes lus sur les groupes de l'événement (`g0.x0`…), par place de leur type ; `e.x…` y porte le numéro du groupe.
    pub(super) groups: BTreeMap<usize, (String, Vec<String>)>,
    /// Type de groupe qui se compte à la place des personnes : `s.actor_id` est alors le numéro du groupe, et `s.person_id`
    /// celui de la personne ([`Self::visit`]).
    pub(super) unit: Option<&'a Kind>,
}

/// Où s'écrit une expression : dans la lecture des événements, ou après la jointure des visites.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum At {
    Event,
    Visit,
}

/// Nombre porté par un texte, NULL sinon. Quinze chiffres et trente décimales au plus : au-delà, la conversion
/// ou la somme feraient échouer toute la requête, et la clé d'envoi d'un site est publique.
pub fn number_sql(text: &str) -> String {
    format!(
        "(CASE WHEN {text} ~ '^ *[-+]?[0-9]{{1,15}}([.,][0-9]{{0,30}})? *$' THEN replace({text}, ',', '.')::float8 END)"
    )
}

impl<'a> Scan<'a> {
    /// Lecture vide, à construire.
    pub(super) fn bare(scope: &'a QueryContext, frame: &'a Frame<'a>) -> Self {
        let (visits, read, person) = (Vec::new(), Vec::new(), Vec::new());
        Self { scope, frame, sql: Sql::new(), events: None, visits, read, person, groups: BTreeMap::new(), unit: None }
    }

    /// Une autre lecture vide, dont les paramètres suivent ceux de celle-ci : les deux tiennent dans une requête.
    pub(super) fn next(self) -> Self {
        Self { sql: self.sql, unit: self.unit, ..Self::bare(self.scope, self.frame) }
    }

    /// La même lecture, qui compte des groupes de ce type au lieu de personnes.
    pub(super) fn counting(mut self, kind: Option<&str>) -> Result<Self, AppError> {
        self.unit = kind.map(|key| self.kind(key)).transpose()?;
        Ok(self)
    }

    fn kind(&self, key: &str) -> Result<&'a Kind, AppError> {
        let known = self.frame.kinds.iter().find(|kind| kind.key == key);
        known.ok_or_else(|| AppError::bad(format!("Type de groupe « {key} » inconnu.")))
    }

    /// Vrai si l'événement `e` porte un groupe de ce type.
    fn has_group(&mut self, kind: &Kind) -> String {
        let number = format!("e.group_{}", kind.place);
        let Some(since) = kind.since else { return format!("{number} IS NOT NULL") };
        // Avant que la place se libère, seuls sont de ce type les groupes d'un historique importé, qui ont leur fiche ; les
        // autres sont du type retiré, qui n'en a plus.
        format!(
            "{number} IS NOT NULL AND (e.ts >= {} OR EXISTS (SELECT 1 FROM groups k WHERE k.project_id = e.project_id AND k.id = {number}))",
            self.sql.bind(since)
        )
    }

    /// Numéro du groupe de ce type, sur l'événement `e` ; NULL s'il n'en a pas.
    fn grouped(&mut self, kind: &Kind) -> String {
        let number = format!("e.group_{}", kind.place);
        if kind.since.is_none() { number } else { format!("CASE WHEN {} THEN {number} END", self.has_group(kind)) }
    }

    /// Vrai si cette condition porte sur le type de groupe qui se compte.
    pub(super) fn on_unit(&self, one: &Condition) -> bool {
        let named = (one.on == On::Group).then(|| group_property(&one.key)).flatten();
        self.unit.zip(named).is_some_and(|(kind, (key, _))| kind.key == key)
    }

    /// Lecture de ce que vise une série, avec toutes ses conditions. `goal` : son objectif, déjà lu.
    pub(super) fn new(
        scope: &'a QueryContext,
        frame: &'a Frame<'a>,
        range: &DayRange,
        series: &Series,
        goal: Option<&Goal>,
    ) -> Result<Self, AppError> {
        let mut common = frame.conditions.groups.iter().flat_map(|group| &group.filters).chain(frame.extra);
        let on_visits = visit_count(series).is_some()
            && !series.math.on_property()
            && beside(series, frame.by)
            && common.all(|one| alone(one.on));
        let scan = Scan::bare(scope, frame).counting(series.group.as_deref())?;
        let mut scan = scan.aimed(range, series, goal, on_visits, frame.filters)?;
        // Des conditions toutes à remplir se vérifient une par une, chacune au plus tôt.
        for one in series.filters.iter().chain(frame.extra) {
            scan.require(&[(std::slice::from_ref(one), Matching::All)], Matching::All)?;
        }
        let groups: Vec<(&[Condition], Matching)> =
            frame.conditions.groups.iter().map(|group| (&group.filters[..], group.matching)).collect();
        if frame.conditions.matching == Matching::Any && !groups.is_empty() {
            scan.require(&groups, Matching::Any)?;
            return Ok(scan);
        }
        for (filters, matching) in groups {
            if matching == Matching::Any {
                scan.require(&[(filters, matching)], Matching::All)?;
                continue;
            }
            for one in filters {
                scan.require(&[(std::slice::from_ref(one), Matching::All)], Matching::All)?;
            }
        }
        Ok(scan)
    }

    /// Lecture de ce que vise une série, avec ses seules conditions : ni celles de l'analyse, ni les filtres. `by` : la
    /// répartition qui s'y lira. Chaque geste y a son instant : une page vue n'a pas celui de sa visite.
    pub(super) fn own(
        self,
        range: &DayRange,
        series: &Series,
        goal: Option<&Goal>,
        by: &[Property],
    ) -> Result<Self, AppError> {
        let on_visits = series.what() == What::Everything && beside(series, by);
        let mut scan = self.aimed(range, series, goal, on_visits, &Filters::default())?;
        for one in &series.filters {
            scan.require(&[(std::slice::from_ref(one), Matching::All)], Matching::All)?;
        }
        Ok(scan)
    }

    /// Lecture de tout ce que vise une série sur `range`, avec ses seules conditions ; celles de l'analyse se vérifient
    /// ensuite ([`Self::holds`]), les textes qu'elles demandent étant lus. D'une visite, elles se vérifient sur elle tout
    /// entière (`journeys::chosen`) : elle n'a pas à lire ses événements.
    pub(super) fn before_conditions(
        self,
        range: &DayRange,
        series: &Series,
        goal: Option<&Goal>,
    ) -> Result<Self, AppError> {
        let on_visits = series.what() == What::Everything && beside(series, self.frame.by);
        let mut scan = self.aimed(range, series, goal, on_visits, &Filters::default())?;
        for one in &series.filters {
            scan.require(&[(std::slice::from_ref(one), Matching::All)], Matching::All)?;
        }
        Ok(scan)
    }

    /// Vrai pour une ligne de la période de `frame` qui remplit les conditions de l'analyse et les filtres.
    pub(super) fn holds(&mut self) -> Result<String, AppError> {
        let frame = self.frame;
        let mut clauses = vec![session_where(&mut self.sql, self.scope, &frame.range, frame.filters)];
        let word = |matching: Matching| if matching == Matching::Any { " OR " } else { " AND " };
        let mut groups = Vec::new();
        for group in frame.conditions.groups.iter().filter(|group| !group.filters.is_empty()) {
            let inner =
                group.filters.iter().map(|one| self.condition(one, At::Visit)).collect::<Result<Vec<_>, _>>()?;
            groups.push(format!("({})", inner.join(word(group.matching))));
        }
        if !groups.is_empty() {
            clauses.push(format!("({})", groups.join(word(frame.conditions.matching))));
        }
        for one in frame.extra {
            clauses.push(self.condition(one, At::Visit)?);
        }
        Ok(clauses.join(" AND "))
    }

    /// Vrai si les visites suffisent.
    pub(super) fn on_visits(&self) -> bool {
        self.events.is_none()
    }

    /// Instant de chaque geste : celui de l'événement, ou celui de la visite quand elle suffit.
    pub(super) fn instant(&mut self) -> String {
        if self.events.is_none() {
            return "s.anchor_at".into();
        }
        self.read.push("e.ts".into());
        format!("e.x{}", self.read.len() - 1)
    }

    /// Les visites de `range`, avec les événements que vise la série si les visites ne suffisent pas (`on_visits`).
    fn aimed(
        mut self,
        range: &DayRange,
        series: &Series,
        goal: Option<&Goal>,
        on_visits: bool,
        filters: &Filters,
    ) -> Result<Self, AppError> {
        let filter = session_where(&mut self.sql, self.scope, range, filters);
        self.visits.push(filter);
        // Le groupe est écrit sur l'événement.
        if on_visits && self.unit.is_none() {
            if visit_count(series) == Some("s.pageviews") {
                self.visits.push("s.pageviews > 0".into());
            }
        } else {
            let target = self.target(series, goal)?;
            let bounds = format!(
                "e.project_id = {} AND e.ts >= {} AND e.ts < {} AND {target}",
                self.sql.bind(self.scope.id),
                self.sql.bind(range.start),
                self.sql.bind(range.events_end()),
            );
            self.events = Some(std::iter::once(bounds).chain(self.in_group()).collect());
        }
        Ok(self)
    }

    /// Condition d'un événement `e` qui compte pour un groupe, quand ce sont eux qui se comptent.
    pub(super) fn in_group(&mut self) -> Option<String> {
        self.unit.map(|kind| self.has_group(kind))
    }

    /// Ce que vise la série, sur l'événement `e`.
    pub(super) fn target(&mut self, series: &Series, goal: Option<&Goal>) -> Result<String, AppError> {
        Ok(match series.what() {
            What::Everything => "true".into(),
            What::Events(names) => format!("e.name = ANY({}::text[])", self.sql.bind(names.to_vec())),
            What::Page(path) => format!("e.name = '{PAGEVIEW}' AND e.path = {}::text", self.sql.bind(path.to_string())),
            What::Goal(id) => {
                let goal = goal.ok_or_else(|| AppError::Internal(format!("objectif {id} non lu")))?;
                let kind = format!("{}::text", self.sql.bind(goal.kind.clone()));
                let value = format!("{}::text", self.sql.bind(goal.value.clone()));
                let legacy = self.sql.bind(goals::legacy_names());
                goals::matches_sql(self.scope, &kind, &value, &format!("{legacy}::text[]"))
            }
        })
    }

    /// Texte d'une propriété, vide quand elle manque.
    pub(super) fn text(&mut self, on: On, key: &str, at: At) -> Result<String, AppError> {
        let kept = |list: &mut Vec<String>, alias: &str, text: String| {
            let rank = list.iter().position(|known| *known == text).unwrap_or_else(|| {
                list.push(text);
                list.len() - 1
            });
            format!("{alias}.x{rank}")
        };
        Ok(match on {
            On::Event | On::Page => {
                let text = match (on, key) {
                    (On::Page, "path") => "e.path".into(),
                    (On::Page, "host") => "e.host".into(),
                    (On::Page, _) => format!("COALESCE(e.props->>'{PAGE_TITLE}', '')"),
                    _ => format!("COALESCE(e.props->>{}::text, '')", self.sql.bind(key.to_string())),
                };
                if at == At::Event { text } else { kept(&mut self.read, "e", text) }
            }
            On::Session => match Dimension::parse(key) {
                Some(Dimension::Session(_, expression)) => expression.into(),
                _ => return Err(AppError::bad(format!("Trait de visite « {key} » inconnu."))),
            },
            On::Person => {
                let text = format!("q.properties->>{}::text", self.sql.bind(key.to_string()));
                format!("COALESCE({}, '')", kept(&mut self.person, "p", text))
            }
            On::Cohort => format!("CASE WHEN {} THEN '{IN}' ELSE '{OUT}' END", self.member(key)?),
            On::Group => {
                let (kind, name) = group_property(key).ok_or_else(|| AppError::bad("Propriété de groupe inconnue."))?;
                let kind = self.kind(kind)?;
                let number = self.grouped(kind);
                let text = match name {
                    GROUP_KEY => "q.key".to_string(),
                    GROUP_NAME => GROUP_NAMED.to_string(),
                    _ => format!("q.properties->>{}::text", self.sql.bind(name.to_string())),
                };
                if at == At::Event {
                    let project = self.sql.bind(self.scope.id);
                    let row = format!("groups q WHERE q.project_id = {project} AND q.id = {number}");
                    return Ok(format!("COALESCE((SELECT {text} FROM {row}), '')"));
                }
                let (_, texts) = match self.groups.entry(kind.place) {
                    Entry::Occupied(known) => known.into_mut(),
                    Entry::Vacant(place) => place.insert((kept(&mut self.read, "e", number), Vec::new())),
                };
                format!("COALESCE({}, '')", kept(texts, &format!("g{}", kind.place), text))
            }
        })
    }

    /// Numéro de la personne de la visite.
    pub(super) fn person_id(&self) -> &'static str {
        if self.unit.is_some() { "s.person_id" } else { "s.actor_id" }
    }

    /// Vrai si la personne de la visite est de cette cohorte.
    fn member(&mut self, cohort: &str) -> Result<String, AppError> {
        let id = cohort.parse::<i64>().map_err(|_| AppError::bad("Cohorte inconnue."))?;
        let id = self.sql.bind(id);
        Ok(format!(
            "EXISTS (SELECT 1 FROM cohort_people c WHERE c.cohort_id = {id} AND c.person_id = {})",
            self.person_id()
        ))
    }

    pub(super) fn condition(&mut self, condition: &Condition, at: At) -> Result<String, AppError> {
        // Écrite telle quelle, PostgreSQL peut en faire une jointure.
        if condition.on == On::Cohort {
            let member = self.member(&condition.key)?;
            let inside = condition.values.first().is_some_and(|value| value == IN);
            return Ok(if inside { member } else { format!("NOT {member}") });
        }
        let text = self.text(condition.on, &condition.key, at)?;
        let values = &condition.values;
        let value = |rank: usize| values.get(rank).cloned().unwrap_or_default();
        let number = |scan: &mut Self, rank: usize| {
            scan.sql.bind(insight::number(&value(rank)).unwrap_or(f64::NAN)) + "::float8"
        };
        let dated = |scan: &mut Self, sign: &str| {
            let day = scan.sql.bind(value(0));
            format!(
                "({text} ~ '^[0-9]{{4}}-[0-9]{{2}}-[0-9]{{2}}' AND left({text}, 10) COLLATE \"C\" {sign} {day}::text)"
            )
        };
        // Une définition enregistrée par une autre version peut porter un motif refusé : il ne doit pas tout accepter.
        let pattern = |scan: &mut Self| {
            pattern::portable(&value(0)).map(|text| scan.sql.bind(text)).map_err(|why| AppError::bad(format!("{why}.")))
        };
        Ok(match condition.op {
            Op::Is => format!("{text} = ANY({}::text[])", self.sql.bind(values.clone())),
            Op::IsNot => format!("{text} <> ALL({}::text[])", self.sql.bind(values.clone())),
            Op::Contains => format!("strpos(lower({text}), lower({}::text)) > 0", self.sql.bind(value(0))),
            Op::NotContains => format!("strpos(lower({text}), lower({}::text)) = 0", self.sql.bind(value(0))),
            Op::StartsWith => format!("starts_with(lower({text}), lower({}::text))", self.sql.bind(value(0))),
            Op::EndsWith => {
                let end = format!("lower({}::text)", self.sql.bind(value(0)));
                format!("right(lower({text}), length({end})) = {end}")
            }
            Op::Matches => format!("{text} ~* {}::text", pattern(self)?),
            Op::NotMatches => format!("{text} !~* {}::text", pattern(self)?),
            Op::Gt | Op::Gte | Op::Lt | Op::Lte => {
                let sign = match condition.op {
                    Op::Gt => ">",
                    Op::Gte => ">=",
                    Op::Lt => "<",
                    _ => "<=",
                };
                format!("COALESCE({} {sign} {}, false)", number_sql(&text), number(self, 0))
            }
            Op::Between => {
                let (low, high) = (number(self, 0), number(self, 1));
                format!("COALESCE({} BETWEEN {low} AND {high}, false)", number_sql(&text))
            }
            Op::Before => dated(self, "<"),
            Op::After => dated(self, ">"),
            Op::Set => format!("{text} <> ''"),
            Op::NotSet => format!("{text} = ''"),
        })
    }

    /// Ajoute une exigence, là où tout ce qu'elle lit est déjà connu : des groupes de conditions, réunis par
    /// `outer`.
    fn require(&mut self, groups: &[(&[Condition], Matching)], outer: Matching) -> Result<(), AppError> {
        let early = groups.iter().flat_map(|(filters, _)| *filters).all(|one| matches!(one.on, On::Event | On::Page));
        let at = if early { At::Event } else { At::Visit };
        let word = |matching: Matching| if matching == Matching::Any { " OR " } else { " AND " };
        let mut parts = Vec::with_capacity(groups.len());
        for (filters, matching) in groups {
            let inner: Vec<String> = filters.iter().map(|one| self.condition(one, at)).collect::<Result<_, _>>()?;
            parts.push(format!("({})", inner.join(word(*matching))));
        }
        let clause = format!("({})", parts.join(word(outer)));
        match &mut self.events {
            Some(events) if early => events.push(clause),
            _ => self.visits.push(clause),
        }
        Ok(())
    }

    /// Début du pas d'une visite, à l'heure du site.
    pub(super) fn step(&mut self) -> String {
        let tz = self.sql.bind(self.scope.tz.name().to_string());
        format!("date_trunc('{}', s.anchor_at AT TIME ZONE {tz}::text)", self.frame.buckets.interval.name())
    }

    /// Valeur d'un critère de la répartition, ou sa tranche.
    fn label(&mut self, one: &Property) -> Result<String, AppError> {
        let text = self.text(one.on, &one.key, At::Visit)?;
        let Some(cuts) = &self.frame.cuts else { return Ok(text) };
        let (names, cuts) = (self.sql.bind(bins::names(cuts)), self.sql.bind(cuts.clone()));
        let number = number_sql(&text);
        // Sans borne, tous les nombres vont ensemble ; `width_bucket` refuse une liste vide.
        Ok(format!(
            "COALESCE(CASE WHEN cardinality({cuts}::float8[]) = 0 THEN CASE WHEN {number} IS NOT NULL THEN ({names}::text[])[1] END
                           ELSE ({names}::text[])[width_bucket({number}, {cuts}::float8[]) + 1] END, '')"
        ))
    }

    /// Valeurs de la répartition telles que lues, pour toujours ranger dans le même ordre deux gestes du même instant. Le nom
    /// d'une tranche ne le peut pas : il n'est pas le même dans la réponse et dans la liste des personnes.
    pub(super) fn ties(&mut self) -> Result<Vec<String>, AppError> {
        self.frame.by.iter().map(|one| self.text(one.on, &one.key, At::Visit)).collect()
    }

    /// Valeurs de la répartition : `… AS l0, … AS l1, `.
    pub(super) fn labels(&mut self) -> Result<String, AppError> {
        let mut out = String::new();
        for (rank, one) in self.frame.by.iter().enumerate() {
            let text = self.label(one)?;
            out.push_str(&format!("{text} AS l{rank}, "));
        }
        Ok(out)
    }

    /// `FROM … WHERE …`, une fois toutes les expressions écrites.
    pub(super) fn source(&mut self) -> String {
        let mut out = match &self.events {
            Some(events) => format!(
                "(SELECT e.session_id{}{} FROM events e WHERE {} OFFSET 0) e {}",
                columns(&self.read),
                self.group_column(),
                events.join(" AND "),
                self.visit()
            ),
            None => "sessions s".into(),
        };
        out.push_str(&self.people());
        format!("{out} WHERE {}", self.visits.join(" AND "))
    }

    /// Ce que la lecture des événements garde du groupe qui se compte.
    pub(super) fn group_column(&self) -> String {
        self.unit.map_or_else(String::new, |kind| format!(", e.group_{} AS unit", kind.place))
    }

    /// Jointure de la visite `s` de l'événement lu. Quand des groupes se comptent, elle en est une vue où le groupe tient la
    /// place de la personne : tout le calcul reste le même.
    pub(super) fn visit(&self) -> String {
        if self.unit.is_none() {
            return "JOIN sessions s ON s.id = e.session_id".into();
        }
        let kept: String = VISIT.iter().map(|column| format!("v.{column}, ")).collect();
        format!(
            "JOIN sessions v ON v.id = e.session_id
             CROSS JOIN LATERAL (SELECT {kept}e.unit AS actor_id, v.actor_id AS person_id, true AS identified) s"
        )
    }

    /// Jointure des fiches de personne et de groupe dont une expression a lu une propriété ; vide s'il n'y en a pas.
    pub(super) fn people(&mut self) -> String {
        let mut out = String::new();
        if self.person.is_empty() && self.groups.is_empty() {
            return out;
        }
        let project = self.sql.bind(self.scope.id);
        if !self.person.is_empty() {
            out = format!(
                " LEFT JOIN (SELECT q.id{} FROM persons q WHERE q.project_id = {project} OFFSET 0) p ON p.id = {}",
                columns(&self.person),
                self.person_id()
            );
        }
        for (place, (number, texts)) in &self.groups {
            out.push_str(&format!(
                " LEFT JOIN (SELECT q.id{} FROM groups q WHERE q.project_id = {project} AND q.type_idx = {place} OFFSET 0) g{place}
                         ON g{place}.id = {number}",
                columns(texts)
            ));
        }
        out
    }
}

/// Nom d'un groupe `q` : sa propriété « name », ou à défaut sa clé.
pub const GROUP_NAMED: &str = "COALESCE(NULLIF(q.properties->>'name', ''), q.key)";

/// Colonnes d'une visite, sauf celles qui disent qui l'a faite.
const VISIT: [&str; 26] = [
    "id",
    "project_id",
    "anchor_at",
    "started_at",
    "last_at",
    "pageviews",
    "actions",
    "events",
    "entry_host",
    "entry_path",
    "entry_at",
    "exit_path",
    "exit_at",
    "channel",
    "referrer_host",
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "device",
    "browser",
    "os",
    "lang",
    "screen_w",
    "country",
    "region",
    "city",
];

/// Fiches de ce qui se compte : des personnes, ou des groupes. Les deux ont leur numéro (`id`) et leur première fois.
pub(super) fn files(group: Option<&String>) -> &'static str {
    if group.is_some() { "groups" } else { "persons" }
}

/// Textes à lire d'avance, nommés `x0`, `x1`…
pub(super) fn columns(list: &[String]) -> String {
    list.iter().enumerate().map(|(rank, text)| format!(", {text} AS x{rank}")).collect()
}

/// Vrai si une propriété se lit sans les événements.
pub(super) fn alone(on: On) -> bool {
    matches!(on, On::Session | On::Person | On::Cohort)
}

/// Vrai si les conditions d'une série et la répartition `by` se lisent sans les événements.
fn beside(series: &Series, by: &[Property]) -> bool {
    by.iter().all(|one| alone(one.on)) && series.filters.iter().all(|one| alone(one.on))
}

/// Colonne d'une visite qui compte déjà ce que vise la série : tous ses événements, ou ses pages vues.
pub(super) fn visit_count(series: &Series) -> Option<&'static str> {
    match series.what() {
        What::Everything => Some("s.events"),
        What::Events([name]) if name == PAGEVIEW => Some("s.pageviews"),
        _ => None,
    }
}

/// Vrai si les journées archivées savent répondre à cette série : un total du site, sans rien qui le découpe.
fn from_archives(frame: &Frame<'_>, series: &Series) -> bool {
    let counted = match series.what() {
        What::Everything => matches!(series.math, Math::Total | Math::Visitors | Math::Sessions),
        _ => visit_count(series).is_some() && series.math == Math::Total,
    };
    counted
        && frame.by.is_empty()
        && frame.filters.is_empty()
        && frame.extra.is_empty()
        && frame.conditions.is_empty()
        && series.filters.is_empty()
        && series.group.is_none()
}

/// Ce que le mode sans bandeau ferme, et qui n'a donc jamais à être calculé. `extra` : conditions en plus de
/// celles de la définition.
pub fn open(scope: &QueryContext, query: &insight::Query, extra: &[Condition]) -> Result<(), AppError> {
    if !scope.exempt {
        return Ok(());
    }
    let refused = |why: &str| Err(exempt::closed(why));
    match query {
        insight::Query::Trends(trends) if trends.shape != insight::Shape::Series => {
            return refused("l'activité par heure et l'étendue des valeurs y laisseraient voir des visites une à une.");
        }
        insight::Query::Trends(_) => {}
        insight::Query::Funnel(funnel) => return journeys::open(funnel, extra),
        insight::Query::Paths(paths) if paths.precise() && extra.is_empty() => return Ok(()),
        insight::Query::Paths(_) => {
            return refused(
                "un parcours y suit les pages depuis une page de départ ou jusqu'à une page d'arrivée, sans condition, \
                 exclusion ni regroupement, et en nomme six à chaque étape.",
            );
        }
        insight::Query::Stickiness(_) | insight::Query::Lifecycle(_) | insight::Query::Retention(_) => {
            return refused("l'assiduité, la rétention et le cycle de vie suivent des personnes d'un jour à l'autre.");
        }
    }
    if !query.group_kinds().is_empty() {
        return refused("un groupe pourrait ne réunir qu'un visiteur.");
    }
    if query.conditions().chain(extra).next().is_some() || !query.split().0.is_empty() {
        return refused("les conditions et les répartitions sont fermées, un croisement pourrait isoler un visiteur.");
    }
    // L'arrondi d'un total laisse voir l'événement rare qu'on y ajoute : 74 pages vues s'affichent 70, et 80 avec
    // une seule demande de devis.
    if query.series().iter().any(|one| matches!(one.what(), What::Events(names) if names.len() > 1)) {
        return refused("une série y compte un seul événement. Mettez les autres à part, une formule les additionne.");
    }
    if query.series().iter().any(|one| !matches!(one.math, Math::Total | Math::Visitors | Math::Sessions)) {
        return refused("une série y compte un nombre de fois, des visiteurs ou des visites.");
    }
    Ok(())
}

/// Un nombre lu, pas encore tel qu'il se montre.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Count {
    value: f64,
    /// Visiteurs qui ont fait `value`, en mode sans bandeau.
    crowd: i64,
}

impl Count {
    fn add(self, other: Self) -> Self {
        Self { value: self.value + other.value, crowd: self.crowd + other.crowd }
    }

    /// En mode sans bandeau, seuls restent exacts les totaux du site que l'audience montre aussi (visites,
    /// visiteurs, pages vues) ; tout autre est à la dizaine, et nul sous cinq visiteurs.
    fn shown(self, scope: &QueryContext, series: &Series) -> f64 {
        let exact = match series.what() {
            // Du nombre de tous les événements, il ne s'agit ici que des pages vues (`from_list`).
            What::Everything => true,
            _ => visit_count(series).is_some() && series.math == Math::Total,
        };
        match (scope.exempt, exact) {
            (false, _) | (true, true) => self.value,
            _ if scope.hides(self.crowd) => 0.0,
            _ => scope.rounded(self.value.round() as i64) as f64,
        }
    }
}

/// Expressions d'un calcul : ce que garde chaque groupe de lignes, sa valeur, et ce qui classe les valeurs
/// d'une répartition.
struct Shape {
    /// Colonnes qui distinguent les lignes gardées, en plus de la valeur ventilée et du pas.
    apart: Vec<&'static str>,
    /// Colonnes calculées par groupe de lignes, ou une ligne par événement si `grouped` est faux.
    kept: String,
    grouped: bool,
    value: String,
    /// Un compte se classe par sa valeur ; une moyenne ou un extrême, par le nombre d'événements : une valeur
    /// vue une seule fois ne passe pas devant toutes les autres.
    score: String,
}

impl Shape {
    /// Une ligne, une personne.
    fn one() -> Self {
        let count = || String::from("COUNT(h.who)");
        Self { apart: Vec::new(), kept: String::new(), grouped: true, value: count(), score: count() }
    }
}

fn shape(scan: &mut Scan<'_>, series: &Series) -> Result<Shape, AppError> {
    let counted = visit_count(series).filter(|_| scan.events.is_none());
    if series.math.on_property() {
        let property = series.property.as_ref().ok_or_else(|| AppError::bad("Choisissez la propriété à calculer."))?;
        let text = scan.text(property.on, &property.key, At::Visit)?;
        let centile = |n: &str| format!("percentile_cont({n}) WITHIN GROUP (ORDER BY h.v)");
        let value = match series.math {
            Math::Sum => "SUM(h.v)".into(),
            Math::Avg => "AVG(h.v)".into(),
            Math::Min => "MIN(h.v)".into(),
            Math::Max => "MAX(h.v)".into(),
            Math::Median => centile("0.5"),
            Math::P75 => centile("0.75"),
            Math::P90 => centile("0.9"),
            Math::P95 => centile("0.95"),
            _ => centile("0.99"),
        };
        return Ok(Shape {
            apart: Vec::new(),
            kept: format!("{} AS v, {text} <> '' AS given", number_sql(&text)),
            grouped: false,
            score: if series.math == Math::Sum { value.clone() } else { "COUNT(h.v)".into() },
            value,
        });
    }
    // Une visite n'est qu'une ligne de `sessions`, mais plusieurs événements.
    let by_visit = series.math == Math::Sessions && counted.is_none();
    let by_person = matches!(series.math, Math::Visitors | Math::PerVisitor) || scan.scope.exempt;
    let apart = [by_person.then_some("s.actor_id AS who"), by_visit.then_some("s.id AS visit")];
    let kept = match counted {
        Some(_) if from_list(scan.scope, series) => "SUM(s.pageviews) AS n".into(),
        Some(column) if series.math != Math::Sessions => format!("SUM({column}) AS n"),
        _ => "COUNT(*) AS n".into(),
    };
    let (value, score) = match series.math {
        Math::Visitors => ("COUNT(DISTINCT h.who)", "COUNT(DISTINCT h.who)"),
        Math::Sessions if by_visit => ("COUNT(DISTINCT h.visit)", "COUNT(DISTINCT h.visit)"),
        Math::PerVisitor => ("SUM(h.n)::float8 / NULLIF(COUNT(DISTINCT h.who), 0)", "SUM(h.n)"),
        _ => ("SUM(h.n)", "SUM(h.n)"),
    };
    Ok(Shape {
        apart: apart.into_iter().flatten().collect(),
        kept,
        grouped: true,
        value: value.into(),
        score: score.into(),
    })
}

/// Vrai pour le nombre de tous les événements d'un site sans bandeau : ses pages vues, exactes, plus les autres
/// tels que leur liste les montre (`audience::listed`).
fn from_list(scope: &QueryContext, series: &Series) -> bool {
    scope.exempt && series.math == Math::Total && series.what() == What::Everything
}

/// Bornes des tranches où ranger les nombres que lit la répartition de `frame`, à peu près autant remplies l'une que
/// l'autre ; None si la série n'en a aucun.
pub async fn cuts(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
    wanted: u8,
) -> Result<Option<Vec<f64>>, AppError> {
    let [one] = frame.by else { return Ok(None) };
    let (mut scan, read) = if series.math == Math::FirstEver {
        // Seules les premières fois se rangent : les suivantes ne disent rien de leurs nombres.
        let (scan, hits) = firsts::hits(scope, frame, series, goal)?;
        (scan, format!("SELECT {} AS v FROM ({hits}) f", number_sql("f.l0")))
    } else {
        let mut scan = Scan::new(scope, frame, &frame.range, series, goal)?;
        let number = number_sql(&scan.text(one.on, &one.key, At::Visit)?);
        // Une personne ou un groupe n'a qu'une valeur, quel que soit le nombre de fois où il revient.
        let owner = match one.on {
            On::Person => Some(scan.person_id().to_string()),
            On::Group => {
                let kind = group_property(&one.key).and_then(|(kind, _)| scan.kind(kind).ok());
                kind.and_then(|kind| scan.groups.get(&kind.place)).map(|(number, _)| number.clone())
            }
            _ => None,
        };
        let each = owner.map_or_else(String::new, |owner| format!("DISTINCT ON ({owner}) "));
        let source = scan.source();
        (scan, format!("SELECT {each}{number} AS v FROM {source}"))
    };
    let slots = scan.sql.bind(i64::from(wanted) * bins::SLOTS);
    // Chaque nombre, combien de fois il vient, et combien il y en a jusqu'à lui ; puis celui où s'arrête chaque fraction de
    // part, un seul : la fin d'une part, et les fractions juste avant et juste après elle.
    scan.sql.text = format!(
        "WITH each AS (SELECT h.v, COUNT(*) AS n FROM ({read}) h WHERE h.v IS NOT NULL GROUP BY h.v),
              laid AS (SELECT v, n, (SUM(n) OVER (ORDER BY v))::int8 AS upto, (SUM(n) OVER ())::int8 AS total,
                              LAG(v) OVER (ORDER BY v) AS v0, LAG(n) OVER (ORDER BY v) AS n0,
                              LEAD(v) OVER (ORDER BY v) AS v1, LEAD(n) OVER (ORDER BY v) AS n1 FROM each)
         SELECT v, n, upto, total, v0, n0, v1, n1, slot
           FROM laid, generate_series((upto - n) * {slots}::int8 / total + 1, LEAST(upto * {slots}::int8 / total, {slots}::int8 - 1)) slot
          WHERE slot % {around} IN (0, 1, {around} - 1) AND slot BETWEEN {around} - 1 AND {slots}::int8 - {around} + 1
          ORDER BY slot",
        around = bins::SLOTS,
    );
    let rows = client.query(&scan.sql.text, &scan.sql.refs()).await?;
    let Some(first) = rows.first() else { return Ok(None) };
    let mass = |row: &Row, at: usize| {
        let (value, count) = (row.get::<_, Option<f64>>(at), row.get::<_, Option<i64>>(at + 1));
        value.zip(count).map(|(value, count)| Mass { value, count })
    };
    let mark = |around: &[Row]| {
        let [sooner, row, later] = around else { return None };
        let (upto, before, after) = (row.get(2), mass(row, 4), mass(row, 6));
        Some(Mark { own: mass(row, 0)?, upto, before, after, sooner: sooner.get(0), later: later.get(0) })
    };
    let marks: Vec<Mark> = rows.chunks(3).filter_map(mark).collect();
    Ok(Some(bins::cuts(&marks, first.get(3))))
}

/// Les valeurs montrées d'une répartition, en SQL : celles qu'on donne, ou les premières de `hits` d'après
/// `score` ; `counted` : sans celles dont il vaut zéro. Rend aussi la jointure qui range une ligne `h` sous l'une d'elles.
pub(super) fn ranked(
    scan: &mut Scan<'_>,
    labels: Option<&[Vec<String>]>,
    score: &str,
    counted: bool,
    limit: i64,
) -> (String, String) {
    let count = scan.frame.by.len();
    let names = (0..count).map(|rank| format!("l{rank}")).collect::<Vec<_>>().join(", ");
    let top = match labels {
        Some(labels) => {
            let columns: Vec<String> = (0..count)
                .map(|rank| {
                    let column: Vec<String> =
                        labels.iter().map(|one| one.get(rank).cloned().unwrap_or_default()).collect();
                    format!("{}::text[]", scan.sql.bind(column))
                })
                .collect();
            format!(
                "SELECT {names}, rank::int4 AS rank FROM unnest({}) WITH ORDINALITY AS given({names}, rank)",
                columns.join(", ")
            )
        }
        None => {
            let order = (0..count).map(|rank| format!("l{rank} COLLATE \"C\"")).collect::<Vec<_>>().join(", ");
            // Des tranches se suivent dans l'ordre des nombres, et ce qui n'en est pas un vient après elles.
            let first = match &scan.frame.cuts {
                Some(_) => "l0 = '', NULLIF(split_part(l0, '|', 1), '')::float8 NULLS FIRST",
                None => "score DESC NULLS LAST",
            };
            let limit = scan.sql.bind(limit);
            let counted = if counted { " WHERE score > 0" } else { "" };
            format!(
                "SELECT {names}, (ROW_NUMBER() OVER (ORDER BY {first}, {order}))::int4 AS rank
                   FROM (SELECT {names}, {score} AS score FROM hits h GROUP BY {names}) scored{counted}
                  ORDER BY rank LIMIT {limit}"
            )
        }
    };
    let on = (0..count).map(|rank| format!("t.l{rank} = h.l{rank}")).collect::<Vec<_>>().join(" AND ");
    (top, on)
}

/// Une valeur lue.
struct Cell {
    /// Rang de la valeur ventilée ; None : le reste.
    rank: Option<i32>,
    /// Début du pas ; None : la période entière.
    at: Option<NaiveDateTime>,
    count: Option<Count>,
}

/// Lignes lues, avant d'être rangées.
#[derive(Default)]
struct Read {
    cells: Vec<Cell>,
    labels: Vec<Vec<String>>,
    unread: i64,
}

async fn read(client: &impl GenericClient, sql: &Sql) -> Result<Read, AppError> {
    let mut out = Read::default();
    for row in client.query(&sql.text, &sql.refs()).await? {
        if let Some(labels) = row.get::<_, Option<Vec<String>>>(5) {
            out.labels.push(labels);
            continue;
        }
        let at: Option<NaiveDateTime> = row.get(1);
        if at.is_none() {
            out.unread += row.get::<_, i64>(4);
        }
        let count = row.get::<_, Option<f64>>(2).map(|value| Count { value, crowd: row.get(3) });
        out.cells.push(Cell { rank: row.get(0), at, count });
    }
    Ok(out)
}

/// Lignes lues, réunies par valeur de la répartition, par pas, et selon ce que demande le calcul.
fn hits(scan: &mut Scan<'_>, shape: &Shape) -> Result<String, AppError> {
    let (split, step) = (scan.labels()?, scan.step());
    let apart = shape.apart.iter().map(|column| format!(", {column}")).collect::<String>();
    // Les lignes d'un même groupe se réunissent dès la lecture : il en reste une par personne ou par visite et
    // par pas, au lieu d'une par événement.
    let keys = (1..=scan.frame.by.len() + 1 + shape.apart.len()).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
    let grouped = if shape.grouped { format!("GROUP BY {keys}") } else { String::new() };
    let source = scan.source();
    Ok(format!("SELECT {split}{step} AS at{apart}, {} FROM {source} {grouped}", shape.kept))
}

/// Une série de l'analyse sur les jours de `frame`. `labels` : les valeurs de la répartition déjà choisies par
/// une série d'avant, ou par la période que celle-ci compare ; sans elles, la série choisit les siennes.
pub async fn lines(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
    labels: Option<&[Vec<String>]>,
) -> Result<Drawn, AppError> {
    if frame.buckets.void.len() == frame.buckets.starts.len() {
        // Rien n'a commencé : il n'y a rien à lire.
        let blank = frame.blank(series.math, false);
        let (labels, lines) =
            if frame.by.is_empty() { (vec![Vec::new()], vec![blank.clone()]) } else { Default::default() };
        return Ok(Drawn { labels, lines, rest: None, blank, unread: 0 });
    }
    if let Some(days) = series.math.window() {
        return rolling(client, scope, frame, series, goal, labels, days).await;
    }
    let archives = from_archives(frame, series);
    let (mut scan, hits, shape) = if series.math == Math::FirstEver {
        let (scan, hits) = firsts::hits(scope, frame, series, goal)?;
        (scan, hits, Shape::one())
    } else {
        let mut scan = Scan::new(scope, frame, &frame.range, series, goal)?;
        let shape = shape(&mut scan, series)?;
        let hits = hits(&mut scan, &shape)?;
        (scan, hits, shape)
    };
    let crowd = if scope.exempt { "COUNT(DISTINCT h.who) FILTER (WHERE h.n > 0)" } else { "0::int8" };
    let unread = if shape.grouped { "0::int8" } else { "COUNT(*) FILTER (WHERE h.given AND h.v IS NULL)" };
    let cells = format!("h.at, ({})::float8, {crowd}, {unread}, NULL::text[]", shape.value);
    scan.sql.text = if frame.by.is_empty() {
        format!("WITH hits AS ({hits}) SELECT 1::int4, {cells} FROM hits h GROUP BY GROUPING SETS ((h.at), ())")
    } else {
        let (top, on) = ranked(&mut scan, labels, &shape.score, false, frame.limit);
        let names = (0..frame.by.len()).map(|rank| format!("t.l{rank}")).collect::<Vec<_>>().join(", ");
        format!(
            "WITH hits AS ({hits}), top AS ({top})
             SELECT t.rank, {cells} FROM hits h LEFT JOIN top t ON {on} GROUP BY GROUPING SETS ((t.rank, h.at), (t.rank))
             UNION ALL
             (SELECT t.rank, NULL::timestamp, NULL::float8, 0::int8, 0::int8, ARRAY[{names}]
                FROM top t ORDER BY t.rank)"
        )
    };
    let read = read(client, &scan.sql).await?;
    let labels = if frame.by.is_empty() { vec![Vec::new()] } else { read.labels };
    let blank = frame.blank(series.math, archives);
    let mut lines = vec![blank.clone(); labels.len()];
    let mut rest = None;
    let days = if archives { archived(client, scope, frame, series).await? } else { Vec::new() };
    // Ce que les journées archivées ajoutent à chaque pas, et à la période.
    let mut added: BTreeMap<Option<usize>, Count> = BTreeMap::new();
    for (day, count) in &days {
        let step = frame.buckets.rank(frame.buckets.interval.start(day.and_time(NaiveTime::MIN)));
        for at in std::iter::once(None).chain(step.map(Some)) {
            let sum = added.entry(at).or_default();
            *sum = sum.add(*count);
        }
    }
    let unknown = frame.unknown(archives);
    let put = |line: &mut Line, step: Option<usize>, count: Count| match step {
        None if line.since.is_some() => line.total = Some(count.shown(scope, series)),
        Some(step) if !unknown[step] => line.values[step] = Some(count.shown(scope, series)),
        _ => {}
    };
    let mut detailed = false;
    for Cell { rank, at, count } in read.cells {
        let line = match rank {
            Some(rank) => lines.get_mut(rank as usize - 1),
            None => Some(rest.get_or_insert_with(|| blank.clone())),
        };
        let (Some(line), Some(count)) = (line, count) else { continue };
        detailed |= count.value > 0.0;
        let step = at.map(|at| frame.buckets.rank(at));
        if step != Some(None) {
            let step = step.flatten();
            put(line, step, count.add(added.remove(&step).unwrap_or_default()));
        }
    }
    added.into_iter().for_each(|(step, count)| put(&mut lines[0], step, count));
    if from_list(scope, series) {
        let listed = audience::listed(client, scope, &frame.range, frame.buckets.interval).await?;
        let steps = listed.steps.iter().map(|(day, n)| (frame.buckets.rank(day.and_time(NaiveTime::MIN)), *n));
        for (step, n) in steps {
            if let Some(value) = step.and_then(|step| lines[0].values[step].as_mut()) {
                *value += n as f64;
            }
        }
        lines[0].total = lines[0].total.map(|total| total + listed.whole as f64);
    }
    // Une même personne peut compter dans deux journées archivées, ou dans une et dans le détail.
    lines[..days.len().min(1)].iter_mut().for_each(|line| {
        line.estimated = series.math == Math::Visitors && (days.len() > 1 || detailed);
    });
    Ok(Drawn { labels, lines, rest, blank, unread: read.unread })
}

/// Ce que compte une série du site entier, chaque journée archivée.
async fn archived(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
) -> Result<Vec<(NaiveDate, Count)>, AppError> {
    let value = match (series.math, visit_count(series)) {
        (Math::Visitors, _) => "visitors",
        (Math::Sessions, _) => "sessions",
        (_, Some("s.pageviews")) => "pageviews",
        _ if from_list(scope, series) => "pageviews",
        _ => "events",
    };
    let rows = client
        .query(
            &format!(
                "SELECT day, {value}, visitors FROM audience_archive_days
                  WHERE project_id = $1 AND day BETWEEN $2 AND $3"
            ),
            &[&scope.id, &frame.range.from, &frame.range.to],
        )
        .await?;
    let count = |row: &tokio_postgres::Row| Count { value: row.get::<_, i64>(1) as f64, crowd: row.get(2) };
    Ok(rows.iter().map(|row| (row.get(0), count(row))).collect())
}

/// Personnes reconnues actives dans les `days` jours qui finissent chaque jour. Chaque venue ouvre un
/// intervalle, que la venue suivante ferme si elle arrive avant sa fin : la courbe est la somme des entrées et
/// des sorties, en une lecture, quelle que soit la largeur de la fenêtre. Une semaine ou un mois vaut son
/// dernier jour ; la période aussi.
async fn rolling(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
    labels: Option<&[Vec<String>]>,
    days: i64,
) -> Result<Drawn, AppError> {
    // Qui est venu juste avant la période y est encore actif.
    let early = frame.range.from - Duration::days(days - 1);
    let start = day_start(early, scope.tz).ok_or_else(|| AppError::bad("Date invalide."))?;
    let mut scan = Scan::new(scope, frame, &DayRange { from: early, start, ..frame.range }, series, goal)?;
    scan.visits.push("s.identified".into());
    let split = scan.labels()?;
    let tz = scan.sql.bind(scope.tz.name().to_string());
    let source = scan.source();
    let (from, to) = (scan.sql.bind(frame.range.from), scan.sql.bind(frame.range.to));
    let hits = format!(
        "SELECT DISTINCT {split}(s.anchor_at AT TIME ZONE {tz}::text)::date AS day, s.actor_id AS who FROM {source}"
    );
    let (top, join, names) = if frame.by.is_empty() {
        ("SELECT 1::int4 AS rank".to_string(), "true".to_string(), String::new())
    } else {
        let score = format!("COUNT(DISTINCT h.who) FILTER (WHERE h.day >= {from}::date)");
        let (top, on) = ranked(&mut scan, labels, &score, false, frame.limit);
        let names = (0..frame.by.len()).map(|rank| format!("t.l{rank}")).collect::<Vec<_>>().join(", ");
        (top, on, names)
    };
    let labelled = if names.is_empty() {
        String::new()
    } else {
        format!(
            " UNION ALL (SELECT t.rank, NULL::timestamp, NULL::float8, 0::int8, 0::int8, ARRAY[{names}]
                           FROM top t ORDER BY t.rank)"
        )
    };
    scan.sql.text = format!(
        "WITH hits AS ({hits}), top AS ({top}),
              seen AS (SELECT DISTINCT t.rank, h.who, h.day FROM hits h LEFT JOIN top t ON {join}),
              spans AS (SELECT rank, day, LEAST(day + {days}, LEAD(day) OVER (PARTITION BY rank, who ORDER BY day)) AS past
                          FROM seen),
              moves AS (SELECT rank, GREATEST(day, {from}::date) AS day, 1 AS d FROM spans WHERE past > {from}::date
                        UNION ALL
                        SELECT rank, past, -1 FROM spans WHERE past > {from}::date AND past <= {to}::date)
         SELECT rank, day::timestamp, (SUM(SUM(d)) OVER (PARTITION BY rank ORDER BY day))::float8, 0::int8, 0::int8,
                NULL::text[]
           FROM moves GROUP BY rank, day{labelled}"
    );
    let read = read(client, &scan.sql).await?;
    let labels = if frame.by.is_empty() { vec![Vec::new()] } else { read.labels };
    let mut moves: BTreeMap<Option<i32>, BTreeMap<NaiveDate, f64>> = BTreeMap::new();
    for Cell { rank, at, count } in read.cells {
        if let (Some(at), Some(count)) = (at, count) {
            moves.entry(rank).or_default().insert(at.date(), count.value);
        }
    }
    let empty = BTreeMap::new();
    let line = |rank: Option<i32>| frame.actives(moves.get(&rank).unwrap_or(&empty), days);
    let lines = (1..=labels.len() as i32).map(|rank| line(Some(rank))).collect();
    let rest = line(None);
    let rest = rest.values.iter().any(|value| value.is_some_and(|n| n > 0.0)).then_some(rest);
    Ok(Drawn { labels, lines, rest, blank: frame.blank(series.math, false), unread: 0 })
}

impl Frame<'_> {
    /// Courbe des actifs, d'après leur nombre les jours où il change.
    fn actives(&self, changes: &BTreeMap<NaiveDate, f64>, days: i64) -> Line {
        let on = |day: NaiveDate| changes.range(..=day).next_back().map_or(0.0, |(_, count)| *count);
        let unknown = self.unknown(false);
        let values = self.buckets.starts.iter().zip(unknown).map(|(start, unknown)| {
            let last = (self.buckets.interval.next(*start).date() - Duration::days(1)).min(self.range.to);
            // Une fenêtre qui déborde sur des jours effacés compterait trop peu de monde.
            let whole = self.kept.detail_from.is_none_or(|first| last - Duration::days(days - 1) >= first);
            (!unknown && whole).then(|| on(last))
        });
        let values: Vec<Option<f64>> = values.collect();
        // Le total est celui du dernier jour : il ne dépend que de sa fenêtre. Si la mesure a commencé pendant
        // elle, il est juste, mais trop petit pour qu'on lui en compare un autre.
        let total = values.last().copied().flatten();
        let opened = self.range.to - Duration::days(days - 1);
        let whole = self.kept.measured_from.is_some_and(|first| first <= opened);
        Line { total, values, estimated: false, since: total.filter(|_| whole).map(|_| self.range.from) }
    }
}

/// Jours que lit un pas de la période, ou la période entière.
pub fn days_of(scope: &QueryContext, frame: &Frame<'_>, step: Option<usize>) -> Result<DayRange, AppError> {
    let Some(start) = step.and_then(|step| frame.buckets.starts.get(step)) else { return Ok(frame.range) };
    let last = (frame.buckets.interval.next(*start) - Duration::minutes(1)).date();
    let (from, to) = (start.date().max(frame.range.from), last.min(frame.range.to));
    DayRange::new(from, to, scope.tz).ok_or_else(|| AppError::bad("Date invalide."))
}

/// Qui compte une série à ce pas, ou sur toute la période. `labels` : la valeur de la répartition ; sans elle, `frame`
/// n'en a pas.
pub fn who(
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
    step: Option<usize>,
    labels: &[String],
) -> Result<Who, AppError> {
    let mut range = days_of(scope, frame, step)?;
    if let Some(days) = series.math.window() {
        // Les actifs d'un pas sont ceux de la fenêtre qui finit son dernier jour.
        let from = range.to - Duration::days(days - 1);
        range = DayRange::new(from, range.to, scope.tz).ok_or_else(|| AppError::bad("Date invalide."))?;
    }
    if series.math == Math::FirstEver {
        let (mut scan, hits) = firsts::hits(scope, frame, series, goal)?;
        let mut clauses = Vec::new();
        if let Some(step) = step {
            clauses.push(format!("h.at = {}::timestamp", scan.sql.bind(frame.buckets.starts[step])));
        }
        for (rank, label) in labels.iter().enumerate() {
            clauses.push(format!("h.l{rank} = {}::text", scan.sql.bind(label.clone())));
        }
        let kept = if clauses.is_empty() { String::from("true") } else { clauses.join(" AND ") };
        return Ok(Who {
            sql: scan.sql,
            with: String::new(),
            text: format!("SELECT h.who FROM ({hits}) h WHERE {kept}"),
        });
    }
    let mut scan = Scan::new(scope, frame, &range, series, goal)?;
    if series.math.window().is_some() {
        scan.visits.push("s.identified".into());
    }
    if let Some(property) = series.property.as_ref().filter(|_| series.math.on_property()) {
        let text = scan.text(property.on, &property.key, At::Visit)?;
        scan.visits.push(format!("{} IS NOT NULL", number_sql(&text)));
    }
    if let Some(start) =
        step.map(|step| frame.buckets.starts[step]).filter(|_| frame.buckets.interval == Interval::Hour)
    {
        let at = scan.step();
        let start = scan.sql.bind(start);
        scan.visits.push(format!("{at} = {start}::timestamp"));
    }
    for (one, label) in frame.by.iter().zip(labels) {
        let (text, label) = (scan.label(one)?, scan.sql.bind(label.clone()));
        scan.visits.push(format!("{text} = {label}::text"));
    }
    let text = format!("SELECT s.actor_id AS who FROM {}", scan.source());
    Ok(Who { sql: scan.sql, with: String::new(), text })
}

/// Qui est venu pendant ce nombre de pas de la période.
pub fn who_stuck(
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
    steps: i64,
) -> Result<Who, AppError> {
    let mut scan = Scan::new(scope, frame, &frame.range, series, goal)?;
    scan.visits.push("s.identified".into());
    let (step, steps, source) = (scan.step(), scan.sql.bind(steps), scan.source());
    let text = format!(
        "SELECT s.actor_id AS who FROM {source} GROUP BY s.actor_id HAVING COUNT(DISTINCT {step}) = {steps}::int8"
    );
    Ok(Who { sql: scan.sql, with: String::new(), text })
}

/// Qui est à cette étape de son cycle de vie, à ce pas ou à l'un de ceux de la période.
pub fn who_lives(
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
    stage: &str,
    step: Option<usize>,
) -> Result<Who, AppError> {
    let Some((first, last)) = lived(frame).1 else { return Ok(Who::known(Vec::new())) };
    let (mut sql, with) = stages(scope, frame, series, goal, first, last)?;
    let mut text = format!("SELECT who FROM stages WHERE stage = {}::text", sql.bind(stage.to_string()));
    if let Some(step) = step {
        text.push_str(&format!(" AND at = {}::date", sql.bind(frame.buckets.starts[step].date())));
    }
    Ok(Who { sql, with, text })
}

/// Assiduité : combien de personnes reconnues sont venues pendant 1, 2, 3… pas de la période. Le total est celui
/// des personnes.
pub async fn stickiness(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
) -> Result<Line, AppError> {
    let mut scan = Scan::new(scope, frame, &frame.range, series, goal)?;
    scan.visits.push("s.identified".into());
    let (step, source) = (scan.step(), scan.source());
    scan.sql.text = format!(
        "SELECT steps, COUNT(*) FROM (SELECT COUNT(DISTINCT {step}) AS steps FROM {source} GROUP BY s.actor_id) people
          GROUP BY steps"
    );
    let since = frame.since(false);
    let mut values = vec![since.map(|_| 0.0); frame.buckets.starts.len()];
    if since.is_some() {
        for row in client.query(&scan.sql.text, &scan.sql.refs()).await? {
            let (steps, people): (i64, i64) = (row.get(0), row.get(1));
            if let Some(value) = values.get_mut(steps as usize - 1) {
                *value = Some(people as f64);
            }
        }
    }
    Ok(Line { total: values.iter().copied().sum(), values, estimated: false, since })
}

/// Cycle de vie, pas par pas. Une même personne revient ou s'en va plusieurs fois : le total d'une étape compte
/// les personnes différentes qui y sont passées.
#[derive(Debug, Clone, PartialEq)]
pub struct Stages {
    /// Vues pour la première fois.
    pub new: Line,
    /// Déjà là au pas d'avant.
    pub returning: Line,
    /// Revenues après une absence.
    pub back: Line,
    /// Là au pas d'avant, plus à celui-ci. Sans valeur à un pas que l'instant présent ou la période coupe : elles
    /// ont pu y revenir plus tard.
    pub gone: Line,
}

/// Pas d'un cycle de vie que rien ne permet de connaître, puis le premier connu, et le dernier où l'on sait qui est parti.
fn lived(frame: &Frame<'_>) -> (Vec<bool>, Option<(NaiveDate, NaiveDate)>) {
    let previous = |day: NaiveDate| frame.buckets.interval.start_day(day - Duration::days(1));
    // Un pas a besoin du précédent, qui doit être entier.
    let unknown: Vec<bool> = frame
        .buckets
        .starts
        .iter()
        .zip(frame.unknown(false))
        .map(|(start, unknown)| {
            unknown || frame.kept.detail_from.is_some_and(|detailed| previous(start.date()) < detailed)
        })
        .collect();
    let day = |rank: usize| frame.buckets.starts[rank].date();
    // Au dernier pas, s'il est entamé, elles peuvent encore revenir.
    let whole = unknown.len() - usize::from(cut(frame));
    let bounds = unknown.iter().position(|unknown| !unknown).map(|first| {
        let last = unknown[..whole].iter().rposition(|unknown| !unknown);
        (day(first), last.map_or(previous(day(first)), day))
    });
    (unknown, bounds)
}

/// Vrai si le dernier pas est entamé.
fn cut(frame: &Frame<'_>) -> bool {
    frame.buckets.incomplete.last().is_some_and(|rank| rank + 1 == frame.buckets.starts.len())
}

/// Lectures d'un cycle de vie, à écrire après `WITH` : `stages (who, at, stage)`. La lecture remonte un pas avant
/// `frame`, sans quoi personne ne serait fidèle au premier.
fn stages(
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
    first: NaiveDate,
    last: NaiveDate,
) -> Result<(Sql, String), AppError> {
    let interval = frame.buckets.interval;
    let early = interval.start_day(frame.range.from - Duration::days(1));
    let start = day_start(early, scope.tz).ok_or_else(|| AppError::bad("Date invalide."))?;
    let mut scan = Scan::new(scope, frame, &DayRange { from: early, start, ..frame.range }, series, goal)?;
    scan.visits.push("s.identified".into());
    let (step, source) = (scan.step(), scan.source());
    let (project, first, last) = (scan.sql.bind(scope.id), scan.sql.bind(first), scan.sql.bind(last));
    let unit = interval.name();
    let next = format!("(at + interval '1 {unit}')::date");
    let files = files(series.group.as_ref());
    let tz = scan.sql.bind(scope.tz.name().to_string());
    // `first_seen` vient des seuls événements reconnus : une visite commencée anonyme à 23 h 50 et reconnue après minuit
    // est active la veille de ce jour. D'où `>=` : personne n'est actif avant son premier jour autrement. `first_day` ne
    // suit pas le site qui change de fuseau.
    let with = format!(
        "active AS (SELECT DISTINCT s.actor_id AS who, ({step})::date AS at FROM {source}),
         seen AS (SELECT a.who, a.at, date_trunc('{unit}', b.first_seen AT TIME ZONE {tz}::text)::date AS born,
                         LAG(a.at) OVER w AS earlier, LEAD(a.at) OVER w AS later
                    FROM active a LEFT JOIN {files} b ON b.project_id = {project} AND b.id = a.who
                  WINDOW w AS (PARTITION BY a.who ORDER BY a.at)),
         stages AS (SELECT who, at, CASE WHEN earlier = (at - interval '1 {unit}')::date THEN 'returning'
                                         WHEN earlier IS NULL AND born >= at THEN 'new' ELSE 'back' END AS stage
                      FROM seen WHERE at >= {first}::date
                    UNION ALL
                    SELECT who, {next}, 'gone' FROM seen
                     WHERE later IS DISTINCT FROM {next} AND {next} BETWEEN {first}::date AND {last}::date)"
    );
    Ok((scan.sql, with))
}

/// Cycle de vie des personnes reconnues. `frame` commence au début d'un pas.
pub async fn lifecycle(
    client: &impl GenericClient,
    scope: &QueryContext,
    frame: &Frame<'_>,
    series: &Series,
    goal: Option<&Goal>,
) -> Result<Stages, AppError> {
    let (unknown, bounds) = lived(frame);
    let blank: Vec<Option<f64>> = unknown.iter().map(|unknown| (!unknown).then_some(0.0)).collect();
    let mut lines: BTreeMap<&str, Line> = ["new", "returning", "back", "gone"]
        .into_iter()
        .map(|stage| (stage, Line { values: blank.clone(), since: frame.since(false), ..Line::default() }))
        .collect();
    if let Some(last) = lines.get_mut("gone").and_then(|gone| gone.values.last_mut()).filter(|_| cut(frame)) {
        *last = None;
    }
    let known = |line: &Line| line.values.iter().position(Option::is_some);
    if let Some((first, last)) = bounds {
        let (mut sql, with) = stages(scope, frame, series, goal, first, last)?;
        sql.text = format!(
            "WITH {with} SELECT at::timestamp, stage, COUNT(DISTINCT who) FROM stages
              GROUP BY GROUPING SETS ((at, stage), (stage))"
        );
        lines.values_mut().for_each(|line| line.total = known(line).map(|_| 0.0));
        for row in client.query(&sql.text, &sql.refs()).await? {
            let (at, stage, people): (Option<NaiveDateTime>, String, i64) = (row.get(0), row.get(1), row.get(2));
            let Some(line) = lines.get_mut(stage.as_str()) else { continue };
            match at.map(|at| frame.buckets.rank(at)) {
                None => line.total = Some(people as f64),
                Some(Some(rank)) if !unknown[rank] => line.values[rank] = Some(people as f64),
                Some(_) => {}
            }
        }
    }
    let mut line = |stage: &str| lines.remove(stage).unwrap_or_default();
    Ok(Stages { new: line("new"), returning: line("returning"), back: line("back"), gone: line("gone") })
}

#[cfg(test)]
mod tests {
    use chrono_tz::Europe::Paris;
    use serde_json::json;

    use super::*;
    use crate::analysis::interval::Interval;
    use crate::store::ProjectScope;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn frame<'a>(from: &str, to: &str, interval: Interval, filters: &'a Filters, conditions: &'a Where) -> Frame<'a> {
        let (from, to) = (day(from), day(to));
        Frame {
            range: DayRange::new(from, to, Paris).unwrap(),
            buckets: Buckets::new(interval, from, to, Paris, "2027-06-01T10:00:00Z".parse().unwrap()),
            filters,
            extra: &[],
            conditions,
            by: &[],
            limit: 10,
            cuts: None,
            kept: Kept { measured_from: Some(day("2020-01-01")), detail_from: None },
            kinds: &[],
        }
    }

    fn series(value: serde_json::Value) -> Series {
        serde_json::from_value(value).unwrap()
    }

    fn context(exempt: bool) -> QueryContext {
        QueryContext::new(ProjectScope { id: 1, tz: Paris }, exempt)
    }

    /// Texte de la lecture d'une série, avec ces conditions communes.
    fn source(series_value: serde_json::Value, conditions: serde_json::Value) -> String {
        let (filters, conditions) = (Filters::default(), serde_json::from_value::<Where>(conditions).unwrap());
        let frame = frame("2026-12-01", "2026-12-07", Interval::Day, &filters, &conditions);
        let scope = context(false);
        let mut scan = Scan::new(&scope, &frame, &frame.range, &series(series_value), None).unwrap();
        scan.source()
    }

    #[test]
    fn a_whole_site_series_reads_visits_only() {
        let none = json!({});
        assert!(source(json!({}), none.clone()).starts_with("sessions s WHERE"));
        assert!(source(json!({"events": ["$pageview"]}), none.clone()).contains("s.pageviews > 0"));
        let device = json!({"filters": [{"on": "session", "key": "device", "op": "is", "values": ["2"]}]});
        assert!(source(device, none.clone()).starts_with("sessions s WHERE"));
        for events in [
            json!({"events": ["Commande"]}),
            json!({"events": ["$pageview", "Commande"]}),
            json!({"page": "/a"}),
            json!({"filters": [{"on": "event", "key": "plan", "op": "set"}]}),
        ] {
            assert!(source(events.clone(), none.clone()).starts_with("(SELECT e.session_id"), "{events}");
        }
    }

    /// Une condition se vérifie au plus tôt ; celle qui réunit un événement et sa visite, après la jointure.
    #[test]
    fn conditions_run_as_early_as_they_can() {
        let event = json!({"on": "event", "key": "plan", "op": "is", "values": ["pro"]});
        let visit = json!({"on": "session", "key": "device", "op": "is", "values": ["2"]});
        let sale = json!({"events": ["Commande"]});
        let all = source(sale.clone(), json!({"groups": [{"filters": [event, visit]}]}));
        let (inner, outer) = all.split_once("OFFSET 0").unwrap();
        assert!(inner.contains("e.props->>") && !inner.contains("e.x0") && outer.contains("s.device"), "{all}");
        let any = source(sale, json!({"groups": [{"match": "any", "filters": [event, visit]}]}));
        let (inner, outer) = any.split_once("OFFSET 0").unwrap();
        assert!(inner.contains("AS x0") && outer.contains("e.x0 = ANY") && outer.contains(" OR "), "{any}");
        assert!(!outer.contains("e.props"), "les propriétés ne passent pas la jointure : {any}");
    }

    #[test]
    fn nothing_from_a_definition_is_written_in_the_text() {
        let hostile = "x'); DROP TABLE events; --";
        let text = source(
            json!({"events": [hostile], "filters": [{"on": "event", "key": hostile, "op": "contains", "values": [hostile]},
                                                    {"on": "person", "key": hostile, "op": "matches", "values": ["a.b"]}]}),
            json!({"groups": [{"filters": [{"on": "page", "key": "title", "op": "ends_with", "values": [hostile]}]}]}),
        );
        assert!(!text.contains("DROP"), "{text}");
    }

    #[test]
    fn unknown_steps_have_no_value() {
        let (filters, conditions) = (Filters::default(), Where::default());
        let mut frame = frame("2026-11-29", "2026-12-04", Interval::Day, &filters, &conditions);
        frame.kept = Kept { measured_from: Some(day("2026-12-01")), detail_from: Some(day("2026-12-03")) };
        let zero = Some(0.0);
        assert_eq!(frame.blank(Math::Total, true).values, [None, None, zero, zero, zero, zero], "avant la mesure");
        assert_eq!(frame.blank(Math::Total, false).values, [None, None, None, None, zero, zero], "détail effacé");
        let since = |frame: &Frame<'_>, archives| frame.blank(Math::Total, archives).since;
        assert_eq!([true, false].map(|a| since(&frame, a)), [Some(day("2026-12-01")), Some(day("2026-12-03"))]);
        assert_eq!(frame.blank(Math::Avg, false).values, [None; 6], "une moyenne n'existe pas sans événement");
        frame.kept.detail_from = Some(day("2026-12-05"));
        assert_eq!(frame.blank(Math::Total, true).total, zero, "les archives répondent encore");
        assert_eq!(frame.blank(Math::Total, false).total, None, "plus un jour de détail : on ne sait pas");
        frame.kept = Kept::default();
        let blank = frame.blank(Math::Total, true);
        assert_eq!((blank.values, blank.total), (vec![None; 6], None), "site qui n'a encore rien reçu");
    }

    /// Le premier jour mesuré garde ses heures ; celles d'une journée archivée ne sont plus connues.
    #[test]
    fn unknown_hours_have_no_value() {
        let (filters, conditions) = (Filters::default(), Where::default());
        let known = |kept: Kept, archives: bool| {
            let frame = Frame { kept, ..frame("2026-12-01", "2026-12-02", Interval::Hour, &filters, &conditions) };
            let values = frame.blank(Math::Total, archives).values;
            [0..24, 24..48].map(|hours| values[hours].iter().flatten().count())
        };
        let kept = |measured: &str, detailed: Option<&str>| Kept {
            measured_from: Some(day(measured)),
            detail_from: detailed.map(day),
        };
        assert_eq!(known(kept("2026-12-01", None), true), [24, 24]);
        assert_eq!(known(kept("2026-12-02", None), true), [0, 24], "la mesure commence le 2");
        assert_eq!([true, false].map(|a| known(kept("2026-11-01", Some("2026-12-02")), a)), [[0, 24]; 2]);
    }

    /// Une semaine que la période entame se lit à partir d'elle : ses jours demandés sont tous là.
    #[test]
    fn a_step_is_known_from_its_first_day_read() {
        let (filters, conditions) = (Filters::default(), Where::default());
        let mut weeks = frame("2026-12-02", "2026-12-15", Interval::Week, &filters, &conditions);
        weeks.kept.detail_from = Some(day("2026-12-02"));
        assert_eq!(weeks.blank(Math::Total, false).values, [Some(0.0); 3]);
        weeks.kept.detail_from = Some(day("2026-12-03"));
        assert_eq!(weeks.blank(Math::Total, false).values, [None, Some(0.0), Some(0.0)]);
    }

    /// Un jour sans mouvement garde le nombre de la veille ; une semaine vaut son dernier jour.
    #[test]
    fn actives_are_carried_forward() {
        let (filters, conditions) = (Filters::default(), Where::default());
        let changes: BTreeMap<NaiveDate, f64> =
            [("2026-12-10", 2.0), ("2026-12-11", 2.0), ("2026-12-16", 3.0)].map(|(at, n)| (day(at), n)).into();
        let mut days = frame("2026-12-10", "2026-12-16", Interval::Day, &filters, &conditions);
        let line = days.actives(&changes, 7);
        assert_eq!(line.values, [2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 3.0].map(Some));
        assert_eq!(line.total, Some(3.0));
        let weeks = frame("2026-12-10", "2026-12-16", Interval::Week, &filters, &conditions);
        assert_eq!(weeks.actives(&changes, 7).values, [2.0, 3.0].map(Some), "dimanche 13, puis mercredi 16");
        assert_eq!(line.since, Some(day("2026-12-10")), "la dernière fenêtre est mesurée en entier");
        days.kept.measured_from = Some(day("2026-12-12"));
        let young = days.actives(&changes, 7);
        assert_eq!((young.total, young.since), (Some(3.0), None), "un total qui ne se compare pas");
        days.kept.measured_from = Some(day("2026-01-01"));
        days.kept.detail_from = Some(day("2026-12-05"));
        assert_eq!(days.actives(&changes, 7).values[0], None, "la fenêtre commence le 4, effacé");
        assert_eq!(days.actives(&changes, 7).values[1], Some(2.0));
    }

    #[test]
    fn only_site_totals_stay_exact_without_a_banner() {
        let scope = context(true);
        let show =
            |value: serde_json::Value, count: f64, crowd| Count { value: count, crowd }.shown(&scope, &series(value));
        assert_eq!(show(json!({"math": "sessions"}), 3.0, 3), 3.0);
        assert_eq!(show(json!({"math": "visitors"}), 3.0, 3), 3.0);
        assert_eq!(show(json!({"events": ["$pageview"]}), 7.0, 3), 7.0);
        assert_eq!(show(json!({}), 74.0, 40), 74.0, "les pages vues ; le reste vient de la liste");
        assert_eq!(show(json!({"events": ["$pageview"], "math": "sessions"}), 7.0, 6), 10.0);
        for one in [json!({"events": ["Envoi"]}), json!({"page": "/contact"}), json!({"goal": 1})] {
            assert_eq!((show(one.clone(), 14.0, 5), show(one, 14.0, 4)), (10.0, 0.0));
        }
        let plain = Count { value: 3.0, ..Count::default() };
        assert_eq!(plain.shown(&context(false), &series(json!({"page": "/a"}))), 3.0);
    }

    #[test]
    fn what_a_site_without_a_banner_answers() {
        let check = |value: serde_json::Value, exempt| {
            let query: insight::Query = serde_json::from_value(value).unwrap();
            open(&context(exempt), &query.checked().unwrap(), &[]).is_ok()
        };
        let with = |extra: serde_json::Value| {
            let mut query = json!({"kind": "trends", "series": [{"page": "/a"}, {"math": "sessions"}]});
            query.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            query
        };
        assert!(check(with(json!({"formulas": [{"expr": "A/B*100"}], "compare": "previous"})), true));
        for closed in [
            with(json!({"breakdown": {"by": [{"on": "session", "key": "device"}]}})),
            with(json!({"where": {"groups": [{"filters": [{"on": "page", "key": "path", "op": "set"}]}]}})),
            with(json!({"series": [{"math": "per_visitor"}]})),
            with(json!({"series": [{"math": "active_7d"}]})),
            with(json!({"series": [{"events": ["$pageview", "Demande de devis"]}]})),
            json!({"kind": "stickiness", "series": [{}]}),
            json!({"kind": "lifecycle", "series": [{}]}),
        ] {
            assert!(!check(closed.clone(), true) && check(closed.clone(), false), "{closed}");
        }
    }
}
