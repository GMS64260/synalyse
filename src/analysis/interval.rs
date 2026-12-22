//! Pas de temps d'une analyse : l'heure, le jour, la semaine (du lundi) ou le mois, à l'heure du site.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Interval {
    Hour,
    #[default]
    Day,
    /// Du lundi au dimanche.
    Week,
    Month,
}

impl Interval {
    /// Nom du pas, tel que l'écrivent l'API et `date_trunc` de PostgreSQL.
    pub fn name(self) -> &'static str {
        match self {
            Self::Hour => "hour",
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    /// Début du pas qui contient cet instant local.
    pub fn start(self, at: NaiveDateTime) -> NaiveDateTime {
        match self {
            Self::Hour => at.date().and_hms_opt(at.hour(), 0, 0).expect("heure pleine"),
            _ => self.start_day(at.date()).and_time(NaiveTime::MIN),
        }
    }

    /// Premier jour du pas qui contient ce jour ; lui-même pour l'heure et le jour.
    pub fn start_day(self, day: NaiveDate) -> NaiveDate {
        match self {
            Self::Hour | Self::Day => day,
            Self::Week => day - Duration::days(i64::from(day.weekday().num_days_from_monday())),
            Self::Month => day.with_day(1).expect("premier du mois"),
        }
    }

    /// Début du pas suivant.
    pub fn next(self, start: NaiveDateTime) -> NaiveDateTime {
        match self {
            Self::Hour => start + Duration::hours(1),
            Self::Day => start + Duration::days(1),
            Self::Week => start + Duration::days(7),
            // Un saut plus long que le mois, ramené à son premier jour.
            Self::Month => self.start(start + Duration::days(32)),
        }
    }

    /// Nombre de pas entiers entre deux débuts de pas ; en jours pour l'heure.
    pub fn index(self, first: NaiveDate, other: NaiveDate) -> i64 {
        match self {
            Self::Hour | Self::Day => (other - first).num_days(),
            Self::Week => (other - first).num_days() / 7,
            Self::Month => {
                i64::from(other.year() - first.year()) * 12 + i64::from(other.month()) - i64::from(first.month())
            }
        }
    }
}

/// Les pas d'une période, dans l'ordre : l'axe d'un graphique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Buckets {
    pub interval: Interval,
    pub starts: Vec<NaiveDateTime>,
    /// Rang des pas que la période ou l'instant présent coupe : leur valeur n'est pas entière.
    pub incomplete: Vec<usize>,
    /// Rang des pas qui n'ont pas eu lieu : à venir, ou heure que le passage à l'heure d'été saute. Leur valeur
    /// n'est pas zéro, elle n'existe pas.
    pub void: Vec<usize>,
}

impl Buckets {
    /// Pas de la période `from`-`to`, bornes comprises. L'heure que saute le passage à l'heure d'été garde sa
    /// place, sans quoi toutes les suivantes se compareraient à l'heure d'à côté.
    pub fn new(interval: Interval, from: NaiveDate, to: NaiveDate, tz: Tz, now: DateTime<Utc>) -> Self {
        let first = from.and_time(NaiveTime::MIN);
        let end = to.and_time(NaiveTime::MIN) + Duration::days(1);
        let now = now.with_timezone(&tz).naive_local();
        let (mut starts, mut incomplete, mut void) = (Vec::new(), Vec::new(), Vec::new());
        let mut start = interval.start(first);
        while start < end {
            let next = interval.next(start);
            let skipped = interval == Interval::Hour && tz.from_local_datetime(&start).earliest().is_none();
            if skipped || start > now {
                void.push(starts.len());
            } else if start < first || next > end || now < next {
                incomplete.push(starts.len());
            }
            starts.push(start);
            start = next;
        }
        Self { interval, starts, incomplete, void }
    }

    /// Rang d'un pas, d'après son début.
    pub fn rank(&self, start: NaiveDateTime) -> Option<usize> {
        self.starts.binary_search(&start).ok()
    }

    /// Libellés de l'axe : `2026-12-01`, ou `2026-12-01T13:00` au pas de l'heure.
    pub fn labels(&self) -> Vec<String> {
        let format = if self.interval == Interval::Hour { "%Y-%m-%dT%H:%M" } else { "%Y-%m-%d" };
        self.starts.iter().map(|start| start.format(format).to_string()).collect()
    }
}

#[cfg(test)]
mod tests {
    use chrono_tz::Europe::Paris;

    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn buckets(interval: Interval, from: &str, to: &str, now: &str) -> Buckets {
        Buckets::new(interval, day(from), day(to), Paris, now.parse().unwrap())
    }

    #[test]
    fn starts_and_ranks() {
        assert_eq!(Interval::Week.start_day(day("2026-11-26")), day("2026-11-23"), "jeudi → lundi");
        assert_eq!(Interval::Week.start_day(day("2026-11-23")), day("2026-11-23"));
        assert_eq!(Interval::Month.start_day(day("2026-11-26")), day("2026-11-01"));
        assert_eq!(Interval::Week.index(day("2026-11-02"), day("2026-11-23")), 3);
        assert_eq!(Interval::Month.index(day("2025-11-01"), day("2026-02-01")), 3);
        assert_eq!(Interval::Day.index(day("2026-11-02"), day("2026-11-05")), 3);
    }

    #[test]
    fn a_period_is_cut_into_whole_steps() {
        let later = "2027-06-01T10:00:00Z";
        let days = buckets(Interval::Day, "2026-12-30", "2027-01-02", later);
        assert_eq!(days.labels(), ["2026-12-30", "2026-12-31", "2027-01-01", "2027-01-02"]);
        assert_eq!(days.incomplete, [0usize; 0]);
        assert_eq!(days.rank("2027-01-01T00:00:00".parse().unwrap()), Some(2));
        assert_eq!(days.rank("2027-01-03T00:00:00".parse().unwrap()), None);

        // Du mercredi 2 au mardi 15 décembre : deux semaines entamées, une entière.
        let weeks = buckets(Interval::Week, "2026-12-02", "2026-12-15", later);
        assert_eq!(weeks.labels(), ["2026-11-30", "2026-12-07", "2026-12-14"]);
        assert_eq!(weeks.incomplete, [0, 2]);

        let months = buckets(Interval::Month, "2026-11-01", "2027-02-28", later);
        assert_eq!(months.labels(), ["2026-11-01", "2026-12-01", "2027-01-01", "2027-02-01"]);
        assert_eq!(months.incomplete, [0usize; 0]);
    }

    #[test]
    fn the_running_step_is_incomplete() {
        // Le 22 décembre à 11 h 30, heure de Paris.
        let now = "2026-12-22T10:30:00Z";
        let days = buckets(Interval::Day, "2026-12-20", "2026-12-22", now);
        assert_eq!((days.incomplete, days.void), (vec![2], vec![]));
        assert_eq!(buckets(Interval::Day, "2026-12-20", "2026-12-21", now).incomplete, [0usize; 0]);
        let hours = buckets(Interval::Hour, "2026-12-22", "2026-12-22", now);
        assert_eq!((hours.incomplete, hours.void), (vec![11], (12..24).collect()), "le reste du jour est à venir");
        assert_eq!(buckets(Interval::Month, "2026-12-01", "2026-12-31", now).incomplete, [0]);
        // À 23 h 30 UTC, le jour de Paris est déjà le lendemain.
        assert_eq!(buckets(Interval::Day, "2026-12-21", "2026-12-22", "2026-12-21T23:30:00Z").incomplete, [1]);
    }

    #[test]
    fn hours_follow_the_clock_changes() {
        let later = "2027-06-01T10:00:00Z";
        // Le 29 mars 2026, 2 h n'existe pas à Paris.
        let spring = buckets(Interval::Hour, "2026-03-29", "2026-03-29", later);
        assert_eq!((spring.starts.len(), spring.void), (24, vec![2]));
        // Le 25 octobre, 2 h existe deux fois : un seul pas les réunit.
        let autumn = buckets(Interval::Hour, "2026-10-25", "2026-10-25", later);
        assert_eq!((autumn.starts.len(), autumn.void), (24, vec![]));
    }
}
