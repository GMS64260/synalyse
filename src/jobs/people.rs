//! Tâche `people_purge` : effacement des personnes (`crate::meta::erasures`), par étapes courtes.

use std::path::Path;
use std::time::{Duration, Instant};

use deadpool_postgres::Transaction;

use super::{LOOK, Next, Step};
use crate::error::AppError;
use crate::meta::erasures::{self, Due};
use crate::recording;
use crate::store::pg::erase;

/// Enregistrements effacés par étape : autant de fichiers à retirer du disque.
const RECORDINGS_PER_STEP: i64 = 500;

/// Une étape enchaîne les effacements pendant ce temps, ou jusqu'à ce nombre de lignes : une application qui ferme mille
/// comptes n'attend pas des heures.
const STEP_TIME: Duration = Duration::from_secs(2);
const ROWS_PER_STEP: u64 = 10_000;

/// Une étape : des tranches, un effacement après l'autre.
pub async fn step(tx: &Transaction<'_>, data_dir: &Path) -> Result<Step, AppError> {
    let started = Instant::now();
    let mut done = Step::new(Next::Continue, None);
    while started.elapsed() < STEP_TIME && done.rows < ROWS_PER_STEP && (done.files.len() as i64) < RECORDINGS_PER_STEP
    {
        match erasures::due(tx).await? {
            Ok(due) => slice(tx, &due, data_dir, &mut done).await?,
            Err(delay) => {
                done.next = Next::After(delay.unwrap_or(LOOK).min(LOOK));
                break;
            }
        }
    }
    Ok(done)
}

/// Une tranche d'un effacement, ou sa fin.
async fn slice(tx: &Transaction<'_>, due: &Due, data_dir: &Path, done: &mut Step) -> Result<(), AppError> {
    let files = recording::of_people(&**tx, due.project, &due.films, due.asked_at, RECORDINGS_PER_STEP).await?;
    if !files.is_empty() {
        recording::within_reach(data_dir)?;
        erasures::count(tx, due.id, 0, 0, files.len() as u64).await?;
        done.files.extend(files);
        return Ok(());
    }
    let (events, sessions) = erase::person_chunk(&**tx, due.project, &due.set).await?;
    if events + sessions > 0 {
        erasures::count(tx, due.id, events, sessions, 0).await?;
        done.rows += events + sessions;
        return Ok(());
    }
    erasures::finish(tx, due).await?;
    if !due.again {
        let line = format!("people_purge : une personne effacée du projet {}", due.project);
        done.line = Some(done.line.take().map_or(line.clone(), |lines| format!("{lines}\n{line}")));
    }
    Ok(())
}
