//! Connexion PostgreSQL et calendrier des partitions mensuelles.
//! Les migrations et les partitions passent par la connexion propriétaire (`crate::maint`).

use chrono::{Datelike, NaiveDate};
use deadpool_postgres::{Manager, ManagerConfig, Pool, RecyclingMethod};
use tokio_postgres::NoTls;

/// Ouvre un pool. `application` nomme les connexions dans `pg_stat_activity`.
pub fn connect(database_url: &str, max_size: usize, application: &str) -> Result<Pool, String> {
    let mut config: tokio_postgres::Config =
        database_url.parse().map_err(|_| "adresse de base de données invalide".to_string())?;
    // Les « CREATE … IF NOT EXISTS » des migrations et des partitions n'ont pas à remplir le journal.
    config.options("-c client_min_messages=warning");
    config.application_name(application);
    let manager = Manager::from_config(config, NoTls, ManagerConfig { recycling_method: RecyclingMethod::Fast });
    // Délai d'attente d'une connexion : une base saturée donne une erreur, pas un serveur figé.
    Pool::builder(manager)
        .max_size(max_size)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .wait_timeout(Some(std::time::Duration::from_secs(5)))
        .build()
        .map_err(|e| e.to_string())
}

/// Utilisateur PostgreSQL d'une adresse de connexion.
pub fn user_of(database_url: &str) -> Option<String> {
    database_url.parse::<tokio_postgres::Config>().ok()?.get_user().map(str::to_string)
}

/// Premier jour du mois d'une date.
pub fn month_of(day: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(day.year(), day.month(), 1).expect("premier du mois")
}

pub fn next_month(month: NaiveDate) -> NaiveDate {
    if month.month() == 12 {
        NaiveDate::from_ymd_opt(month.year() + 1, 1, 1).expect("janvier")
    } else {
        NaiveDate::from_ymd_opt(month.year(), month.month() + 1, 1).expect("mois suivant")
    }
}

/// Mois (premier jour, UTC) de `first` à `last` compris.
pub fn months_between(first: NaiveDate, last: NaiveDate) -> Vec<NaiveDate> {
    let mut months = Vec::new();
    let mut month = month_of(first);
    while month <= last {
        months.push(month);
        month = next_month(month);
    }
    months
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_boundaries() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        assert_eq!(month_of(d), NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        assert_eq!(next_month(month_of(d)), NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
        let f = NaiveDate::from_ymd_opt(2028, 2, 29).unwrap();
        assert_eq!(next_month(month_of(f)), NaiveDate::from_ymd_opt(2028, 3, 1).unwrap());
    }

    #[test]
    fn months_cover_the_span() {
        let d = |s: &str| s.parse::<NaiveDate>().unwrap();
        assert_eq!(
            months_between(d("2026-11-30"), d("2027-01-02")),
            [d("2026-11-01"), d("2026-12-01"), d("2027-01-01")]
        );
        assert_eq!(months_between(d("2026-11-03"), d("2026-11-04")), [d("2026-11-01")]);
        assert!(months_between(d("2026-12-01"), d("2026-11-30")).is_empty());
    }

    #[test]
    fn users_of_connection_urls() {
        assert_eq!(user_of("postgres://synalyse_app:x@db/synalyse").as_deref(), Some("synalyse_app"));
        assert_eq!(user_of("host=db user=proprietaire dbname=synalyse").as_deref(), Some("proprietaire"));
        assert_eq!(user_of("pas une adresse"), None);
    }
}
