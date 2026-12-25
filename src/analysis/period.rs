//! Période d'une analyse : ses jours, son pas, et la période à laquelle elle se compare.
//!
//! Le serveur seul calcule ces bornes, et la réponse les rend : l'écran, une alerte ou un tableau de bord
//! disent alors la même chose du même mot.

use chrono::{DateTime, Datelike, Duration, Months, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::interval::Interval;
use crate::store::{DayRange, day_start};

/// Au-delà, le pas de l'heure devient celui du jour.
const MAX_HOURLY_DAYS: i64 = 31;
/// Trois ans : au-delà, il ne reste que des totaux archivés.
const MAX_DAYS: i64 = 1096;

/// Période nommée. Toutes finissent aujourd'hui, sauf `yesterday` et `last_month`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Today,
    Yesterday,
    #[serde(rename = "7d")]
    Days7,
    #[serde(rename = "14d")]
    Days14,
    #[default]
    #[serde(rename = "30d")]
    Days30,
    #[serde(rename = "90d")]
    Days90,
    /// Depuis le premier du mois.
    Month,
    LastMonth,
    /// Le mois en cours et les onze d'avant.
    #[serde(rename = "12m")]
    Months12,
    /// Depuis le 1er janvier.
    Year,
}

/// Période d'une analyse : un nom, ou deux dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum Period {
    Named(Preset),
    Days(Span),
}

impl Default for Period {
    fn default() -> Self {
        Self::Named(Preset::default())
    }
}

/// Jours, à l'heure du site, bornes comprises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    /// La période d'avant.
    Previous,
    /// La même, un an plus tôt.
    Year,
}

impl Span {
    pub fn days(&self) -> i64 {
        (self.to - self.from).num_days() + 1
    }
}

impl Preset {
    pub fn span(self, today: NaiveDate) -> Span {
        let back = |days: i64| Span { from: today - Duration::days(days), to: today };
        let month = Interval::Month.start_day(today);
        match self {
            Self::Today => back(0),
            Self::Yesterday => Span { to: today - Duration::days(1), ..back(1) },
            Self::Days7 => back(6),
            Self::Days14 => back(13),
            Self::Days30 => back(29),
            Self::Days90 => back(89),
            Self::Month => Span { from: month, to: today },
            Self::LastMonth => {
                let to = month - Duration::days(1);
                Span { from: Interval::Month.start_day(to), to }
            }
            Self::Months12 => Span { from: earlier(month, 11), to: today },
            Self::Year => Span { from: earlier(month, today.month0()), to: today },
        }
    }
}

/// Vrai loin des bords du calendrier.
pub(super) fn plausible(day: NaiveDate) -> bool {
    (1970..=9000).contains(&day.year())
}

impl Period {
    /// Refuse deux dates à l'envers, trop éloignées, ou au bord du calendrier.
    pub fn checked(self) -> Result<Self, String> {
        let Self::Days(span) = self else { return Ok(self) };
        let refused = if span.days() < 1 {
            "La période commence après sa fin."
        } else if span.days() > MAX_DAYS {
            "Cette période dépasse trois ans. Choisissez des dates plus proches."
        } else if !plausible(span.from) || !plausible(span.to) {
            "Cette période est hors du calendrier."
        } else {
            return Ok(self);
        };
        Err(refused.into())
    }

    /// Ses jours, sans dépasser aujourd'hui.
    pub fn span(self, today: NaiveDate) -> Span {
        match self {
            Self::Named(preset) => preset.span(today),
            Self::Days(span) => Span { to: span.to.min(today.max(span.from)), ..span },
        }
    }

    /// Ses journées finies : jusqu'à la veille si elle va jusqu'à aujourd'hui. Une période à venir garde son premier jour.
    pub fn finished(self, today: NaiveDate) -> Span {
        let span = self.span(today);
        if span.to < today { span } else { self.span(today - Duration::days(1)) }
    }

    /// Période à laquelle celle-ci se compare. Les pas se répondent un à un : au pas de la semaine ou du mois,
    /// elle recule d'un nombre entier de pas, donc deux semaines entamées le sont du même nombre de jours. Un
    /// mois se compare à un mois, et une année à une année ; toute autre période, à la même durée juste avant.
    pub fn reference(self, span: Span, interval: Interval, compare: Compare) -> Span {
        let days = |count: i64| Span { from: span.from - Duration::days(count), to: span.to - Duration::days(count) };
        let months = |count: u32| Span { from: earlier(span.from, count), to: earlier(span.to, count) };
        match (compare, interval) {
            (Compare::Year, Interval::Week) => days(52 * 7),
            (Compare::Year, _) => months(12),
            (Compare::Previous, Interval::Week) => days((span.days() + 6) / 7 * 7),
            (Compare::Previous, Interval::Month) => {
                let count = Interval::Month.index(Interval::Month.start_day(span.from), span.to) + 1;
                months(count.unsigned_abs() as u32)
            }
            (Compare::Previous, _) => match self {
                Self::Named(Preset::Month | Preset::LastMonth) => months(1),
                Self::Named(Preset::Months12 | Preset::Year) => months(12),
                _ => days(span.days()),
            },
        }
    }
}

/// Le même jour, des mois plus tôt. Le dernier jour d'un mois reste un dernier jour : novembre entier se compare
/// à octobre entier, et le 28 février au 29.
fn earlier(day: NaiveDate, months: u32) -> NaiveDate {
    let moved = day.checked_sub_months(Months::new(months)).unwrap_or(day);
    let last = day.succ_opt().is_some_and(|next| next.day() == 1);
    if !last {
        return moved;
    }
    let first = Interval::Month.start_day(moved);
    first.checked_add_months(Months::new(1)).and_then(|next| next.pred_opt()).unwrap_or(moved)
}

/// Pas d'une période : celui qu'on demande, sinon celui qui donne une courbe lisible. L'heure ne va pas au-delà
/// d'un mois ; `whole_days` la ferme (mode sans bandeau, calcul qui porte sur des journées entières).
pub fn interval(asked: Option<Interval>, span: Span, whole_days: bool) -> Interval {
    match (asked, span.days()) {
        (Some(Interval::Hour), days) if whole_days || days > MAX_HOURLY_DAYS => Interval::Day,
        (Some(asked), _) => asked,
        (None, 1) if !whole_days => Interval::Hour,
        (None, ..=31) => Interval::Day,
        (None, ..=186) => Interval::Week,
        _ => Interval::Month,
    }
}

/// Pas d'un entonnoir dans le temps : un taux demande plus de monde qu'un compte, et une personne met plusieurs jours à
/// aller au bout.
pub fn wide_interval(asked: Option<Interval>, span: Span) -> Interval {
    match (asked, span.days()) {
        (None | Some(Interval::Hour), ..=14) => Interval::Day,
        (None | Some(Interval::Hour), ..=92) => Interval::Week,
        (None | Some(Interval::Hour), _) => Interval::Month,
        (Some(asked), _) => asked,
    }
}

/// L'instant où ce jour-là en était à la même heure du site que maintenant.
pub fn same_time(day: NaiveDate, tz: Tz, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let local = now.with_timezone(&tz).naive_local();
    match tz.from_local_datetime(&day.and_time(local.time())).latest() {
        Some(same) => Some(same.with_timezone(&Utc)),
        // Heure sautée ce jour-là par le passage à l'heure d'été : même durée depuis minuit.
        None => Some(day_start(day, tz)? + (now - day_start(local.date(), tz)?)),
    }
}

/// Bornes d'une période de référence. Celle d'une période en cours s'arrête à la même heure : une matinée se
/// compare à une matinée. Le mode sans bandeau n'admet pas cette coupure : relue au fil du jour, elle donnerait
/// l'heure de chaque visite de la veille.
pub fn cut(reference: DayRange, current: &DayRange, tz: Tz, now: DateTime<Utc>, exempt: bool) -> Option<DayRange> {
    if exempt || now >= current.end {
        return Some(reference);
    }
    Some(DayRange { end: same_time(reference.to, tz, now)?, ..reference })
}

#[cfg(test)]
mod tests {
    use chrono_tz::Europe::Paris;

    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn span(from: &str, to: &str) -> Span {
        Span { from: day(from), to: day(to) }
    }

    #[test]
    fn a_period_is_a_name_or_two_dates() {
        let read = |text: &str| serde_json::from_str::<Period>(text);
        assert_eq!(read("\"12m\"").unwrap(), Period::Named(Preset::Months12));
        assert_eq!(
            read(r#"{"from":"2026-03-01","to":"2026-03-15"}"#).unwrap(),
            Period::Days(span("2026-03-01", "2026-03-15"))
        );
        assert!(read("\"6w\"").is_err());
        assert!(read(r#"{"from":"2026-03-01"}"#).is_err());
        assert_eq!(serde_json::to_string(&Period::default()).unwrap(), "\"30d\"");
    }

    #[test]
    fn named_periods() {
        let today = day("2026-12-22");
        let of = |preset: Preset| preset.span(today);
        assert_eq!(of(Preset::Yesterday), span("2026-12-21", "2026-12-21"));
        assert_eq!(of(Preset::Days90).days(), 90);
        assert_eq!(of(Preset::Month), span("2026-12-01", "2026-12-22"));
        assert_eq!(of(Preset::LastMonth), span("2026-11-01", "2026-11-30"));
        assert_eq!(of(Preset::Months12), span("2026-01-01", "2026-12-22"));
        assert_eq!(Preset::Months12.span(day("2026-03-05")), span("2025-04-01", "2026-03-05"));
        assert_eq!(Preset::Year.span(day("2026-03-05")), span("2026-01-01", "2026-03-05"));
        // Une période à dates choisies ne va pas au-delà d'aujourd'hui.
        assert_eq!(Period::Days(span("2026-12-01", "2026-12-31")).span(today), span("2026-12-01", "2026-12-22"));
        assert_eq!(Period::Days(span("2027-01-01", "2027-01-31")).span(today), span("2027-01-01", "2027-01-01"));
    }

    #[test]
    fn finished_days_stop_the_day_before() {
        let on = |today: &str, period: Preset| Period::Named(period).finished(day(today));
        assert_eq!(on("2026-12-22", Preset::Days7), span("2026-12-15", "2026-12-21"));
        assert_eq!(on("2026-12-22", Preset::Today), span("2026-12-21", "2026-12-21"));
        assert_eq!(on("2026-12-22", Preset::Yesterday), span("2026-12-21", "2026-12-21"), "déjà finie");
        assert_eq!(on("2027-01-01", Preset::LastMonth), span("2026-12-01", "2026-12-31"), "déjà fini");
        let days = |from: &str, to: &str| Period::Days(span(from, to)).finished(day("2026-12-22"));
        assert_eq!(days("2026-12-01", "2026-12-20"), span("2026-12-01", "2026-12-20"));
        assert_eq!(days("2026-12-01", "2026-12-31"), span("2026-12-01", "2026-12-21"));
        assert_eq!(days("2026-12-22", "2026-12-31"), span("2026-12-22", "2026-12-22"), "rien n'y est fini");
    }

    #[test]
    fn the_step_follows_the_length() {
        let of = |from: &str, exempt| interval(None, span(from, "2026-12-22"), exempt);
        assert_eq!((of("2026-12-22", false), of("2026-12-22", true)), (Interval::Hour, Interval::Day));
        assert_eq!((of("2026-11-22", false), of("2026-11-21", false)), (Interval::Day, Interval::Week));
        assert_eq!((of("2026-06-20", false), of("2026-06-19", false)), (Interval::Week, Interval::Month));
        // L'heure demandée sur trois mois devient le jour, comme sur un site sans bandeau.
        let hourly = |from: &str, exempt| interval(Some(Interval::Hour), span(from, "2026-12-22"), exempt);
        assert_eq!(hourly("2026-12-16", false), Interval::Hour);
        assert_eq!((hourly("2026-09-22", false), hourly("2026-12-16", true)), (Interval::Day, Interval::Day));
    }

    #[test]
    fn steps_answer_each_other() {
        let today = day("2026-12-22");
        let before =
            |preset: Preset, interval, compare| Period::Named(preset).reference(preset.span(today), interval, compare);
        use Compare::{Previous, Year};
        assert_eq!(before(Preset::Days30, Interval::Day, Previous), span("2026-10-24", "2026-11-22"));
        // Du jeudi au mardi, treize semaines plus tôt : les semaines entamées le sont du même nombre de jours.
        let weeks = before(Preset::Days90, Interval::Week, Previous);
        assert_eq!(weeks, span("2026-06-25", "2026-09-22"));
        assert_eq!(weeks.from.weekday(), Preset::Days90.span(today).from.weekday());
        assert!(weeks.to < Preset::Days90.span(today).from);
        // Un mois contre un mois.
        assert_eq!(before(Preset::Month, Interval::Day, Previous), span("2026-11-01", "2026-11-22"));
        assert_eq!(before(Preset::LastMonth, Interval::Day, Previous), span("2026-10-01", "2026-10-31"));
        assert_eq!(before(Preset::LastMonth, Interval::Month, Previous), span("2026-10-01", "2026-10-31"));
        assert_eq!(before(Preset::Months12, Interval::Month, Previous), span("2025-01-01", "2025-12-22"));
        // Un an.
        assert_eq!(before(Preset::Days30, Interval::Day, Year), span("2025-11-23", "2025-12-22"));
        assert_eq!(before(Preset::Days90, Interval::Week, Year), span("2025-09-25", "2025-12-23"));
        let leap = Period::Days(span("2025-02-01", "2025-02-28"));
        assert_eq!(leap.reference(leap.span(today), Interval::Day, Year), span("2024-02-01", "2024-02-29"));
        // Trois mois entamés reculent de trois mois.
        let custom = Period::Days(span("2026-10-05", "2026-12-22"));
        assert_eq!(custom.reference(custom.span(today), Interval::Month, Previous), span("2026-07-05", "2026-09-22"));
    }

    #[test]
    fn a_running_period_compares_to_the_same_time() {
        let range = |from: &str, to: &str| DayRange::new(day(from), day(to), Paris).unwrap();
        let now = "2026-12-22T09:30:00Z".parse().unwrap();
        let (current, before) = (range("2026-12-22", "2026-12-22"), range("2026-12-21", "2026-12-21"));
        let end = |out: Option<DayRange>| out.unwrap().end.to_rfc3339();
        assert_eq!(end(cut(before, &current, Paris, now, false)), "2026-12-21T09:30:00+00:00");
        assert_eq!(end(cut(before, &current, Paris, now, true)), "2026-12-21T23:00:00+00:00", "journée entière");
        let past = range("2026-12-20", "2026-12-20");
        assert_eq!(end(cut(before, &past, Paris, now, false)), "2026-12-21T23:00:00+00:00", "période finie");
    }
}
