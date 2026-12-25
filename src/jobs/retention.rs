//! Tâche `retention` : conservation des données d'audience, projet par projet (architecture § 3.9).
//!
//! Une étape agrège une journée locale expirée, puis supprime son détail (visites, leurs
//! événements et les événements sans visite), dans la même transaction. Quand il ne reste plus
//! de journée à archiver, les personnes inactives depuis la fin de la conservation sont purgées.

use std::collections::HashSet;

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use deadpool_postgres::Transaction;
use tokio_postgres::error::SqlState;

use super::{Next, Step};
use crate::error::AppError;
use crate::meta::{groups, persons};
use crate::store::pg::archive;
use crate::store::{ProjectScope, QueryContext, day_start};

/// Une visite est close quand sa dernière activité date de plus de 26 heures : 24 heures de
/// durée maximale, plus le retard d'un événement.
const CLOSED_AFTER_HOURS: i64 = 26;

/// `persons.last_seen` n'est avancé qu'une fois par heure au plus : une personne vue juste
/// avant la limite peut paraître plus ancienne d'une heure.
const LAST_SEEN_LAG_HOURS: i64 = 1;

/// Dernier jour local conservé : les jours antérieurs à `cutoff` sont expirés.
pub fn cutoff(now: DateTime<Utc>, tz: Tz, retention_days: i32) -> NaiveDate {
    now.with_timezone(&tz).date_naive() - chrono::Duration::days(i64::from(retention_days))
}

/// Limite d'activité des personnes à purger : début du jour `cutoff`, moins le retard possible
/// de `last_seen`.
pub fn inactive_before(cutoff: NaiveDate, tz: Tz) -> Option<DateTime<Utc>> {
    day_start(cutoff, tz).map(|start| start - chrono::Duration::hours(LAST_SEEN_LAG_HOURS))
}

/// Une étape pour un projet : une journée archivée, ou la purge des personnes inactives.
pub async fn step(tx: &Transaction<'_>, project: i64, now: DateTime<Utc>) -> Result<Step, AppError> {
    // Le verrou du projet exclut les imports datés pendant l'archivage (`sealed_days`).
    let row = tx
        .query_opt(
            "SELECT timezone, audience_retention_days, exempt_mode FROM projects WHERE id = $1
                FOR NO KEY UPDATE SKIP LOCKED",
            &[&project],
        )
        .await?;
    let Some(row) = row else {
        // Projet occupé par un import : revu dans une minute, sans compter un passage réussi.
        return Ok(Step { busy: true, ..Step::new(Next::After(chrono::Duration::minutes(1)), None) });
    };
    let timezone: String = row.get(0);
    let tz = timezone.parse::<Tz>().unwrap_or(chrono_tz::UTC);
    let cutoff = cutoff(now, tz, row.get(1));
    let closed = now - chrono::Duration::hours(CLOSED_AFTER_HOURS);
    let scope = QueryContext::new(ProjectScope { id: project, tz }, row.get(2));
    if let Some(day) = archive::next_day(&**tx, &scope, cutoff, closed).await? {
        let archived = archive::archive_day(&**tx, &scope, day).await?;
        if !archived.sessions && archived.events == 0 {
            // La journée reviendrait à chaque étape sans fin : on le dit plutôt que de tourner.
            return Err(AppError::Internal(format!(
                "projet {project} : journée {day} choisie, mais rien à archiver ni à purger (fuseau {})",
                tz.name()
            )));
        }
        let line = if archived.sessions {
            format!("retention : projet {project}, journée {day} archivée")
        } else {
            format!(
                "retention : projet {project}, journée {day} sans visite, {} événement(s) purgé(s)",
                archived.events
            )
        };
        return Ok(Step {
            archived_days: usize::from(archived.sessions),
            rows: archived.rows,
            ..Step::new(Next::Continue, Some(line))
        });
    }
    let purged = match inactive_before(cutoff, tz) {
        Some(before) => (
            persons::purge_inactive(&**tx, project, before).await?,
            groups::purge_inactive(&**tx, project, before).await?,
        ),
        None => (0, 0),
    };
    let line = (purged != (0, 0)).then(|| {
        let (people, groups) = purged;
        format!("retention : projet {project}, {people} personne(s) et {groups} groupe(s) sans visite purgé(s)")
    });
    Ok(Step::new(Next::Interval, line))
}

/// Jours déjà archivés parmi `days` : un import daté n'y écrit plus, pour ne pas compter deux
/// fois l'archive et le détail. Prend le verrou partagé du projet, que l'archivage tient en
/// exclusif : les deux ne se croisent pas.
///
/// Sans `wait` (import par l'API, écrit par le rédacteur partagé avec le direct), rien n'attend :
/// None si une étape de `retention` tient le projet. L'import Matomo, dans son propre processus,
/// attend. Projet supprimé entre-temps : [`AppError::NotFound`].
pub async fn sealed_days(
    tx: &Transaction<'_>,
    project: i64,
    days: &[NaiveDate],
    wait: bool,
) -> Result<Option<HashSet<NaiveDate>>, AppError> {
    let lock = if wait { "FOR SHARE" } else { "FOR SHARE NOWAIT" };
    let sql = format!("SELECT id FROM projects WHERE id = $1 AND archived_at IS NULL {lock}");
    match tx.query_opt(&sql, &[&project]).await {
        Ok(Some(_)) => {}
        Ok(None) => return Err(AppError::NotFound),
        Err(error) if error.code() == Some(&SqlState::LOCK_NOT_AVAILABLE) => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    Ok(Some(archive::archived_days(&**tx, project, days).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutoff_follows_the_project_day() {
        let now: DateTime<Utc> = "2026-12-05T23:30:00Z".parse().unwrap();
        let d = |s: &str| s.parse::<NaiveDate>().unwrap();
        assert_eq!(cutoff(now, chrono_tz::UTC, 2), d("2026-12-03"));
        // À Paris, il est déjà le 6 décembre.
        assert_eq!(cutoff(now, chrono_tz::Europe::Paris, 2), d("2026-12-04"));
    }

    #[test]
    fn inactive_persons_get_an_hour_of_margin() {
        let day = "2026-12-03".parse::<NaiveDate>().unwrap();
        let before = inactive_before(day, chrono_tz::UTC).unwrap();
        assert_eq!(before, "2026-12-02T23:00:00Z".parse::<DateTime<Utc>>().unwrap());
        let paris = inactive_before(day, chrono_tz::Europe::Paris).unwrap();
        assert_eq!(paris, "2026-12-02T22:00:00Z".parse::<DateTime<Utc>>().unwrap());
    }
}
