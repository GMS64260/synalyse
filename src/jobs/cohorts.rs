//! Tâche `cohorts` : personnes de chaque cohorte (`crate::meta::cohorts`), une cohorte à la fois.
//!
//! Une étape choisit ses personnes et en range un paquet, qu'elle valide aussitôt ; s'il en reste, les suivantes finissent.
//! Une réunion ou un effacement n'attend ainsi jamais que quelques milliers de fiches.

use chrono::{DateTime, Utc};
use deadpool_postgres::Transaction;
use tokio_postgres::error::SqlState;

use super::{LOOK, Next, Step};
use crate::analysis::cohort::Rules;
use crate::error::AppError;
use crate::meta::cohorts::{self, Due};
use crate::store::pg::members;
use crate::store::{ProjectScope, QueryContext};

/// Un calcul au plus.
const LONGEST: &str = "60s";

pub async fn step(tx: &Transaction<'_>, now: DateTime<Utc>) -> Result<Step, AppError> {
    let due = match cohorts::due(&**tx).await? {
        Ok(due) => due,
        Err(delay) => return Ok(Step::new(Next::After(delay.unwrap_or(LOOK).min(LOOK)), None)),
    };
    // Un calcul manqué n'arrête pas les suivants : la même étape note pourquoi.
    tx.batch_execute(&format!("SAVEPOINT cohort; SET LOCAL jit = off; SET LOCAL statement_timeout = '{LONGEST}'"))
        .await?;
    if let Err(error) = refresh(tx, &due, now).await {
        tx.batch_execute("ROLLBACK TO SAVEPOINT cohort").await?;
        cohorts::failed(&**tx, &due, reason(&error).as_deref()).await?;
        tracing::warn!(%error, cohort = due.id, "cohorte non calculée");
    }
    Ok(Step::new(Next::Continue, None))
}

/// Choisit ses personnes, si ce n'est pas fait, puis en range un paquet ; au dernier, le calcul a abouti.
async fn refresh(tx: &Transaction<'_>, due: &Due, now: DateTime<Utc>) -> Result<(), AppError> {
    if !due.chosen {
        choose(tx, due, now).await?;
    }
    let pack = members::settle(&**tx, due.project, due.id).await?;
    if pack.more {
        return cohorts::moving(&**tx, due).await;
    }
    cohorts::computed(&**tx, due, due.chosen || pack.came + pack.left > 0).await
}

/// Écrit qui doit entrer dans la cohorte, et qui doit en sortir.
async fn choose(tx: &Transaction<'_>, due: &Due, now: DateTime<Utc>) -> Result<(), AppError> {
    let rules: Rules = serde_json::from_value(due.rules.clone().unwrap_or_default())
        .map_err(|_| AppError::bad("Ces règles ont été écrites par une version plus récente de Synalyse."))?;
    let scope = ProjectScope { id: due.project, tz: due.timezone.parse().unwrap_or(chrono_tz::UTC) };
    let scope = QueryContext::new(scope, false);
    // Un rangement qu'un nouveau calcul remplace.
    members::forget(&**tx, due.id).await?;
    tx.batch_execute("SET LOCAL enable_nestloop = off").await?;
    let who = members::chosen(&**tx, &scope, &rules, now).await?;
    members::note(&**tx, due.id, who, true).await?;
    tx.batch_execute("SET LOCAL enable_nestloop = on").await?;
    Ok(())
}

/// Ce qu'en dit l'écran ; None pour un conflit passager.
fn reason(error: &AppError) -> Option<String> {
    let passing = [
        SqlState::T_R_DEADLOCK_DETECTED,
        SqlState::T_R_SERIALIZATION_FAILURE,
        SqlState::FOREIGN_KEY_VIOLATION,
        SqlState::LOCK_NOT_AVAILABLE,
    ];
    match error {
        AppError::BadRequest(why) => Some(why.clone()),
        AppError::Unavailable { .. } => None,
        AppError::Database { state: Some(state), .. } if passing.contains(state) => None,
        AppError::Database { state: Some(state), .. } if *state == SqlState::QUERY_CANCELED => {
            Some("Ce calcul dépasse une minute. Raccourcissez les périodes, ou retirez des règles.".into())
        }
        _ => Some("Ce calcul a échoué. Il reprendra dans une heure.".into()),
    }
}
