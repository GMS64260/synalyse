//! Calcul d'une analyse, de sa définition à sa réponse.
//!
//! [`Plan`] résout tout ce dont la réponse dépend (jours, pas, période comparée, règle des objectifs) : son
//! empreinte sert de clé aux réponses gardées. [`Plan::compute`] interroge la base et rend une [`Answer`]. L'API
//! passe par ici ; les tableaux de bord et les alertes le feront aussi, pour qu'un même calcul ait une seule
//! réponse.

use std::collections::HashSet;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Serialize;
use tokio_postgres::GenericClient;
use utoipa::ToSchema;

use crate::analysis::formula::Formula;
use crate::analysis::insight::{self, Condition, Query, What, letters};
use crate::analysis::interval::{Buckets, Interval};
use crate::analysis::period::{self, Period, Span};
use crate::error::AppError;
use crate::exempt;
use crate::report;
use crate::store::pg::goals::{self, Goal};
use crate::store::pg::trends::{self, Drawn, Frame, Kept, Line};
use crate::store::{DayRange, Filters, QueryContext, day_start};

/// Valeurs d'une réponse au plus, période comparée comprise : environ 400 Kio.
const MAX_POINTS: usize = 40_000;

/// Analyse prête à calculer.
pub struct Plan {
    scope: QueryContext,
    query: Query,
    /// Objectif de chaque série, tel qu'il est au moment de la demande.
    goals: Vec<Option<Goal>>,
    filters: Filters,
    extra: Vec<Condition>,
    interval: Interval,
    span: Span,
    reference: Option<Span>,
    /// Instant jusqu'où elle compte.
    now: DateTime<Utc>,
    /// Instant de la demande.
    asked: DateTime<Utc>,
}

/// Ce que la lecture change à la définition, sans y toucher.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    /// À la place de celle de la définition. Le pas redevient alors au choix du serveur : celui d'une année n'irait
    /// pas à une semaine.
    pub period: Option<Period>,
    pub interval: Option<Interval>,
    /// Filtres de l'audience.
    pub filters: Filters,
    /// Conditions en plus, toutes exigées. Elles restent à part : ajoutées aux groupes d'une définition qui se
    /// contente d'un seul, elles l'élargiraient.
    pub extra: Vec<Condition>,
    /// Ne compte que des journées finies : la veille est le dernier jour. Une journée en cours, relue sans cesse,
    /// montrerait chaque visite qui arrive.
    pub finished: bool,
}

/// Réponse d'une analyse.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Answer {
    /// `trends`, `stickiness` ou `lifecycle`.
    kind: &'static str,
    /// Premier et dernier jour lus, dans le fuseau du site.
    from: NaiveDate,
    to: NaiveDate,
    /// Pas retenu : celui de la définition, ou celui que le serveur a choisi.
    interval: Interval,
    /// Début de chaque pas : `2026-12-01`, ou `2026-12-01T13:00` au pas de l'heure. Pour l'assiduité, le nombre
    /// de pas : `1`, `2`, `3`…
    axis: Vec<String>,
    /// Rangs des pas entamés : coupés par la période, par le début de la mesure, ou en cours.
    incomplete: Vec<usize>,
    /// Période à laquelle celle-ci se compare.
    compared: Option<Compared>,
    /// Une courbe par série, puis par formule, et par valeur de la répartition.
    lines: Vec<AnswerLine>,
    /// Événements laissés de côté : leur propriété à calculer est donnée, mais n'est pas un nombre.
    unread: Vec<Unread>,
    /// Site mesuré sans bandeau : hors totaux du site, les nombres sont à la dizaine la plus proche, et nuls sous
    /// cinq visiteurs.
    rounded: bool,
    /// Premier jour mesuré ; null si le site n'a encore rien reçu.
    measured_from: Option<NaiveDate>,
    /// Premier jour dont le détail existe encore ; null si rien n'est archivé. Avant lui, seuls les totaux du site
    /// se lisent.
    detail_from: Option<NaiveDate>,
    computed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Compared {
    from: NaiveDate,
    to: NaiveDate,
    /// Ses pas répondent un à un à ceux de la période. Un mois peut en avoir un de plus ou de moins.
    axis: Vec<String>,
    /// Instant où elle s'arrête quand la période court encore : une matinée se compare à une matinée. Null si
    /// elle est lue entière.
    until: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AnswerLine {
    /// Lettre de la série, `F1` à `F9` d'une formule, ou étape du cycle de vie : `new`, `returning`, `back`, `gone`.
    id: String,
    /// Valeur de chaque critère de la répartition ; vide sans répartition. Un critère non renseigné vaut `""`.
    labels: Vec<String>,
    /// Tout ce qui n'est pas dans les valeurs montrées.
    rest: bool,
    /// Ses valeurs s'additionnent, d'un pas ou d'une courbe à l'autre : un cumul, un empilement ou des parts ont
    /// un sens.
    adds: bool,
    /// Des visiteurs y sont additionnés d'un jour à l'autre : un majorant.
    estimated: bool,
    /// Une valeur par pas ; null quand elle n'existe pas (moyenne sans événement, détail effacé, avant la mesure).
    values: Vec<Option<f64>>,
    /// Valeur sur toute la période, calculée à part : des visiteurs ne s'additionnent pas. Null si rien n'est
    /// connu, ou si les séries d'une formule ne connaissent pas les mêmes jours.
    total: Option<f64>,
    previous: Option<Previous>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Previous {
    values: Vec<Option<f64>>,
    /// Null si la période comparée n'est pas entièrement connue : l'écart serait faux.
    total: Option<f64>,
    /// Des visiteurs y sont additionnés d'un jour à l'autre : un majorant.
    estimated: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Unread {
    /// Lettre de la série.
    id: String,
    events: i64,
}

/// Réponse d'une analyse à qui suit un lien de partage. Ses champs sont cités un par un : ce qui s'ajoute à
/// [`Answer`] ne sort pas sans qu'on en décide ici.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SharedAnswer {
    kind: &'static str,
    from: NaiveDate,
    to: NaiveDate,
    interval: Interval,
    axis: Vec<String>,
    incomplete: Vec<usize>,
    compared: Option<Compared>,
    lines: Vec<AnswerLine>,
    rounded: bool,
    measured_from: Option<NaiveDate>,
    detail_from: Option<NaiveDate>,
    computed_at: DateTime<Utc>,
}

impl From<Answer> for SharedAnswer {
    fn from(answer: Answer) -> Self {
        let Answer {
            kind,
            from,
            to,
            interval,
            axis,
            incomplete,
            compared,
            lines,
            unread: _,
            rounded,
            measured_from,
            detail_from,
            computed_at,
        } = answer;
        Self {
            kind,
            from,
            to,
            interval,
            axis,
            incomplete,
            compared,
            lines,
            rounded,
            measured_from,
            detail_from,
            computed_at,
        }
    }
}

impl Plan {
    pub async fn new(
        client: &impl GenericClient,
        scope: QueryContext,
        query: Query,
        settings: Settings,
        now: DateTime<Utc>,
    ) -> Result<Self, AppError> {
        let Settings { period, interval, filters, extra, finished } = settings;
        trends::open(&scope, &query, &extra)?;
        insight::patterns_fit(query.conditions().chain(&extra)).map_err(AppError::BadRequest)?;
        let mut goals = Vec::with_capacity(query.series().len());
        for series in query.series() {
            goals.push(match series.what() {
                What::Goal(id) => {
                    let name =
                        if query.series().len() > 1 { format!("Série {} : ", series.id) } else { String::new() };
                    Some(goal(client, &scope, &name, id).await?)
                }
                _ => None,
            });
        }
        let asked = interval.or(query.interval().filter(|_| period.is_none()));
        let period = period.unwrap_or(query.period());
        let today = now.with_timezone(&scope.tz).date_naive();
        let span = if finished { period.finished(today) } else { period.span(today) };
        let whole_days =
            scope.exempt || query.kind() != "trends" || query.series().iter().any(|s| s.math.window().is_some());
        let interval = period::interval(asked, span, whole_days);
        // Aucune de ses journées n'est finie : rien ne se lit, pas même ce qui la précède et qui serait aujourd'hui.
        let early = finished && span.from >= today;
        let reference = query.compare().filter(|_| !early).map(|compare| period.reference(span, interval, compare));
        let until = if finished {
            let day = if early { interval.start_day(span.from) } else { today };
            let start = day_start(day, scope.tz).ok_or_else(|| AppError::bad("Date invalide."))?;
            if early { start - Duration::seconds(1) } else { start }
        } else {
            now
        };
        let plan = Self { scope, query, goals, filters, extra, interval, span, reference, now: until, asked: now };
        plan.bounded()?;
        Ok(plan)
    }

    /// Refuse d'avance une réponse que personne ne pourrait lire.
    fn bounded(&self) -> Result<(), AppError> {
        let (by, limit) = self.query.split();
        let lines = (self.query.series().len() + self.query.formulas().len())
            * if by.is_empty() { 1 } else { limit as usize + 1 };
        let steps = self.buckets(self.span).starts.len() * if self.reference.is_some() { 2 } else { 1 };
        if lines * steps > MAX_POINTS {
            return Err(AppError::TooHeavy(
                "Trop de points à calculer : passez à la semaine ou au mois, ou montrez moins de valeurs.".into(),
            ));
        }
        Ok(())
    }

    fn buckets(&self, span: Span) -> Buckets {
        Buckets::new(self.interval, span.from, span.to, self.scope.tz, self.now)
    }

    fn range(&self, span: Span) -> Result<DayRange, AppError> {
        DayRange::new(span.from, span.to, self.scope.tz).ok_or_else(|| AppError::bad("Date invalide."))
    }

    /// Premier et dernier jour lus.
    pub fn span(&self) -> Span {
        self.span
    }

    /// Vrai si la période est finie : la réponse ne changera plus guère.
    pub fn settled(&self) -> bool {
        self.range(self.span).is_ok_and(|range| self.now >= range.end)
    }

    /// Empreinte de tout ce dont la réponse dépend, hors instant du calcul.
    pub fn key(&self) -> report::Key {
        report::key(&(
            (self.scope.id, self.scope.tz.name(), self.scope.exempt),
            (self.span, self.reference, self.interval),
            (&self.query, &self.goals, format!("{:?}", self.filters), &self.extra),
        ))
    }

    fn frame(&self, range: DayRange, buckets: Buckets, kept: Kept) -> Frame<'_> {
        let (by, limit) = self.query.split();
        let (filters, extra, conditions) = (&self.filters, &self.extra[..], self.query.common());
        Frame { range, buckets, filters, extra, conditions, by, limit, kept }
    }

    pub async fn compute(&self, client: &impl GenericClient) -> Result<Answer, AppError> {
        let kept = trends::kept(client, &self.scope).await?;
        match self.query {
            Query::Trends(_) => self.trends(client, kept).await,
            Query::Stickiness(_) => self.stickiness(client, kept).await,
            Query::Lifecycle(_) => self.lifecycle(client, kept).await,
        }
    }

    /// Réponse sans courbe, à compléter.
    fn answer(&self, frame: &Frame<'_>) -> Answer {
        let mut incomplete = frame.buckets.incomplete.clone();
        // Le pas où la mesure a commencé n'en compte qu'une partie.
        if let Some(first) = frame.kept.measured_from {
            let started = frame.buckets.interval.start(first.and_time(chrono::NaiveTime::MIN));
            if let Some(rank) = frame.buckets.rank(started).filter(|_| started.date() < first)
                && !incomplete.contains(&rank)
            {
                incomplete.push(rank);
                incomplete.sort_unstable();
            }
        }
        Answer {
            kind: self.query.kind(),
            from: frame.range.from,
            to: frame.range.to,
            interval: self.interval,
            axis: frame.buckets.labels(),
            incomplete,
            compared: None,
            lines: Vec::new(),
            unread: Vec::new(),
            rounded: self.scope.exempt,
            measured_from: frame.kept.measured_from,
            detail_from: frame.kept.detail_from,
            computed_at: self.asked,
        }
    }

    /// Toutes les séries sur les jours de `frame`. `labels` : les valeurs de la répartition déjà choisies.
    async fn draw(
        &self,
        client: &impl GenericClient,
        frame: &Frame<'_>,
        labels: Option<&[Vec<String>]>,
    ) -> Result<Vec<Drawn>, AppError> {
        // La première série qui a des résultats choisit les valeurs montrées ; les autres les suivent, sans quoi un
        // taux comparerait deux ensembles différents.
        let mut chosen = labels.map(<[_]>::to_vec);
        let mut all = Vec::with_capacity(self.goals.len());
        for (series, goal) in self.query.series().iter().zip(&self.goals) {
            let drawn = trends::lines(client, &self.scope, frame, series, goal.as_ref(), chosen.as_deref()).await?;
            if chosen.is_none() && !drawn.labels.is_empty() {
                chosen = Some(drawn.labels.clone());
            }
            all.push(drawn);
        }
        let labels = chosen.unwrap_or_default();
        let rest = all.iter().any(|drawn| drawn.rest.is_some());
        for drawn in &mut all {
            if drawn.lines.len() < labels.len() {
                drawn.lines.resize(labels.len(), drawn.blank.clone());
            }
            if rest && drawn.rest.is_none() {
                drawn.rest = Some(drawn.blank.clone());
            }
            drawn.labels.clone_from(&labels);
        }
        Ok(all)
    }

    async fn trends(&self, client: &impl GenericClient, kept: Kept) -> Result<Answer, AppError> {
        let range = self.range(self.span)?;
        let frame = self.frame(range, self.buckets(self.span), kept);
        let current = self.draw(client, &frame, None).await?;
        let mut answer = self.answer(&frame);
        let mut before = None;
        let mut reach = Reach::default();
        if let Some(span) = self.reference {
            let whole = self.range(span)?;
            let cut = period::cut(whole, &range, self.scope.tz, self.now, self.scope.exempt)
                .ok_or_else(|| AppError::bad("Date invalide."))?;
            let frame = self.frame(cut, self.buckets(span), kept);
            let labels = current.first().map(|drawn| drawn.labels.as_slice());
            before = Some(self.draw(client, &frame, labels).await?);
            let until = (cut.end < whole.end).then_some(cut.end);
            reach.from = Some(span.from);
            if let Some(until) = until {
                let until = until.with_timezone(&self.scope.tz).naive_local();
                reach.steps = frame.buckets.starts.partition_point(|start| *start <= until);
                // Une journée archivée ne se coupe pas : la compter entière face à une matinée serait faux.
                if kept.detail_from.is_some_and(|detailed| span.to < detailed) {
                    reach = Reach { steps: reach.steps.saturating_sub(1), from: None };
                }
            }
            let axis = frame.buckets.labels();
            answer.compared = Some(Compared { from: span.from, to: span.to, axis, until });
        }
        let Some(first) = current.first() else { return Ok(answer) };
        // Les courbes, dans l'ordre des valeurs montrées ; `None` : le reste.
        let mut ranks: Vec<Option<usize>> = (0..first.labels.len()).map(Some).collect();
        if first.rest.is_some() || before.iter().flatten().any(|drawn| drawn.rest.is_some()) {
            ranks.push(None);
        }
        let labels = |rank: Option<usize>| rank.map(|rank| first.labels[rank].clone()).unwrap_or_default();
        let by = self.query.split().0;
        for (at, series) in self.query.series().iter().enumerate() {
            for rank in &ranks {
                let line = pick(&current[at], *rank).clone();
                let previous = before.as_ref().map(|all| reach.previous(pick(&all[at], *rank)));
                answer.lines.push(AnswerLine {
                    id: series.id.clone(),
                    labels: labels(*rank),
                    rest: rank.is_none(),
                    adds: series.adds(by),
                    estimated: line.estimated,
                    values: line.values,
                    total: line.total,
                    previous,
                });
            }
            if current[at].unread > 0 {
                answer.unread.push(Unread { id: series.id.clone(), events: current[at].unread });
            }
        }
        // Une formule se calcule sur les nombres montrés : elle n'apprend rien de plus qu'eux.
        let known = letters(self.query.series());
        let drawn = answer.lines.clone();
        let since: Vec<Option<NaiveDate>> = current.iter().map(|one| pick(one, Some(0)).since).collect();
        for one in self.query.formulas() {
            let formula = Formula::parse(&one.expr, &known).map_err(AppError::BadRequest)?;
            let cited = formula.series();
            // Les visites d'une page dont le détail est effacé, divisées par celles de tout le site, dont les
            // archives gardent le total : le taux serait celui de deux périodes. Des actifs n'ont pas de premier
            // jour : leur total est celui du dernier.
            let spans = cited.iter().filter(|rank| self.query.series()[**rank].math.window().is_none());
            let same = spans.map(|rank| since[*rank]).collect::<HashSet<_>>().len() <= 1;
            for (place, rank) in ranks.iter().enumerate() {
                let lines: Vec<&AnswerLine> = drawn.iter().skip(place).step_by(ranks.len()).collect();
                let along = |values: &dyn Fn(&AnswerLine) -> Vec<Option<f64>>| -> Vec<Option<f64>> {
                    let columns: Vec<Vec<Option<f64>>> = lines.iter().map(|line| values(line)).collect();
                    let steps = columns.iter().map(Vec::len).max().unwrap_or_default();
                    (0..steps)
                        .map(|step| {
                            formula.eval(&columns.iter().map(|c| c.get(step).copied().flatten()).collect::<Vec<_>>())
                        })
                        .collect()
                };
                let first = |values: Vec<Option<f64>>| values.first().copied().flatten();
                let before = |line: &AnswerLine| line.previous.as_ref().map(|p| p.values.clone()).unwrap_or_default();
                answer.lines.push(AnswerLine {
                    id: one.id.clone(),
                    labels: labels(*rank),
                    rest: rank.is_none(),
                    adds: false,
                    estimated: cited.iter().any(|rank| lines[*rank].estimated),
                    values: along(&|line| line.values.clone()),
                    total: first(along(&|line| vec![line.total])).filter(|_| same),
                    previous: self.reference.map(|_| Previous {
                        values: along(&before),
                        total: first(along(&|line| vec![line.previous.as_ref().and_then(|p| p.total)])),
                        estimated: cited
                            .iter()
                            .any(|rank| lines[*rank].previous.as_ref().is_some_and(|previous| previous.estimated)),
                    }),
                });
            }
        }
        Ok(answer)
    }

    async fn stickiness(&self, client: &impl GenericClient, kept: Kept) -> Result<Answer, AppError> {
        let frame = self.frame(self.range(self.span)?, self.buckets(self.span), kept);
        let mut answer = self.answer(&frame);
        answer.axis = (1..=frame.buckets.starts.len()).map(|steps| steps.to_string()).collect();
        answer.incomplete = Vec::new();
        for (series, goal) in self.query.series().iter().zip(&self.goals) {
            let line = trends::stickiness(client, &self.scope, &frame, series, goal.as_ref()).await?;
            answer.lines.push(single(&series.id, line));
        }
        Ok(answer)
    }

    async fn lifecycle(&self, client: &impl GenericClient, kept: Kept) -> Result<Answer, AppError> {
        // Des pas entiers : une personne venue la veille d'une période qui commence un mercredi n'est pas partie.
        let span = Span { from: self.interval.start_day(self.span.from), ..self.span };
        let frame = self.frame(self.range(span)?, self.buckets(span), kept);
        let mut answer = self.answer(&frame);
        let goal = self.goals.first().and_then(Option::as_ref);
        for series in self.query.series() {
            let stages = trends::lifecycle(client, &self.scope, &frame, series, goal).await?;
            let named =
                [("new", stages.new), ("returning", stages.returning), ("back", stages.back), ("gone", stages.gone)];
            // On n'est nouveau qu'une fois ; on revient, on reste et on part à plusieurs pas.
            answer.lines.extend(named.map(|(id, line)| AnswerLine { adds: id == "new", ..single(id, line) }));
        }
        Ok(answer)
    }
}

/// Objectif d'une série. Une série dont l'objectif n'existe plus vaudrait zéro partout, comme si plus personne ne
/// le remplissait : elle est refusée. `series` : son nom, quand il y en a plusieurs.
async fn goal(client: &impl GenericClient, scope: &QueryContext, series: &str, id: i64) -> Result<Goal, AppError> {
    let goal = goals::find(client, scope.id, id)
        .await?
        .ok_or_else(|| AppError::bad(format!("{series}Objectif supprimé. Choisissez-en un autre.")))?;
    if scope.exempt && goal.kind == "page_prefix" {
        return Err(exempt::closed("un objectif qui vise un début de chemin n'y compte rien."));
    }
    Ok(goal)
}

fn pick(drawn: &Drawn, rank: Option<usize>) -> &Line {
    rank.map_or(drawn.rest.as_ref(), |rank| drawn.lines.get(rank)).unwrap_or(&drawn.blank)
}

/// Ce qui se compare d'une période d'avant.
#[derive(Clone, Copy)]
struct Reach {
    /// Pas qui ont commencé avant l'instant où elle s'arrête.
    steps: usize,
    /// Premier jour que son total doit connaître ; None s'il ne se compare pas.
    from: Option<NaiveDate>,
}

impl Default for Reach {
    fn default() -> Self {
        Self { steps: usize::MAX, from: None }
    }
}

impl Reach {
    fn previous(&self, line: &Line) -> Previous {
        let values = line.values.iter().enumerate().map(|(step, value)| value.filter(|_| step < self.steps)).collect();
        let total = line.total.filter(|_| self.from.is_some() && line.since == self.from);
        Previous { values, total, estimated: line.estimated }
    }
}

fn single(id: &str, line: Line) -> AnswerLine {
    AnswerLine {
        id: id.into(),
        labels: Vec::new(),
        rest: false,
        adds: true,
        estimated: false,
        values: line.values,
        total: line.total,
        previous: None,
    }
}
