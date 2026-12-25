//! Calcul d'une analyse, de sa définition à sa réponse.
//!
//! [`Plan`] résout tout ce dont la réponse dépend (jours, pas, période comparée, règle des objectifs) : son
//! empreinte sert de clé aux réponses gardées. [`Plan::compute`] interroge la base et rend une [`Answer`]. L'API
//! passe par ici ; les tableaux de bord et les alertes le feront aussi, pour qu'un même calcul ait une seule
//! réponse.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashSet};

use chrono::{DateTime, Datelike, Duration, NaiveDate, Timelike, Utc};
use serde::Serialize;
use tokio_postgres::GenericClient;
use utoipa::ToSchema;

use crate::analysis::bins::{self, Slice};
use crate::analysis::contrast::{Among, Contrast};
use crate::analysis::formula::Formula;
use crate::analysis::insight::{self, Condition, Math, Query, Shape, Trends, What, letters};
use crate::analysis::interval::{Buckets, Interval};
use crate::analysis::journey::{self, Halt, Outcome, Seek};
use crate::analysis::paths::{Paths, Side};
use crate::analysis::period::{self, Period, Span};
use crate::analysis::point::{Passage, Point};
use crate::analysis::retention::{self, Grid, Retention, Start, Table};
use crate::analysis::spread::Bin;
use crate::analysis::steps::{Across, Attribution, Funnel, FunnelChart, Order, Window};
use crate::analysis::walk::{self, Walk};
use crate::error::AppError;
use crate::exempt;
use crate::meta;
use crate::meta::groups::Kind;
use crate::report;
use crate::store::pg::behind::{self, Crowd, Who};
use crate::store::pg::cohorts::{self, Cohorts};
use crate::store::pg::contrasts;
use crate::store::pg::goals::{self, Goal};
use crate::store::pg::journeys::{self, Next, Reading};
use crate::store::pg::shapes::{self, Extent};
use crate::store::pg::trends::{self, Drawn, Frame, Kept, Line};
use crate::store::pg::walks;
use crate::store::{DayRange, Filters, QueryContext, day_start};

/// Valeurs d'une réponse au plus, période comparée comprise : environ 400 Kio.
const MAX_POINTS: usize = 40_000;
/// Suites gardées pour une seule personne d'un entonnoir, au plus : environ 15 Mio.
const MAX_PATHS: usize = 50_000;
/// Valeurs d'un entonnoir suivies du début à la fin d'une même suite, avant de garder celles à montrer.
const MOST_TRACKED: usize = 500;

/// Analyse prête à calculer.
pub struct Plan {
    scope: QueryContext,
    query: Query,
    /// Objectif de chaque série, puis de chaque exclusion, tel qu'il est au moment de la demande.
    goals: Vec<Option<Goal>>,
    /// Cohortes qu'elle lit, et l'édition de leurs personnes.
    cohorts: Vec<meta::cohorts::Content>,
    /// Types de groupes qu'elle cite, tels qu'ils sont au moment de la demande.
    kinds: Vec<Kind>,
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
    /// `trends`, `stickiness`, `lifecycle`, `funnel`, `retention` ou `paths`.
    kind: &'static str,
    /// Premier et dernier jour lus, dans le fuseau du site.
    from: NaiveDate,
    to: NaiveDate,
    /// Pas retenu : celui de la définition, ou celui que le serveur a choisi.
    interval: Interval,
    /// Début de chaque pas : `2026-12-01`, ou `2026-12-01T13:00` au pas de l'heure. Pour l'assiduité, le nombre
    /// de pas : `1`, `2`, `3`… Pour une rétention, le nombre de pas depuis le départ, `0` compris. Vide pour un parcours.
    axis: Vec<String>,
    /// Rangs des pas entamés : coupés par la période, par le début de la mesure, ou en cours.
    incomplete: Vec<usize>,
    /// Période à laquelle celle-ci se compare.
    compared: Option<Compared>,
    /// Une courbe par série, puis par formule, et par valeur de la répartition. Pour un entonnoir, son taux
    /// d'aboutissement (`rate`), en pour cent ; un pas n'en a pas sous cinq entrées. Pour une rétention, la part moyenne
    /// de ceux qui reviennent (`rate`), en pour cent ; `total` est celle du pas qui suit le départ. Vide pour un parcours.
    lines: Vec<AnswerLine>,
    /// Ce que compte un entonnoir ; null pour une autre analyse.
    funnel: Option<FunnelAnswer>,
    /// Ce que compte une rétention ; null pour une autre analyse.
    retention: Option<RetentionAnswer>,
    /// Ce que compte un parcours ; null pour une autre analyse.
    paths: Option<PathsAnswer>,
    /// L'activité d'une tendance à chaque heure de la semaine (`shape` : `hours`), sinon null. `lines` et `axis` sont vides.
    week: Option<WeekAnswer>,
    /// L'étendue des valeurs d'une tendance (`shape` : `box`), sinon null. `lines` donne leur moitié, la médiane.
    boxes: Option<BoxesAnswer>,
    /// Comment les valeurs d'une tendance se rangent (`shape` : `histogram`), sinon null. `lines` et `axis` sont vides.
    histogram: Option<HistogramAnswer>,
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
    /// Lettre de la série, `F1` à `F9` d'une formule, étape du cycle de vie (`new`, `returning`, `back`, `gone`), ou
    /// `rate` pour un entonnoir ou une rétention.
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

/// Ce que compte un entonnoir. Site mesuré sans bandeau : à la dizaine, et zéro sous cinq visiteurs.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FunnelAnswer {
    /// Lettre de chaque étape, dans l'ordre.
    steps: Vec<String>,
    /// L'ensemble d'abord, puis une ligne par valeur de la répartition et une pour le reste.
    lines: Vec<FunnelLine>,
    /// Durées entre les deux étapes choisies, par tranches. Vide pour un site mesuré sans bandeau.
    durations: Vec<Bin>,
    /// Anonymes qui ont fait la première étape, laissés de côté : seules les personnes reconnues se suivent d'une
    /// visite à l'autre. Null quand l'entonnoir compte des visites.
    unknown_visitors: Option<u64>,
    /// Sorties par une exclusion ; null sans exclusion.
    excluded: Option<u64>,
    /// Combien ne sont pas au bout, mais en ont encore le temps depuis leur dernière entrée ; null sans délai.
    running: Option<u64>,
    /// Combien tiennent leur valeur de chaque étape. Vide sans répartition.
    valued_at: Vec<u64>,
    /// D'autres valeurs existent, qui ne sont pas dans `lines`. Toujours faux quand une ligne réunit le reste.
    more_values: bool,
    #[serde(skip)]
    chart: FunnelChart,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FunnelLine {
    /// Valeur de chaque critère de la répartition ; vide pour l'ensemble et pour le reste.
    labels: Vec<String>,
    rest: bool,
    /// Combien ont franchi chaque étape. Sans ordre : combien en ont fait au moins une, deux, trois…
    reached: Vec<u64>,
    /// La même chose, parmi les entrées dont le délai est écoulé ; null sans délai.
    settled: Option<Vec<u64>>,
    /// Secondes depuis l'étape d'avant : une valeur de moins que les étapes. Null si personne ne l'a franchie.
    median: Vec<Option<f64>>,
    average: Vec<Option<f64>>,
    /// À chaque pas, combien entrent, et combien vont au bout de ce qu'ils y ont commencé. Une même personne peut
    /// entrer dans plusieurs pas.
    entered: Vec<Option<u64>>,
    converted: Vec<Option<u64>>,
    /// `reached` pendant la période comparée.
    previous: Option<Vec<u64>>,
}

impl FunnelAnswer {
    /// Ce qui en sort par un lien de partage : rien de ce qui ne porte que sur quelques visites.
    fn shared(mut self) -> Self {
        let few = |count: u64| count < exempt::MIN_COUNT.unsigned_abs();
        // Une moyenne tue se retrouverait par différence entre celle de l'ensemble et celles des autres valeurs.
        let hidden = |rank: usize, lines: &[FunnelLine]| {
            let mut values = lines.iter().filter(|line| !line.whole()).map(|line| line.reached[rank + 1]);
            values.any(|reached| reached > 0 && few(reached))
        };
        let hidden: Vec<bool> = (1..self.steps.len()).map(|rank| hidden(rank - 1, &self.lines)).collect();
        self.lines.retain(|line| line.whole() || !few(line.reached.first().copied().unwrap_or_default()));
        for line in &mut self.lines {
            for (rank, _) in line.reached.iter().skip(1).enumerate().filter(|(_, reached)| few(**reached)) {
                (line.median[rank], line.average[rank]) = (None, None);
            }
            if line.whole() {
                line.average
                    .iter_mut()
                    .zip(&hidden)
                    .filter(|(_, hidden)| **hidden)
                    .for_each(|(average, _)| *average = None);
            }
        }
        let durations = std::mem::take(&mut self.durations);
        if self.chart == FunnelChart::Durations {
            self.durations = gathered(durations, few);
        }
        self
    }

    /// Vrai si cette valeur est restée.
    fn shows(&self, line: &AnswerLine) -> bool {
        self.lines.iter().any(|one| one.labels == line.labels && one.rest == line.rest)
    }
}

/// Réunit chaque tranche trop petite à ses voisines, vides comprises : ses bornes diraient la durée de quelqu'un.
fn gathered(bins: Vec<Bin>, few: impl Fn(u64) -> bool) -> Vec<Bin> {
    let mut out: Vec<Bin> = Vec::new();
    let mut open: Option<Bin> = None;
    for bin in bins {
        let one = match open.take() {
            Some(before) => Bin { from: before.from, to: bin.to, count: before.count + bin.count },
            None => bin,
        };
        if few(one.count) { open = Some(one) } else { out.push(one) }
    }
    if let (Some(rest), Some(last)) = (open, out.last_mut()) {
        (last.to, last.count) = (rest.to, last.count + rest.count);
    }
    out
}

impl FunnelLine {
    fn whole(&self) -> bool {
        self.labels.is_empty() && !self.rest
    }
}

/// Ce que compte une rétention.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RetentionAnswer {
    /// Début du pas de chaque cohorte.
    cohorts: Vec<String>,
    /// Combien de cases de chaque cohorte sont finies, celle du départ comprise. Les suivantes sont en cours, ou
    /// `null` si leur pas n'a pas commencé. La moyenne ne compte que les cases finies.
    done: Vec<usize>,
    /// L'ensemble d'abord, puis une ligne par valeur de la répartition et une pour le reste.
    lines: Vec<RetentionLine>,
    /// Anonymes qui ont fait le départ, laissés de côté : seules les personnes reconnues se suivent d'une visite à
    /// l'autre.
    unknown_visitors: u64,
    #[serde(skip)]
    query: Retention,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RetentionLine {
    /// Valeur de chaque critère de la répartition ; vide pour l'ensemble et pour le reste.
    labels: Vec<String>,
    rest: bool,
    /// Combien de personnes compte chaque cohorte ; null si son détail est effacé, ou d'avant la mesure.
    sizes: Vec<Option<u64>>,
    /// Pour chaque cohorte, combien reviennent à chaque pas. Le premier est celui du départ : qui revient après lui,
    /// avant le pas suivant.
    returned: Vec<Vec<Option<u64>>>,
    /// Part moyenne de ceux qui reviennent à chaque pas, en pour cent, sur les cases finies ; null s'il n'y en a aucune.
    rates: Vec<Option<f64>>,
}

impl RetentionAnswer {
    /// Ce qui en sort par un lien de partage : aucune cohorte de moins de cinq personnes, ni ce qui la ferait retrouver.
    /// Les moyennes et l'ordre des valeurs se refont sans elles.
    fn shared(mut self) -> Self {
        let few = exempt::MIN_COUNT.unsigned_abs();
        for cohort in 0..self.cohorts.len() {
            let size = |line: &RetentionLine| line.sizes[cohort].unwrap_or_default();
            let (whole, values) = self.lines.split_at_mut(1);
            let (mut small, mut others): (Vec<_>, Vec<_>) =
                values.iter_mut().filter(|line| size(line) > 0).partition(|line| size(line) < few);
            // Une valeur tue se retrouverait en ôtant les autres de l'ensemble : une autre au moins se tait avec elle,
            // jusqu'à réunir assez de monde pour que plusieurs partages restent possibles. Leur nom les désigne :
            // choisies d'après leur effectif, elles le borneraient.
            others.sort_by(|a, b| (a.rest, &a.labels).cmp(&(b.rest, &b.labels)));
            let alone = small.len();
            while alone > 0
                && (small.len() == alone || small.iter().map(|line| size(line)).sum::<u64>() < few + small.len() as u64)
            {
                let Some(one) = others.pop() else { break };
                small.push(one);
            }
            // Autant de personnes que de valeurs tues : chacune en compte une, et l'ensemble le dirait.
            let single = small.len().max(1) as u64;
            small.extend(whole.iter_mut().filter(|line| (1..few).contains(&size(line)) || size(line) == single));
            for line in small {
                line.sizes[cohort] = None;
                line.returned[cohort].fill(None);
            }
        }
        // Une valeur dont rien ne se montre ne dit pas non plus son nom.
        let shown = |line: &RetentionLine| line.sizes.iter().flatten().any(|size| *size > 0);
        self.lines.retain(|line| line.labels.is_empty() && !line.rest || shown(line));
        // De la plus grande à la plus petite, d'après ce qui se lit : leur ordre d'avant comparerait ce qui se tait. Des
        // tranches gardent le leur, celui des nombres.
        if self.query.breakdown.as_ref().is_some_and(|breakdown| breakdown.bins.is_some()) {
            return self.rated();
        }
        self.lines[1..].sort_by_cached_key(|line| {
            (line.rest, Reverse(line.sizes.iter().flatten().sum::<u64>()), line.labels.clone())
        });
        self.rated()
    }

    /// Avec la moyenne de chaque ligne.
    fn rated(mut self) -> Self {
        for line in &mut self.lines {
            line.rates = retention::averages(&self.query, &line.sizes, &line.returned, &self.done);
        }
        self
    }

    /// Part moyenne de ceux qui reviennent : une courbe par valeur, ou une seule.
    fn rates(&self) -> Vec<AnswerLine> {
        let split = self.lines.len() > 1;
        let shown = self.lines.iter().filter(|line| !split || line.rest || !line.labels.is_empty());
        let rate = |line: &RetentionLine| AnswerLine {
            id: "rate".into(),
            labels: line.labels.clone(),
            rest: line.rest,
            adds: false,
            estimated: false,
            total: line.rates.get(1).copied().flatten(),
            values: line.rates.clone(),
            previous: None,
        };
        shown.map(rate).collect()
    }
}

/// Ce que compte un parcours. Site mesuré sans bandeau, ou lien de partage : à la dizaine, zéro sous cinq, et les pages
/// aussi peu vues sont réunies aux autres.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PathsAnswer {
    /// Visites de la période qui remplissent les conditions, avec ou sans page vue ; ce total reste exact, sauf dans un lien
    /// de partage : à la dizaine, et null pour moins de cinq. Null aussi quand le parcours suit un entonnoir.
    visits: Option<u64>,
    /// Parcours suivis : autant de visites, ou de personnes autour de l'étape d'un entonnoir qui en suit.
    followed: u64,
    /// Ce qui se voit ou se fait à chaque étape, dans l'ordre du temps.
    levels: Vec<Vec<walk::Node>>,
    /// Les passages d'une étape à la suivante, du plus au moins suivi.
    links: Vec<walk::Link>,
}

impl PathsAnswer {
    fn new(visits: Option<u64>, Walk { matched, levels, links }: Walk) -> Self {
        Self { visits, followed: matched, levels, links }
    }

    fn shared(self) -> Self {
        let Self { visits, followed, levels, links } = self;
        // Des conditions en font l'effectif d'un petit groupe. Zéro reste zéro : la page dit alors qu'il n'y a rien.
        let told = visits.map(|exact| (exact, exempt::rounded_u64(exact)));
        let visits = told.filter(|(exact, shown)| *exact == 0 || *shown > 0).map(|(_, shown)| shown);
        Self::new(visits, Walk { matched: followed, levels, links }.shared())
    }
}

/// Activité par heure de la semaine, à l'heure du site. Une visite y compte à l'heure où elle commence.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WeekAnswer {
    /// Lettre de la série.
    id: String,
    /// Du lundi au dimanche, vingt-quatre valeurs chacun ; null pour une heure que la période n'a pas connue.
    cells: Vec<Vec<Option<f64>>>,
    /// Combien de fois la période a vécu chacune de ces heures : cinq lundis et quatre mardis ne se comparent qu'en moyenne.
    lived: Vec<Vec<u32>>,
    /// Par jour, toutes heures réunies, puis par heure, tous jours réunis. Des visiteurs ne s'additionnent pas.
    days: Vec<Option<f64>>,
    hours: Vec<Option<f64>>,
    total: Option<f64>,
    /// Ses valeurs s'additionnent : une moyenne par jour a un sens.
    adds: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BoxesAnswer {
    /// Une par ligne de `lines`, dans le même ordre.
    lines: Vec<BoxLine>,
    /// Visiteurs anonymes laissés de côté, quand on compte par personne : seules les reconnues se suivent d'un jour à l'autre.
    unknown_visitors: Option<i64>,
    /// Vrai si un lien de partage tait une étendue de moins de cinq nombres : là, null ne veut pas dire « rien ».
    hushed: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BoxLine {
    labels: Vec<String>,
    rest: bool,
    /// Une par pas ; null s'il n'y a rien.
    steps: Vec<Option<BoxPlot>>,
    /// Sur toute la période, calculée à part.
    whole: Option<BoxPlot>,
}

/// L'étendue d'un ensemble de nombres.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BoxPlot {
    /// Le plus petit et le plus grand. Null dans un lien de partage : ce sont les nombres d'une seule personne.
    least: Option<f64>,
    most: Option<f64>,
    /// Un quart des nombres sont en dessous, puis la moitié, puis les trois quarts.
    low: f64,
    middle: f64,
    high: f64,
    /// Null dans un lien de partage : multipliée par `count`, elle rendrait les extrêmes, ou ce qu'un pas tait.
    average: Option<f64>,
    count: u64,
}

impl BoxPlot {
    fn new(one: &Extent) -> Self {
        let Extent { least, low, middle, high, most, average, count } = *one;
        Self { least: Some(least), most: Some(most), low, middle, high, average: Some(average), count }
    }

    /// Ce qui en sort par un lien de partage.
    fn shared(self) -> Option<Self> {
        let few = self.count < exempt::MIN_COUNT.unsigned_abs();
        (!few).then_some(Self { least: None, most: None, average: None, ..self })
    }
}

impl BoxesAnswer {
    fn shared(mut self) -> Self {
        for one in self.lines.iter_mut().flat_map(|line| line.steps.iter_mut().chain([&mut line.whole])) {
            let known = one.is_some();
            *one = one.take().and_then(BoxPlot::shared);
            self.hushed |= known && one.is_none();
        }
        for line in &mut self.lines {
            // La période moins les pas montrés rendrait ce qu'un autre tait, et souvent sa valeur exacte.
            let shown: u64 = line.steps.iter().flatten().map(|one| one.count).sum();
            let few = 1..exempt::MIN_COUNT.unsigned_abs();
            if line.whole.as_ref().is_some_and(|whole| few.contains(&whole.count.saturating_sub(shown))) {
                line.whole = None;
                self.hushed = true;
            }
        }
        // Une valeur trop rare ne dit pas non plus son nom.
        self.lines
            .retain(|line| line.labels.is_empty() || line.whole.is_some() || line.steps.iter().any(Option::is_some));
        self
    }

    /// La médiane de chaque ligne.
    fn medians(&self, id: &str) -> Vec<AnswerLine> {
        let middle = |one: &Option<BoxPlot>| one.as_ref().map(|one| one.middle);
        let line = |line: &BoxLine| AnswerLine {
            id: id.to_string(),
            labels: line.labels.clone(),
            rest: line.rest,
            adds: false,
            estimated: false,
            values: line.steps.iter().map(middle).collect(),
            total: middle(&line.whole),
            previous: None,
        };
        self.lines.iter().map(line).collect()
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HistogramAnswer {
    /// Lettre de la série.
    id: String,
    /// Tranches de même largeur. La première et la dernière peuvent réunir les nombres les plus rares.
    bins: Vec<Slice>,
    /// Vrai si tous les nombres sont entiers : la tranche de 5 à 10 se lit alors « 5 à 9 ».
    whole: bool,
    /// Combien de nombres : des événements, des personnes ou des visites.
    count: u64,
    /// Visiteurs anonymes laissés de côté, quand on compte par personne.
    unknown_visitors: Option<i64>,
}

impl HistogramAnswer {
    /// Ce qui en sort par un lien de partage : aucune tranche de moins de cinq, dont les bornes diraient le nombre de
    /// quelqu'un. Celles des bouts ne disent pas non plus jusqu'où elles vont, quand peu de monde y est.
    fn shared(mut self) -> Self {
        let few = exempt::MIN_COUNT.unsigned_abs();
        let [first, last] = [self.bins.first(), self.bins.last()].map(|one| one.is_some_and(|one| one.count < few));
        self.bins = bins::gathered(self.bins, few);
        if let Some(one) = self.bins.first_mut().filter(|_| first) {
            one.from = None;
        }
        if let Some(one) = self.bins.last_mut().filter(|_| last) {
            one.to = None;
        }
        self
    }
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
    /// Sans les valeurs, les durées et les tranches qui ne portent que sur moins de cinq visites ou personnes.
    funnel: Option<FunnelAnswer>,
    /// Sans les cohortes de moins de cinq personnes, dont l'effectif est alors null. Dans une répartition, d'autres
    /// valeurs peuvent l'être aussi, quel que soit leur effectif : une soustraction rendrait la petite.
    retention: Option<RetentionAnswer>,
    /// À la dizaine, sans les passages de moins de cinq visites ; les pages qu'aussi peu de visites voient sont réunies
    /// aux autres.
    paths: Option<PathsAnswer>,
    week: Option<WeekAnswer>,
    /// Sans le plus petit ni le plus grand nombre, et sans ce qui en réunit moins de cinq.
    boxes: Option<BoxesAnswer>,
    /// Ses tranches de moins de cinq sont réunies à leurs voisines.
    histogram: Option<HistogramAnswer>,
    /// Les nombres sont à la dizaine, et zéro veut dire moins de cinq : un parcours, ou un site mesuré sans bandeau.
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
            mut lines,
            funnel,
            retention,
            paths,
            week,
            boxes,
            histogram,
            unread: _,
            rounded,
            measured_from,
            detail_from,
            computed_at,
        } = answer;
        let funnel = funnel.map(FunnelAnswer::shared);
        if let Some(funnel) = &funnel {
            lines.retain(|line| funnel.shows(line));
        }
        let retention = retention.map(RetentionAnswer::shared);
        if let Some(retention) = &retention {
            lines = retention.rates();
        }
        let boxes = boxes.map(BoxesAnswer::shared);
        if let (Some(boxes), Some(line)) = (&boxes, lines.first()) {
            lines = boxes.medians(&line.id);
        }
        Self {
            kind,
            from,
            to,
            interval,
            axis,
            incomplete,
            compared,
            lines,
            funnel,
            retention,
            rounded: rounded || paths.is_some(),
            paths: paths.map(PathsAnswer::shared),
            week,
            boxes,
            histogram: histogram.map(HistogramAnswer::shared),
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
        for (rank, series) in query.counted().enumerate() {
            goals.push(match series.what() {
                What::Goal(id) => {
                    let name = match &query {
                        Query::Funnel(_) | Query::Paths(_) if rank < query.series().len() => {
                            format!("Étape {} : ", rank + 1)
                        }
                        Query::Funnel(_) | Query::Paths(_) => "Exclusion : ".into(),
                        Query::Retention(_) => if rank == 0 { "Départ : " } else { "Retour : " }.into(),
                        _ if query.series().len() > 1 => format!("Série {} : ", series.id),
                        _ => String::new(),
                    };
                    Some(goal(client, &scope, &name, id).await?)
                }
                _ => None,
            });
        }
        let wanted: BTreeSet<i64> =
            query.cohorts().into_iter().chain(extra.iter().filter_map(Condition::cohort)).collect();
        let wanted: Vec<i64> = wanted.into_iter().collect();
        let cohorts =
            if wanted.is_empty() { Vec::new() } else { meta::cohorts::contents(client, scope.id, &wanted).await? };
        // Un tableau peut montrer plusieurs sites : la cohorte de ses conditions n'est que de l'un d'eux.
        if cohorts.len() < wanted.len() {
            return Err(AppError::bad("Cette cohorte n'existe pas, ou plus, sur le site de cette analyse."));
        }
        let mut cited = query.group_kinds();
        cited.extend(extra.iter().filter_map(Condition::group_kind));
        let mut kinds = if cited.is_empty() { Vec::new() } else { meta::groups::kinds(client, scope.id).await? };
        kinds.retain(|kind| cited.contains(kind.key.as_str()));
        if let Some(gone) = cited.iter().find(|key| kinds.iter().all(|kind| kind.key != **key)) {
            return Err(AppError::bad(format!(
                "Le site n'a pas de groupe de type « {gone} ». Choisissez-en un autre."
            )));
        }
        let asked = interval.or(query.interval().filter(|_| period.is_none()));
        let period = period.unwrap_or(query.period());
        let today = now.with_timezone(&scope.tz).date_naive();
        let span = if finished { period.finished(today) } else { period.span(today) };
        let whole_days =
            scope.exempt || query.kind() != "trends" || query.series().iter().any(|s| s.math.window().is_some());
        let interval = match &query {
            Query::Funnel(_) | Query::Paths(_) => period::wide_interval(asked, span),
            // Le pas y est la question posée : une autre période ne le change pas.
            Query::Retention(one) => one.interval.unwrap_or(Interval::Week),
            _ => period::interval(asked, span, whole_days),
        };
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
        let now = (until, now);
        let plan = Self {
            scope,
            query,
            goals,
            cohorts,
            kinds,
            filters,
            extra,
            interval,
            span,
            reference,
            now: now.0,
            asked: now.1,
        };
        plan.bounded()?;
        Ok(plan)
    }

    /// Refuse d'avance une réponse que personne ne pourrait lire.
    fn bounded(&self) -> Result<(), AppError> {
        let (by, limit) = self.query.split();
        // Un entonnoir donne trois nombres par pas : qui entre, qui aboutit, et le taux.
        let drawn = match &self.query {
            Query::Funnel(_) => 3,
            Query::Retention(_) => 1,
            // Un parcours a sa propre borne : tant d'étapes, et tant de pages à chacune.
            Query::Paths(_) => 0,
            _ => self.query.series().len() + self.query.formulas().len(),
        };
        // Les valeurs et le reste ; une rétention y ajoute l'ensemble.
        let more = 1 + usize::from(matches!(self.query, Query::Retention(_)));
        let lines = drawn * if by.is_empty() { 1 } else { limit as usize + more };
        let values = match &self.query {
            Query::Funnel(funnel) if funnel.attribution == Attribution::Every => limit as usize + 2,
            _ => 1,
        };
        let width = match &self.query {
            Query::Retention(one) => one.columns() + 1,
            _ if self.reference.is_some() => 2,
            _ => 1,
        };
        let steps = self.buckets(self.span).starts.len() * width;
        if lines * steps > MAX_POINTS || self.suites() * values > MAX_PATHS {
            return Err(AppError::TooHeavy(
                "Trop de points à calculer : passez à la semaine ou au mois, raccourcissez la période ou montrez moins \
                 de valeurs."
                    .into(),
            ));
        }
        Ok(())
    }

    /// Suites qu'un entonnoir garde en même temps pour une seule personne et une seule valeur, au plus.
    fn suites(&self) -> usize {
        let Some(funnel) = self.query.funnel() else { return 0 };
        let days = match self.interval {
            Interval::Hour | Interval::Day => 1,
            Interval::Week => 7,
            Interval::Month => 28,
        };
        // Une personne peut entrer dans un nouveau pas alors que le délai des précédents court encore.
        let window = funnel.window.map_or(0, Window::millis) / 86_400_000 / days;
        let open = match funnel.across {
            Across::Visit => 2,
            Across::Visitor => self.buckets(self.span).starts.len().min(window.unsigned_abs() as usize + 2) + 2,
        };
        let one = if funnel.order == Order::Any { 1 << funnel.series.len() } else { funnel.series.len() };
        one * open
    }

    /// Valeurs d'une répartition qu'on peut suivre une par une, en plus de l'ensemble.
    fn tracked(&self) -> usize {
        (MAX_PATHS / self.suites().max(1)).saturating_sub(1).min(MOST_TRACKED)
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
        let end = |range: DayRange| match &self.query {
            Query::Funnel(funnel) => journeys::horizon(range.end, funnel),
            Query::Retention(one) => cohorts::horizon(&self.grid(one, Vec::new()), &self.scope).unwrap_or(range.end),
            // La dernière visite commencée dans la période, ou celle où une personne franchit l'étape, dure un jour au plus.
            Query::Paths(one) => {
                let entered = one.funnel.as_ref().map_or(range.end, |around| journeys::horizon(range.end, &around.of));
                entered + Duration::days(1)
            }
            _ => range.end,
        };
        self.range(self.span).is_ok_and(|range| self.now >= end(range))
    }

    /// Empreinte de tout ce dont la réponse dépend, hors instant du calcul.
    pub fn key(&self) -> report::Key {
        let cohorts: Vec<_> = self.cohorts.iter().map(|one| (one.id, one.version)).collect();
        report::key(&(
            (self.scope.id, self.scope.tz.name(), self.scope.exempt),
            (self.span, self.reference, self.interval),
            (&self.query, &self.goals, format!("{:?}", self.filters), &self.extra, cohorts, &self.kinds),
        ))
    }

    fn frame(&self, range: DayRange, buckets: Buckets, kept: Kept) -> Frame<'_> {
        let (by, limit) = self.query.split();
        let (filters, extra, conditions) = (&self.filters, &self.extra[..], self.query.common());
        Frame { range, buckets, filters, extra, conditions, by, limit, cuts: None, kept, kinds: &self.kinds }
    }

    /// La même lecture, avec les tranches où sa répartition range des nombres. La première série qui en a les choisit. Pour un
    /// entonnoir ou une rétention, dont les conditions choisissent une visite, elles se choisissent sans ces conditions.
    async fn cut<'a>(&'a self, client: &impl GenericClient, frame: Frame<'a>) -> Result<Frame<'a>, AppError> {
        let Some(wanted) = self.query.bins() else { return Ok(frame) };
        let everything = insight::Where::default();
        let open = matches!(self.query, Query::Trends(_));
        let buckets = frame.buckets.clone();
        let read = Frame {
            conditions: if open { frame.conditions } else { &everything },
            extra: if open { frame.extra } else { &[] },
            buckets,
            cuts: None,
            ..frame
        };
        let mut found = None;
        let ever = matches!(&self.query, Query::Retention(one) if one.start == Start::FirstEver);
        for (series, goal) in self.query.series().iter().zip(&self.goals) {
            let mut series = series.clone();
            // D'une rétention, seul le premier départ de toujours se range.
            if ever {
                series.math = Math::FirstEver;
            }
            found = trends::cuts(client, &self.scope, &read, &series, goal.as_ref(), wanted).await?;
            if found.is_some() {
                break;
            }
        }
        Ok(Frame { cuts: Some(found.unwrap_or_default()), ..frame })
    }

    pub async fn compute(&self, client: &impl GenericClient) -> Result<Answer, AppError> {
        meta::cohorts::known(&self.cohorts)?;
        let kept = trends::kept(client, &self.scope).await?;
        match &self.query {
            Query::Trends(one) => match one.shape {
                Shape::Series => self.trends(client, kept).await,
                Shape::Hours => self.week(client, one, kept).await,
                Shape::Box => self.boxes(client, one, kept).await,
                Shape::Histogram => self.histogram(client, one, kept).await,
            },
            Query::Stickiness(_) => self.stickiness(client, kept).await,
            Query::Lifecycle(_) => self.lifecycle(client, kept).await,
            Query::Funnel(funnel) => self.funnel(client, funnel, kept).await,
            Query::Retention(retention) => self.retention(client, retention, kept).await,
            Query::Paths(paths) => self.paths(client, paths, kept).await,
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
            funnel: None,
            retention: None,
            paths: None,
            week: None,
            boxes: None,
            histogram: None,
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
        let frame = self.cut(client, self.frame(range, self.buckets(self.span), kept)).await?;
        let current = self.draw(client, &frame, None).await?;
        let mut answer = self.answer(&frame);
        let mut before = None;
        let mut reach = Reach::default();
        if let Some(span) = self.reference {
            let whole = self.range(span)?;
            let cut = period::cut(whole, &range, self.scope.tz, self.now, self.scope.exempt)
                .ok_or_else(|| AppError::bad("Date invalide."))?;
            let cuts = frame.cuts.clone();
            let frame = Frame { cuts, ..self.frame(cut, self.buckets(span), kept) };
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

    /// Activité par heure de la semaine.
    async fn week(&self, client: &impl GenericClient, one: &Trends, kept: Kept) -> Result<Answer, AppError> {
        let frame = self.frame(self.range(self.span)?, self.buckets(self.span), kept);
        let mut lived = vec![vec![0; shapes::HOURS]; shapes::DAYS];
        if let Some(from) = frame.since(false) {
            let hours = Buckets::new(Interval::Hour, from, self.span.to, self.scope.tz, self.now);
            for (_, at) in hours.starts.iter().enumerate().filter(|(rank, _)| !hours.void.contains(rank)) {
                lived[at.weekday().num_days_from_monday() as usize][at.hour() as usize] += 1;
            }
        }
        let series = &one.series[0];
        let read = shapes::week(client, &self.scope, &frame, series, self.goals[0].as_ref()).await?;
        let known = |lived: u32, value: f64| (lived > 0).then_some(value);
        let row = |(lived, values): (&Vec<u32>, &Vec<f64>)| {
            lived.iter().zip(values).map(|(lived, value)| known(*lived, *value)).collect()
        };
        let week = WeekAnswer {
            id: series.id.clone(),
            cells: lived.iter().zip(&read.cells).map(row).collect(),
            days: lived.iter().zip(&read.days).map(|(lived, value)| known(lived.iter().sum(), *value)).collect(),
            hours: (read.hours.iter().enumerate())
                .map(|(hour, value)| known(lived.iter().map(|day| day[hour]).sum(), *value))
                .collect(),
            total: known(lived.iter().flatten().sum(), read.total),
            adds: series.adds(&[]),
            lived,
        };
        Ok(Answer { axis: Vec::new(), incomplete: Vec::new(), week: Some(week), ..self.answer(&frame) })
    }

    /// Étendue des valeurs.
    async fn boxes(&self, client: &impl GenericClient, one: &Trends, kept: Kept) -> Result<Answer, AppError> {
        let frame = self.cut(client, self.frame(self.range(self.span)?, self.buckets(self.span), kept)).await?;
        let series = &one.series[0];
        let read = shapes::boxes(client, &self.scope, &frame, series, self.goals[0].as_ref()).await?;
        let plot = |one: &Option<Extent>| one.as_ref().map(BoxPlot::new);
        let line = |labels: Vec<String>, rest, one: shapes::Extents| BoxLine {
            labels,
            rest,
            steps: one.steps.iter().map(plot).collect(),
            whole: plot(&one.whole),
        };
        let mut lines: Vec<BoxLine> =
            read.labels.into_iter().zip(read.lines).map(|(labels, one)| line(labels, false, one)).collect();
        lines.extend(read.rest.map(|one| line(Vec::new(), true, one)));
        let person = series.math == insight::Math::PerVisitor;
        let boxes = BoxesAnswer { lines, unknown_visitors: person.then_some(read.aside.anonymous), hushed: false };
        let unread = self.unread(series, read.aside.unread);
        Ok(Answer { lines: boxes.medians(&series.id), boxes: Some(boxes), unread, ..self.answer(&frame) })
    }

    /// Valeurs rangées par tranches.
    async fn histogram(&self, client: &impl GenericClient, one: &Trends, kept: Kept) -> Result<Answer, AppError> {
        let frame = self.frame(self.range(self.span)?, self.buckets(self.span), kept);
        let series = &one.series[0];
        let shapes::Histogram { bins, whole, count, aside } =
            shapes::histogram(client, &self.scope, &frame, series, self.goals[0].as_ref()).await?;
        let person = series.math == insight::Math::PerVisitor;
        let unknown_visitors = person.then_some(aside.anonymous);
        let histogram = Some(HistogramAnswer { id: series.id.clone(), bins, whole, count, unknown_visitors });
        let unread = self.unread(series, aside.unread);
        Ok(Answer { axis: Vec::new(), incomplete: Vec::new(), histogram, unread, ..self.answer(&frame) })
    }

    fn unread(&self, series: &insight::Series, events: i64) -> Vec<Unread> {
        if events > 0 { vec![Unread { id: series.id.clone(), events }] } else { Vec::new() }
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
        let span = self.begun();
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

impl Plan {
    /// Numéros des fiches des personnes que compte ce nombre de la réponse, `most` au plus.
    pub async fn actors(&self, client: &impl GenericClient, point: &Point, most: i64) -> Result<Vec<i64>, AppError> {
        meta::cohorts::known(&self.cohorts)?;
        if self.counts_groups(point) {
            return Err(AppError::bad("Ce nombre compte des groupes : une cohorte réunit des personnes."));
        }
        let kept = trends::kept(client, &self.scope).await?;
        let (who, _) = self.who(client, point, kept).await?;
        behind::ids(client, self.scope.id, who, most).await
    }

    /// Les personnes que compte ce nombre de la réponse, de la plus récemment vue à la plus ancienne, après `after`.
    pub async fn people(
        &self,
        client: &impl GenericClient,
        point: &Point,
        after: Option<(DateTime<Utc>, i64)>,
        limit: i64,
    ) -> Result<Crowd, AppError> {
        // Le droit de voir les personnes est déjà fermé dans ce mode.
        if self.scope.exempt {
            return Err(exempt::closed("les personnes n'y sont pas suivies."));
        }
        meta::cohorts::known(&self.cohorts)?;
        let kept = trends::kept(client, &self.scope).await?;
        let (who, from) = self.who(client, point, kept).await?;
        let found = behind::read(client, self.scope.id, who, self.counts_groups(point), after, limit).await?;
        Ok(Crowd { detailed_from: kept.detail_from.filter(|first| *first > from), ..found })
    }

    /// Vrai si ce nombre compte des groupes, pas des personnes.
    fn counts_groups(&self, point: &Point) -> bool {
        let named = |id: &String| self.query.series().iter().position(|one| one.id == *id);
        self.query.unit(point.id.as_ref().and_then(named).unwrap_or_default()).is_some()
    }

    /// Qui compte dans ce nombre, et le premier jour où on le cherche.
    async fn who(&self, client: &impl GenericClient, point: &Point, kept: Kept) -> Result<(Who, NaiveDate), AppError> {
        let labels = point.labels.as_deref().unwrap_or_default();
        point.checked(&self.query).map_err(AppError::BadRequest)?;
        // Une tranche se retrouve d'après son nom.
        let cuts =
            match (labels, self.query.bins()) {
                ([label], Some(_)) if !label.is_empty() => {
                    // Écrite autrement que ne l'écrit la réponse, elle ne se retrouverait pas.
                    let cuts = bins::bounds(label).map(|(from, to)| from.into_iter().chain(to).collect::<Vec<_>>());
                    let cuts = cuts.filter(|cuts| bins::names(cuts).contains(label));
                    Some(cuts.ok_or_else(|| {
                        AppError::bad("« labels » attendu : une tranche, telle que l'écrit la réponse.")
                    })?)
                }
                (_, bins) => bins.map(|_| Vec::new()),
            };
        // Sans valeur choisie, la répartition ne compte pas.
        let framed = |span: Span| -> Result<Frame<'_>, AppError> {
            let frame = self.frame(self.range(span)?, self.buckets(span), kept);
            Ok(if labels.is_empty() { Frame { by: &[], ..frame } } else { Frame { cuts: cuts.clone(), ..frame } })
        };
        let frame = framed(self.span)?;
        let step = |frame: &Frame<'_>| match &point.at {
            None => Ok(None),
            Some(at) => (frame.buckets.labels().iter().position(|label| label == at).map(Some))
                .ok_or_else(|| AppError::bad("« at » attendu : le début d'un pas de l'analyse.")),
        };
        // Un pas à venir, effacé ou d'avant la mesure n'a personne.
        let empty = |frame: &Frame<'_>, step: usize| frame.unknown(false)[step];
        // Premier jour que lit un pas, ou la période.
        let first = |frame: &Frame<'_>, step: Option<usize>| {
            step.map_or(frame.range.from, |step| frame.buckets.starts[step].date().max(frame.range.from))
        };
        let nobody = |from: NaiveDate| Ok((Who::known(Vec::new()), from));
        let rank = |what: &str| match &point.id {
            None => Ok(0),
            Some(id) => (self.query.series().iter().position(|one| one.id == *id))
                .ok_or_else(|| AppError::bad(format!("« id » attendu : la lettre d'une {what}."))),
        };
        let goal = |rank: usize| self.goals.get(rank).and_then(Option::as_ref);
        let scope = &self.scope;
        match &self.query {
            Query::Trends(one) => {
                let rank = rank("série")?;
                let series = &one.series[rank];
                let place = |what: &str| {
                    (point.at.as_deref()).ok_or_else(|| AppError::bad(format!("« at » attendu : {what}.")))
                };
                match one.shape {
                    Shape::Hours => {
                        let what = "un jour de 1 à 7 et une heure, comme 2T14";
                        let (day, hour) = place(what)?.split_once('T').unwrap_or_default();
                        let read = |text: &str, known: std::ops::RangeInclusive<i32>| {
                            (text.parse::<i32>().ok().filter(|number| known.contains(number)))
                                .ok_or_else(|| AppError::bad(format!("« at » attendu : {what}.")))
                        };
                        let at = (read(day, 1..=7)?, read(hour, 0..=23)?);
                        return Ok((shapes::who_at(scope, &frame, series, goal(rank), at)?, first(&frame, None)));
                    }
                    Shape::Histogram => {
                        let what = "une tranche, comme 10|20";
                        let bounds = bins::bounds(place(what)?)
                            .ok_or_else(|| AppError::bad(format!("« at » attendu : {what}.")))?;
                        let who = shapes::who_within(scope, &frame, series, goal(rank), None, bounds)?;
                        return Ok((who, first(&frame, None)));
                    }
                    Shape::Series | Shape::Box => {}
                }
                let step = step(&frame)?;
                let mut from = first(&frame, step);
                let mut void = step.is_some_and(|step| empty(&frame, step));
                if let Some(days) = series.math.window() {
                    // Les actifs se comptent sur une fenêtre, qui peut remonter à des jours effacés : le nombre est alors nul.
                    from = trends::days_of(scope, &frame, step)?.to - Duration::days(days - 1);
                    void |= kept.detail_from.is_some_and(|detailed| from < detailed);
                }
                if void {
                    return nobody(from);
                }
                Ok((trends::who(scope, &frame, series, goal(rank), step, labels)?, from))
            }
            Query::Stickiness(one) => {
                let rank = rank("série")?;
                let steps = (point.at.as_deref().and_then(|at| at.parse().ok()))
                    .filter(|steps| (1..=frame.buckets.starts.len() as i64).contains(steps))
                    .ok_or_else(|| AppError::bad("« at » attendu : un nombre de pas, à partir de 1."))?;
                Ok((trends::who_stuck(scope, &frame, &one.series[rank], goal(rank), steps)?, first(&frame, None)))
            }
            Query::Lifecycle(_) => {
                let frame = framed(self.begun())?;
                let stage = (point.id.as_deref())
                    .filter(|id| ["new", "returning", "back", "gone"].contains(id))
                    .ok_or_else(|| AppError::bad("« id » attendu : new, returning, back ou gone."))?;
                let step = step(&frame)?;
                let who = trends::who_lives(scope, &frame, &self.query.series()[0], goal(0), stage, step)?;
                // Ce qu'on devient se lit aussi sur le pas d'avant.
                Ok((who, self.interval.start_day(first(&frame, step) - Duration::days(1))))
            }
            Query::Funnel(funnel) => {
                let seek = Seek { step: rank("étape")?, missed: point.missed, bucket: step(&frame)? };
                let from = first(&frame, seek.bucket);
                if seek.bucket.is_some_and(|step| empty(&frame, step)) {
                    return nobody(from);
                }
                let only = [labels.to_vec()];
                let labels = (!labels.is_empty()).then_some(&only[..]);
                let asked = Reading { labels, seek: Some(seek), ..self.reading(funnel) };
                Ok((journeys::who(client, scope, &frame, &asked).await?, from))
            }
            Query::Retention(retention) => {
                let frame = framed(self.whole())?;
                let cohort = step(&frame)?
                    .ok_or_else(|| AppError::bad("« at » attendu : le début d'une cohorte de la rétention."))?;
                if point.step.is_some_and(|step| step as usize > retention.columns()) {
                    return Err(AppError::bad("« step » attendu : un pas que montre la rétention."));
                }
                let from = first(&frame, Some(cohort));
                let grid = self.grid(retention, frame.unknown(false));
                // D'un pas qui n'a pas commencé, on ne sait ni qui revient, ni qui ne revient pas.
                if !grid.knows(cohort, point.step.unwrap_or_default() as usize) {
                    return nobody(from);
                }
                let asked = cohorts::Asked { grid: &grid, retention, goals: &self.goals, now: self.now };
                Ok((cohorts::who(scope, &frame, &asked, (cohort, point.step, point.missed), labels)?, from))
            }
            Query::Paths(paths) => {
                let (from, to) = (point.stage.clone(), point.next.clone());
                let (from, to) = (from.map(Passage::named), to.map(Passage::named));
                let (step, rules) = (point.step.unwrap_or_default() as usize, paths.rules(false));
                let placed = from.is_some() || to.is_some() || point.missed;
                if step >= rules.depth || (placed && point.step.is_none()) {
                    return Err(AppError::bad("« step » attendu : une étape que montre le parcours."));
                }
                // Au-delà de ce qui se montre, on ne sait ni ce qui suit, ni si la visite finit là.
                let last = if rules.backward && to.is_some() { step == 0 } else { step + 1 == rules.depth };
                if (last && (to.is_some() || point.missed)) || (rules.closed && point.missed) {
                    return Err(AppError::bad(
                        "« next » et « missed » : ce parcours ne montre pas ce qui suit cette étape.",
                    ));
                }
                let seek = walk::Seek { step, from, to, missed: point.missed };
                Ok((walks::who(client, scope, &frame, &self.walk(paths), seek).await?, first(&frame, None)))
            }
        }
    }

    /// Ce que demande un parcours.
    fn walk<'a>(&'a self, paths: &'a Paths) -> walks::Asked<'a> {
        let reading = paths.funnel.as_ref().map(|around| {
            let halt = Halt { step: around.rank(), missed: around.side == Side::Stopped };
            Reading { stop: Some(halt), ..self.reading(&around.of) }
        });
        walks::Asked { paths, reading }
    }

    async fn paths(&self, client: &impl GenericClient, paths: &Paths, kept: Kept) -> Result<Answer, AppError> {
        let frame = self.frame(self.range(self.span)?, self.buckets(self.span), kept);
        let (visits, walk) = walks::read(client, &self.scope, &frame, &self.walk(paths)).await?;
        let paths = Some(PathsAnswer::new(visits, walk));
        Ok(Answer { axis: Vec::new(), incomplete: Vec::new(), paths, ..self.answer(&frame) })
    }

    /// Ce que demande un entonnoir, sans rien de particulier.
    fn reading<'a>(&'a self, funnel: &'a Funnel) -> Reading<'a> {
        let (goals, now, tracked) = (&self.goals[..], self.now, self.tracked());
        Reading { funnel, goals, labels: None, now, stop: None, tracked, trace: 0, seek: None }
    }

    /// Où vont ceux qui s'arrêtent à l'étape de ce rang ; null si la définition n'est pas un entonnoir.
    pub async fn next(&self, client: &impl GenericClient, rank: usize) -> Result<Option<Next>, AppError> {
        let Query::Funnel(funnel) = &self.query else { return Ok(None) };
        meta::cohorts::known(&self.cohorts)?;
        let kept = trends::kept(client, &self.scope).await?;
        // Sans sa répartition : la question porte sur l'ensemble.
        let frame = Frame { by: &[], ..self.frame(self.range(self.span)?, self.buckets(self.span), kept) };
        let asked = Reading { stop: Some(Halt { step: rank, missed: true }), ..self.reading(funnel) };
        journeys::next(client, &self.scope, &frame, &asked).await.map(Some)
    }

    /// Ce qui distingue ceux qui vont au bout ; null si la définition n'est pas un entonnoir.
    pub async fn contrast(
        &self,
        client: &impl GenericClient,
        among: Among,
        event: &str,
    ) -> Result<Option<Contrast>, AppError> {
        let Query::Funnel(funnel) = &self.query else { return Ok(None) };
        meta::cohorts::known(&self.cohorts)?;
        let kept = trends::kept(client, &self.scope).await?;
        let frame = Frame { by: &[], ..self.frame(self.range(self.span)?, self.buckets(self.span), kept) };
        contrasts::read(client, &self.scope, &frame, &self.reading(funnel), (among, event)).await.map(Some)
    }

    async fn funnel(&self, client: &impl GenericClient, funnel: &Funnel, kept: Kept) -> Result<Answer, AppError> {
        let range = self.range(self.span)?;
        let frame = self.cut(client, self.frame(range, self.buckets(self.span), kept)).await?;
        let mut asked = self.reading(funnel);
        let (labels, current) = journeys::read(client, &self.scope, &frame, &asked).await?;
        let mut answer = self.answer(&frame);
        // Qui est entré il y a peu a encore le temps d'aboutir : le taux de ces pas va monter.
        for (rank, start) in frame.buckets.starts.iter().enumerate() {
            let next = frame.buckets.interval.next(*start).date();
            let open = day_start(next, self.scope.tz).is_some_and(|end| self.now < journeys::horizon(end, funnel));
            if funnel.window.is_some()
                && open
                && !answer.incomplete.contains(&rank)
                && !frame.buckets.void.contains(&rank)
            {
                answer.incomplete.push(rank);
            }
        }
        answer.incomplete.sort_unstable();

        let mut before = None;
        if let Some(span) = self.reference {
            let whole = self.range(span)?;
            let bad = || AppError::bad("Date invalide.");
            let cut = period::cut(whole, &range, self.scope.tz, self.now, self.scope.exempt).ok_or_else(bad)?;
            // Lue comme on l'aurait lue ce jour-là : ses dernières entrées n'ont pas eu plus de temps que celles-ci.
            let today = self.now.with_timezone(&self.scope.tz).date_naive();
            asked.now = period::same_time(today - (self.span.to - span.to), self.scope.tz, self.now).ok_or_else(bad)?;
            asked.labels = (!frame.by.is_empty()).then_some(&labels[..]);
            let cuts = frame.cuts.clone();
            let frame = Frame { cuts, ..self.frame(cut, self.buckets(span), kept) };
            let (_, outcome) = journeys::read(client, &self.scope, &frame, &asked).await?;
            // Un écart avec une période dont une partie est effacée, ou d'avant la mesure, serait faux.
            let known = frame.since(false) == Some(span.from);
            let axis = frame.buckets.labels();
            let until = (cut.end < whole.end).then_some(cut.end);
            answer.compared = Some(Compared { from: span.from, to: span.to, axis, until });
            before = Some((outcome, frame.unknown(false), known));
        }

        let unknown = frame.unknown(false);
        let known = frame.since(false).is_some();
        let mut lines = Vec::new();
        // L'ensemble, puis chaque valeur, puis le reste.
        let ranks = std::iter::once(Rank::Whole)
            .chain((0..labels.len()).map(Rank::Value))
            .chain((!frame.by.is_empty()).then_some(Rank::Rest));
        for rank in ranks {
            let reading = rank.of(&current);
            let past = before.as_ref().map(|(outcome, unknown, known)| (rank.of(outcome), unknown, *known));
            // Une valeur que personne ne porte là où elle compte n'apprend rien. Des entrées suffisent : une personne
            // revenue sous une autre valeur en a une ce jour-là, sans que son chemin la retienne.
            let seen = |one: &journey::Reading| {
                [&one.reached, &one.settled, &one.entered].into_iter().flatten().any(|count| *count > 0)
            };
            if !matches!(rank, Rank::Whole) && !seen(reading) && !past.is_some_and(|(one, ..)| seen(one)) {
                continue;
            }
            let labels = if let Rank::Value(rank) = rank { labels[rank].clone() } else { Vec::new() };
            let rest = matches!(rank, Rank::Rest);
            let shown =
                |values: &[u64]| values.iter().zip(&unknown).map(|(n, unknown)| (!unknown).then_some(*n)).collect();
            if frame.by.is_empty() || !matches!(rank, Rank::Whole) {
                answer.lines.push(AnswerLine {
                    id: "rate".into(),
                    labels: labels.clone(),
                    rest,
                    adds: false,
                    estimated: false,
                    values: rates(reading, &unknown),
                    total: rate(&reading.reached).filter(|_| known),
                    previous: past.map(|(one, unknown, known)| Previous {
                        values: rates(one, unknown),
                        total: rate(&one.reached).filter(|_| known),
                        estimated: false,
                    }),
                });
            }
            lines.push(FunnelLine {
                labels,
                rest,
                reached: reading.reached.clone(),
                settled: (funnel.window.is_some()).then(|| reading.settled.clone()),
                median: reading.median.clone(),
                average: reading.average.clone(),
                entered: shown(&reading.entered),
                converted: shown(&reading.converted),
                previous: past.filter(|(.., known)| *known).map(|(one, ..)| one.reached.clone()),
            });
        }
        let person = funnel.across == Across::Visitor;
        answer.funnel = Some(FunnelAnswer {
            steps: funnel.series.iter().map(|one| one.id.clone()).collect(),
            lines,
            durations: if self.scope.exempt { Vec::new() } else { current.timing.bins() },
            unknown_visitors: person.then_some(current.unknown),
            excluded: (!funnel.exclude.is_empty()).then_some(current.excluded),
            running: funnel.window.map(|_| current.running),
            valued_at: if frame.by.is_empty() { Vec::new() } else { current.valued_at },
            more_values: current.more,
            chart: funnel.look.chart,
        });
        Ok(answer)
    }
}

impl Plan {
    /// La période, depuis le début de son premier pas.
    fn begun(&self) -> Span {
        Span { from: self.interval.start_day(self.span.from), ..self.span }
    }

    /// Des pas entiers : la première cohorte commence avec le sien, et la dernière va au bout du sien, sans dépasser le
    /// jour de la lecture.
    fn whole(&self) -> Span {
        let start = self.interval.start(self.span.to.and_time(chrono::NaiveTime::MIN));
        let last = (self.interval.next(start) - Duration::days(1)).date();
        let read = (self.now - Duration::seconds(1)).with_timezone(&self.scope.tz).date_naive();
        Span { to: last.min(read).max(self.span.to), ..self.begun() }
    }

    /// Les cohortes de la période, et les pas qui les suivent. `unknown` : celles dont on ne sait rien.
    fn grid(&self, retention: &Retention, unknown: Vec<bool>) -> Grid {
        let span = self.whole();
        let last = self.interval.start(span.to.and_time(chrono::NaiveTime::MIN));
        let reach = (0..retention.columns()).fold(last, |at, _| self.interval.next(at));
        let to = (self.interval.next(reach) - Duration::days(1)).date();
        Grid::new(self.buckets(Span { to, ..span }), unknown, retention)
    }

    async fn retention(
        &self,
        client: &impl GenericClient,
        retention: &Retention,
        kept: Kept,
    ) -> Result<Answer, AppError> {
        let span = self.whole();
        let frame = self.cut(client, self.frame(self.range(span)?, self.buckets(span), kept)).await?;
        let grid = self.grid(retention, frame.unknown(false));
        let asked = cohorts::Asked { grid: &grid, retention, goals: &self.goals, now: self.now };
        let read = cohorts::read(client, &self.scope, &frame, &asked).await?;
        let Cohorts { labels, values, rest, unknown } = read;
        let mut whole = rest.clone();
        values.iter().for_each(|one| whole.add(one));
        let line = |labels: Vec<String>, rest: bool, table: &Table| RetentionLine {
            labels,
            rest,
            sizes: table.known_sizes(&grid),
            returned: table.known_cells(&grid),
            rates: Vec::new(),
        };
        let mut lines = vec![line(Vec::new(), false, &whole)];
        if !frame.by.is_empty() {
            lines.extend(labels.into_iter().zip(&values).map(|(labels, table)| line(labels, false, table)));
            if !rest.is_empty() {
                lines.push(line(Vec::new(), true, &rest));
            }
        }
        let found = RetentionAnswer {
            cohorts: frame.buckets.labels(),
            done: grid.done(),
            lines,
            unknown_visitors: unknown,
            query: retention.clone(),
        }
        .rated();
        let mut answer = self.answer(&frame);
        answer.axis = (0..=retention.columns()).map(|steps| steps.to_string()).collect();
        answer.incomplete = Vec::new();
        answer.lines = found.rates();
        answer.retention = Some(found);
        Ok(answer)
    }
}

/// Une ligne d'un entonnoir.
#[derive(Clone, Copy)]
enum Rank {
    Whole,
    Value(usize),
    Rest,
}

impl Rank {
    fn of(self, outcome: &Outcome) -> &journey::Reading {
        match self {
            Self::Whole => &outcome.whole,
            Self::Value(rank) => outcome.values.get(rank).unwrap_or(&outcome.rest),
            Self::Rest => &outcome.rest,
        }
    }
}

/// Part de ceux qui vont au bout, en pour cent, d'après les nombres montrés.
fn rate(reached: &[u64]) -> Option<f64> {
    let (entered, converted) = (*reached.first()?, *reached.last()?);
    (entered > 0).then_some(converted as f64 * 100.0 / entered as f64)
}

/// Le taux de chaque pas ; sur moins de cinq entrées, il ne veut rien dire.
fn rates(reading: &journey::Reading, unknown: &[bool]) -> Vec<Option<f64>> {
    let steps = reading.entered.iter().zip(&reading.converted).zip(unknown);
    steps
        .map(|((entered, converted), unknown)| {
            rate(&[*entered, *converted]).filter(|_| !unknown && *entered >= exempt::MIN_COUNT.unsigned_abs())
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use serde_json::json;

    use super::*;

    /// Chaque valeur citée, et son effectif s'il se montre.
    type Read = Vec<(String, Option<u64>)>;

    /// Deux cohortes : la première a les effectifs donnés, la seconde montre assez de monde pour que chaque valeur soit
    /// citée. Les valeurs arrivent de la plus grande à la plus petite, comme de la base ; la dernière est le reste.
    fn shared(sizes: &[u64]) -> Read {
        let line = |labels: Vec<String>, rest: bool, size: u64, other: u64| RetentionLine {
            labels,
            rest,
            sizes: vec![Some(size), Some(other)],
            returned: vec![vec![Some(0); 2]; 2],
            rates: Vec::new(),
        };
        let last = sizes.len() - 1;
        let mut values: Vec<RetentionLine> = sizes
            .iter()
            .enumerate()
            .map(|(i, size)| {
                if i == last {
                    line(vec![], true, *size, 9)
                } else {
                    line(vec![["m", "a", "z", "b"][i].into()], false, *size, 9)
                }
            })
            .collect();
        values[..last].sort_by_key(|line| Reverse(line.sizes[0]));
        values.insert(0, line(vec![], false, sizes.iter().sum(), 9 * sizes.len() as u64));
        let query = json!({"series": [{}], "interval": "day", "steps": 1});
        let answer = RetentionAnswer {
            cohorts: vec!["2026-01-01".into(), "2026-01-02".into()],
            done: vec![2, 2],
            lines: values,
            unknown_visitors: 0,
            query: serde_json::from_value(query).unwrap(),
        };
        let name = |line: &RetentionLine| if line.rest { "reste".into() } else { line.labels.join("") };
        answer.shared().lines.iter().map(|line| (name(line), line.sizes[0])).collect()
    }

    #[test]
    fn a_hidden_cohort_cannot_be_worked_out() {
        // Tout ce qui donne la même réponse, puis ce que chaque effectif tu peut y valoir.
        let mut same: BTreeMap<Read, Vec<[u64; 4]>> = BTreeMap::new();
        for n in 0..12_u64.pow(4) {
            let sizes = [n % 12, n / 12 % 12, n / 144 % 12, n / 1728];
            same.entry(shared(&sizes)).or_default().push(sizes);
        }
        for (answer, cases) in same {
            // Au-delà de douze personnes tues, l'énumération n'est plus complète.
            let read = answer[1..].iter().filter_map(|(_, size)| *size).sum::<u64>();
            if answer[0].1.is_none_or(|whole| whole - read > 12) {
                continue;
            }
            assert!(answer.iter().all(|(_, size)| size.is_none_or(|size| size == 0 || size >= 5)), "{answer:?}");
            for (i, name) in ["m", "a", "z", "reste"].into_iter().enumerate() {
                let hidden = answer.iter().any(|(one, size)| one == name && size.is_none());
                let possible: BTreeSet<u64> = cases.iter().map(|sizes| sizes[i]).collect();
                assert!(!hidden || possible.len() > 1, "{answer:?} : {name} vaut {possible:?}");
            }
        }
        assert_eq!(shared(&[1, 1, 1, 1, 1])[0].1, None);
        assert_eq!(shared(&[1, 1, 1, 1, 2])[0].1, Some(6));
    }
}
