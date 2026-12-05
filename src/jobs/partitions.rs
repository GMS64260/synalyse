//! Tâche `partitions` (architecture § 3.7) : tient les partitions mensuelles d'`events` et de
//! `sessions` de « maintenant moins la plus longue conservation de l'instance » à « maintenant
//! plus deux mois », plus les mois qu'un import a demandés depuis moins d'un jour.
//!
//! Elle tourne sous bail, par la connexion propriétaire, et chaque DDL sous `lock_timeout` : une
//! table mère occupée fait échouer l'opération, retentée au passage suivant. Un passage crée et
//! rattache d'abord (la fenêtre, puis les mois demandés), et ne retire qu'ensuite les mois
//! anciens : un détachement que bloque une requête longue ne retarde jamais une création. Chaque
//! opération échoue seule, sans arrêter les suivantes.
//!
//! Un mois ancien n'est supprimé que vide (la tâche `retention` l'a archivé), sous son verrou
//! consultatif exclusif, que les imports prennent en partagé. Une table détachée qui contient
//! encore des lignes est gardée. Une heure injectée ne retire jamais un mois que l'heure réelle
//! garde.

use std::collections::{BTreeSet, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use deadpool_postgres::Client;

use super::Lease;
use crate::db::{month_of, months_between, next_month};
use crate::error::AppError;
use crate::maint::DDL_LOCK_TIMEOUT;
use crate::store::pg::partitions::{self as store, Attachment, Found, Table};

/// Marge sous la plus longue conservation : fuseaux horaires et visites closes après 26 heures.
const MARGIN_DAYS: i64 = 3;
/// Une demande d'import protège son mois pendant un jour.
const REQUEST_HOURS: i64 = 24;
/// Mois demandés (hors fenêtre) créés au plus par passage ; les suivants attendent le passage
/// suivant, dix secondes plus tard.
const REQUESTS_PER_RUN: usize = 24;
/// Début de `job_state.last_error` quand un passage n'a pas pu créer ou rattacher un mois : les
/// demandes attendent alors le prochain passage prévu au lieu de relancer la tâche aussitôt. Une
/// suppression manquée ne retient pas les demandes.
pub const INCOMPLETE: &str = "mois non créés : ";

/// Premier mois accepté (bornes de l'import).
fn earliest() -> NaiveDate {
    NaiveDate::from_ymd_opt(2000, 1, 1).expect("janvier 2000")
}

/// Premier et dernier mois à tenir.
pub fn window(now: DateTime<Utc>, max_retention_days: Option<i64>) -> (NaiveDate, NaiveDate) {
    let days = max_retention_days.unwrap_or(0).max(0) + MARGIN_DAYS;
    let first = month_of((now - chrono::Duration::days(days)).date_naive());
    let last = next_month(next_month(month_of(now.date_naive())));
    (first.max(earliest()), last)
}

/// Mois demandés recevables, hors fenêtre : entre janvier 2000 et la fin de la fenêtre, du plus
/// ancien au plus récent.
fn receivable(requested: &[NaiveDate], window: (NaiveDate, NaiveDate)) -> Vec<NaiveDate> {
    let mut months: Vec<NaiveDate> =
        requested.iter().copied().filter(|m| *m >= earliest() && *m <= window.1 && *m < window.0).collect();
    months.sort();
    months.dedup();
    months
}

/// Ce qu'il faut faire d'une table d'un mois tenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fix {
    Create,
    Attach,
    /// Détachement interrompu d'un mois tenu : le terminer, puis rattacher la table.
    FinalizeAttach,
}

/// Opérations d'un passage.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Tables des mois tenus à créer ou à rattacher : la fenêtre d'abord, puis les mois demandés.
    pub ensure: Vec<(Table, NaiveDate, Fix)>,
    /// Détachements interrompus de mois qui ne sont plus tenus : à terminer, puis la table est
    /// supprimée si elle est vide.
    pub finalize: Vec<(Table, NaiveDate)>,
    /// Tables détachées de mois qui ne sont plus tenus : supprimées si elles sont vides.
    pub drop_detached: Vec<(Table, NaiveDate)>,
    /// Mois rattachés antérieurs à la fenêtre et non demandés, du plus ancien au plus récent :
    /// supprimés s'ils sont vides.
    pub drop_old: Vec<NaiveDate>,
}

/// Plan d'un passage, à partir du catalogue. `window` suit l'heure de travail (injectée ou non),
/// `real` l'heure réelle : un mois de l'une ou de l'autre n'est jamais retiré, seuls ceux de
/// `window` sont créés.
pub fn plan(
    found: &[Found],
    window: (NaiveDate, NaiveDate),
    real: (NaiveDate, NaiveDate),
    requested: &[NaiveDate],
) -> Plan {
    let state =
        |table: Table, month: NaiveDate| found.iter().find(|f| f.table == table && f.month == month).map(|f| f.state);
    let fixes = |month: NaiveDate| -> Vec<(Table, NaiveDate, Fix)> {
        Table::BOTH
            .into_iter()
            .filter_map(|table| {
                let fix = match state(table, month) {
                    Some(Attachment::Attached) => return None,
                    Some(Attachment::DetachPending) => Fix::FinalizeAttach,
                    Some(Attachment::Detached) => Fix::Attach,
                    None => Fix::Create,
                };
                Some((table, month, fix))
            })
            .collect()
    };
    let receivable = receivable(requested, window);
    let mut kept: BTreeSet<NaiveDate> = months_between(window.0, window.1).into_iter().collect();
    kept.extend(months_between(real.0, real.1));
    kept.extend(receivable.iter().copied());
    let protected: HashSet<NaiveDate> = requested.iter().copied().collect();

    let mut plan = Plan::default();
    for month in months_between(window.0, window.1) {
        plan.ensure.extend(fixes(month));
    }
    // Créations bornées, pas les mois tenus : les mois demandés déjà créés ne comptent pas.
    let mut created = 0;
    for month in receivable {
        if created == REQUESTS_PER_RUN {
            break;
        }
        let todo = fixes(month);
        if !todo.is_empty() {
            created += 1;
            plan.ensure.extend(todo);
        }
    }
    let mut old = BTreeSet::new();
    for f in found {
        if kept.contains(&f.month) {
            continue;
        }
        match f.state {
            Attachment::DetachPending => plan.finalize.push((f.table, f.month)),
            Attachment::Detached => plan.drop_detached.push((f.table, f.month)),
            Attachment::Attached if f.month < window.0 && !protected.contains(&f.month) => {
                old.insert(f.month);
            }
            // Mois futurs hors fenêtre (heure injectée, création à la main) : gardés.
            Attachment::Attached => {}
        }
    }
    plan.drop_old = old.into_iter().collect();
    plan
}

/// Vrai si un mois demandé depuis moins d'un jour, recevable, manque encore : la tâche n'attend
/// pas son heure pour le créer.
pub async fn pending(client: &Client, now: DateTime<Utc>) -> Result<bool, AppError> {
    let requested = store::requests(&***client, now - chrono::Duration::hours(REQUEST_HOURS)).await?;
    if requested.is_empty() {
        return Ok(false);
    }
    let (_, last) = window(now, None);
    let months: Vec<NaiveDate> = requested.into_iter().filter(|m| *m >= earliest() && *m <= last).collect();
    Ok(!store::missing(&***client, &months).await?.is_empty())
}

/// Bilan d'un passage.
#[derive(Debug, Default)]
pub struct Passage {
    /// Ce qui a été fait, ou gardé.
    pub lines: Vec<String>,
    /// Créations et rattachements manqués : la fenêtre ou un mois demandé manque encore.
    pub missed: Vec<String>,
    /// Suppressions manquées : retentées plus tard, sans retenir les créations.
    pub unremoved: Vec<String>,
}

/// Un passage : crée et rattache, puis, sauf `create_only` (migration), termine les détachements
/// interrompus et supprime les mois anciens. Une erreur n'arrête que son opération ; seul un bail
/// perdu arrête le passage.
pub async fn run(
    client: &mut Client,
    lease: &Lease,
    now: DateTime<Utc>,
    create_only: bool,
) -> Result<Passage, AppError> {
    lease.renew(client).await?;
    // DETACH … CONCURRENTLY ne tourne pas dans une transaction : délai de verrou de la session.
    client.batch_execute(&format!("SET lock_timeout = '{DDL_LOCK_TIMEOUT}'")).await?;
    let real_now: DateTime<Utc> = client.query_one("SELECT now()", &[]).await?.get(0);
    // Demandes du dernier jour, à l'heure réelle comme à l'heure injectée : une heure future ne
    // retire pas un mois qu'un import vient de demander.
    let since = now.min(real_now) - chrono::Duration::hours(REQUEST_HOURS);
    let requested = store::requests(&***client, since).await?;
    let max_retention = store::max_retention_days(&***client).await?;
    let plan = plan(
        &store::catalog(&***client).await?,
        window(now, max_retention),
        window(real_now, max_retention),
        &requested,
    );

    let mut passage = Passage::default();
    for (table, month, fix) in &plan.ensure {
        lease.renew(client).await?;
        let name = table.partition(*month);
        let result = match fix {
            Fix::Create => store::create(client, *table, *month).await.map(|()| "créée"),
            Fix::Attach => store::attach(client, *table, *month).await.map(|()| "rattachée"),
            Fix::FinalizeAttach => match store::finalize(client, *table, *month).await {
                Ok(()) => {
                    store::attach(client, *table, *month).await.map(|()| "rattachée (détachement interrompu terminé)")
                }
                Err(error) => Err(error),
            },
        };
        match result {
            Ok(what) => passage.lines.push(format!("partitions : {name} {what}")),
            Err(error) => passage.missed.push(error.to_string()),
        }
    }

    let mut dropped = Vec::new();
    if !create_only {
        remove(client, lease, &plan, &mut passage, &mut dropped).await?;
    }
    // Avec une heure injectée, seules les demandes antérieures à l'heure réelle moins un jour
    // sont oubliées, et celles des mois supprimés.
    store::forget_requests(&***client, since, &dropped).await?;
    Ok(passage)
}

/// Seconde moitié d'un passage : détachements interrompus, tables détachées, mois anciens.
async fn remove(
    client: &mut Client,
    lease: &Lease,
    plan: &Plan,
    passage: &mut Passage,
    dropped: &mut Vec<NaiveDate>,
) -> Result<(), AppError> {
    let mut detached = plan.drop_detached.clone();
    for (table, month) in &plan.finalize {
        lease.renew(client).await?;
        match store::finalize(client, *table, *month).await {
            Ok(()) => {
                passage.lines.push(format!("partitions : détachement de {} terminé", table.partition(*month)));
                detached.push((*table, *month));
            }
            Err(error) => passage.unremoved.push(error.to_string()),
        }
    }
    // Une table détachée n'est supprimée que vide : elle peut venir d'un exploitant (export,
    // restauration), et rien ne l'a archivée.
    for (table, month) in &detached {
        lease.renew(client).await?;
        let name = table.partition(*month);
        match store::is_empty(client, *table, *month).await {
            Ok(true) => match store::drop_detached(client, *table, *month).await {
                Ok(()) => passage.lines.push(format!("partitions : {name} supprimée (table détachée vide)")),
                Err(error) => passage.unremoved.push(error.to_string()),
            },
            Ok(false) => passage.lines.push(format!(
                "partitions : {name} gardée : table détachée qui contient des lignes, à examiner (elle n'est plus lue)"
            )),
            Err(error) => passage.unremoved.push(format!("lecture de {name} : {error}")),
        }
    }
    for month in &plan.drop_old {
        lease.renew(client).await?;
        let label = month.format("%Y-%m");
        match store::try_lock_month(client, *month).await {
            Ok(true) => {}
            Ok(false) => {
                passage.lines.push(format!("partitions : mois {label} gardé, un import y écrit"));
                continue;
            }
            Err(error) => {
                passage.unremoved.push(error.to_string());
                continue;
            }
        }
        let result = drop_month(client, lease, *month).await;
        store::unlock_month(client, *month).await?;
        match result? {
            Ok(Some(line)) => passage.lines.push(line),
            Ok(None) => {
                passage.lines.push(format!("partitions : mois {label} supprimé"));
                dropped.push(*month);
            }
            Err(error) => passage.unremoved.push(error),
        }
    }
    Ok(())
}

/// Supprime un mois antérieur à la fenêtre, seulement vide : détachement sans bloquer la table
/// mère, puis suppression de la table détachée. Sous le verrou exclusif du mois. Rend
/// `Ok(None)` si le mois est supprimé, `Ok(Some(ligne))` s'il est gardé, `Err(message)` si une
/// opération a échoué ; l'erreur extérieure est un bail perdu ou une connexion rompue.
async fn drop_month(
    client: &Client,
    lease: &Lease,
    month: NaiveDate,
) -> Result<Result<Option<String>, String>, AppError> {
    let catalog = store::catalog(&***client).await?;
    let attached: Vec<Table> = Table::BOTH
        .into_iter()
        .filter(|table| {
            catalog.iter().any(|f| f.table == *table && f.month == month && f.state == Attachment::Attached)
        })
        .collect();
    for table in &attached {
        match store::is_empty(client, *table, month).await {
            Ok(true) => {}
            Ok(false) => {
                return Ok(Ok(Some(format!(
                    "partitions : mois {} gardé, {} n'est pas vide (conservation pas encore passée)",
                    month.format("%Y-%m"),
                    table.name()
                ))));
            }
            Err(error) => return Ok(Err(format!("lecture de {} : {error}", table.partition(month)))),
        }
    }
    for table in &attached {
        lease.renew(client).await?;
        if let Err(error) = store::detach(client, *table, month).await {
            return Ok(Err(error.to_string()));
        }
        if let Err(error) = store::drop_detached(client, *table, month).await {
            return Ok(Err(error.to_string()));
        }
    }
    Ok(Ok(None))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn found(table: Table, month: &str, state: Attachment) -> Found {
        Found { table, month: d(month), state }
    }

    #[test]
    fn window_spans_the_longest_retention_and_two_months_ahead() {
        let now: DateTime<Utc> = "2026-12-05T10:00:00Z".parse().unwrap();
        assert_eq!(window(now, Some(395)), (d("2025-11-01"), d("2027-02-01")));
        assert_eq!(window(now, None), (d("2026-12-01"), d("2027-02-01")), "sans projet : le mois courant");
        let early: DateTime<Utc> = "2026-12-02T10:00:00Z".parse().unwrap();
        assert_eq!(window(early, None).0, d("2026-11-01"), "marge de trois jours");
        assert_eq!(window(now, Some(20_000)).0, d("2000-01-01"), "jamais avant 2000");
    }

    #[test]
    fn plan_creates_attaches_and_drops() {
        use Attachment::*;
        let window = (d("2026-11-01"), d("2027-01-01"));
        let catalog = [
            found(Table::Events, "2021-08-01", Attached),
            found(Table::Sessions, "2021-08-01", Attached),
            found(Table::Events, "2024-03-01", Attached),
            found(Table::Sessions, "2024-03-01", Attached),
            found(Table::Events, "2025-01-01", Detached),
            found(Table::Sessions, "2025-02-01", DetachPending),
            found(Table::Events, "2026-11-01", Attached),
            found(Table::Sessions, "2026-11-01", Detached),
            found(Table::Events, "2026-12-01", Attached),
            found(Table::Sessions, "2026-12-01", DetachPending),
            found(Table::Events, "2030-01-01", Attached),
            found(Table::Sessions, "2030-01-01", Attached),
        ];
        let requested = [d("2024-03-01"), d("2019-05-01"), d("1999-12-01"), d("2031-01-01")];
        let plan = plan(&catalog, window, window, &requested);
        assert_eq!(
            plan.ensure,
            [
                (Table::Sessions, d("2026-11-01"), Fix::Attach),
                (Table::Sessions, d("2026-12-01"), Fix::FinalizeAttach),
                (Table::Events, d("2027-01-01"), Fix::Create),
                (Table::Sessions, d("2027-01-01"), Fix::Create),
                (Table::Events, d("2019-05-01"), Fix::Create),
                (Table::Sessions, d("2019-05-01"), Fix::Create),
            ],
            "la fenêtre d'abord, puis les mois demandés recevables ; ni avant 2000 ni après la fenêtre"
        );
        assert_eq!(plan.finalize, [(Table::Sessions, d("2025-02-01"))]);
        assert_eq!(plan.drop_detached, [(Table::Events, d("2025-01-01"))]);
        assert_eq!(plan.drop_old, [d("2021-08-01")], "2024-03 est demandé, 2030-01 est futur");
    }

    #[test]
    fn a_complete_window_needs_nothing() {
        let window = (d("2026-11-01"), d("2026-12-01"));
        let catalog: Vec<Found> = ["2026-11-01", "2026-12-01"]
            .iter()
            .flat_map(|m| Table::BOTH.map(|t| found(t, m, Attachment::Attached)))
            .collect();
        assert_eq!(plan(&catalog, window, window, &[]), Plan::default());
    }

    #[test]
    fn requested_creations_are_bounded_not_the_kept_months() {
        let window = (d("2026-11-01"), d("2027-01-01"));
        let attached = |months: &[NaiveDate]| -> Vec<Found> {
            months
                .iter()
                .flat_map(|m| Table::BOTH.map(|t| Found { table: t, month: *m, state: Attachment::Attached }))
                .collect()
        };
        let mut catalog = attached(&months_between(window.0, window.1));
        let many = months_between(d("2001-01-01"), d("2010-12-01"));
        // Rien de créé : les 24 plus anciens d'abord.
        let first = plan(&catalog, window, window, &many);
        let creates: BTreeSet<NaiveDate> = first.ensure.iter().map(|(_, m, _)| *m).collect();
        assert_eq!(creates.len(), REQUESTS_PER_RUN);
        assert_eq!(creates.first(), Some(&d("2001-01-01")), "les plus anciens d'abord");
        // Les 24 premiers créés : le 25ᵉ l'est au passage suivant, et rien n'est supprimé.
        catalog.extend(attached(&many[..REQUESTS_PER_RUN]));
        let second = plan(&catalog, window, window, &many[..REQUESTS_PER_RUN + 1]);
        assert_eq!(
            second.ensure,
            [
                (Table::Events, many[REQUESTS_PER_RUN], Fix::Create),
                (Table::Sessions, many[REQUESTS_PER_RUN], Fix::Create)
            ]
        );
        assert!(second.drop_old.is_empty());
    }

    #[test]
    fn an_injected_hour_never_removes_what_the_real_hour_keeps() {
        use Attachment::*;
        // Heure injectée en 2030 : la fenêtre réelle (2026-11 à 2027-01) reste intacte.
        let injected = (d("2029-12-01"), d("2030-02-01"));
        let real = (d("2026-11-01"), d("2027-01-01"));
        let catalog = [
            found(Table::Events, "2026-10-01", Attached),
            found(Table::Sessions, "2026-10-01", Attached),
            found(Table::Events, "2026-11-01", Attached),
            found(Table::Sessions, "2026-11-01", Attached),
            found(Table::Events, "2026-12-01", Detached),
            found(Table::Sessions, "2026-12-01", Attached),
        ];
        let plan = plan(&catalog, injected, real, &[]);
        assert_eq!(plan.drop_old, [d("2026-10-01")]);
        assert!(plan.drop_detached.is_empty(), "la table détachée d'un mois réel n'est pas supprimée");
        assert!(plan.ensure.iter().all(|(_, m, _)| *m >= injected.0), "seule la fenêtre injectée est créée");
    }
}
