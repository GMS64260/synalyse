//! Tâche `projects_purge` : effacement des sites supprimés.
//!
//! Supprimer un site le ferme aussitôt (`projects.archived_at`) : plus rien n'y est reçu ni lu. Ses
//! données partent ensuite par étapes courtes : enregistrements, visites et événements, personnes,
//! archives, puis la ligne du projet, avec ses jetons, ses objectifs et ses entonnoirs. Tant qu'elle
//! est là, l'effacement n'est pas fini. Le journal d'audit garde la demande et la fin.

use std::path::Path;

use deadpool_postgres::Transaction;
use serde_json::json;

use super::{Next, Step};
use crate::audit;
use crate::error::AppError;
use crate::recording;
use crate::store::pg::erase;

/// Attente après la suppression : un serveur reçoit encore une minute pour un site qu'il tient en
/// mémoire, puis vide sa file d'écriture.
const DELAY_MINUTES: i32 = 5;
/// Enregistrements effacés par étape : autant de fichiers à retirer du disque.
const RECORDINGS_PER_STEP: i64 = 500;

/// Une étape : une tranche du plus ancien site supprimé.
pub async fn step(tx: &Transaction<'_>, data_dir: &Path) -> Result<Step, AppError> {
    let row = tx
        .query_opt(
            "SELECT id, org_id, name, archived_at < now() - make_interval(mins => $1) FROM projects
              WHERE archived_at IS NOT NULL ORDER BY archived_at, id LIMIT 1 FOR UPDATE",
            &[&DELAY_MINUTES],
        )
        .await?;
    let Some(row) = row else {
        return Ok(Step::new(Next::Interval, None));
    };
    if !row.get::<_, bool>(3) {
        return Ok(Step::new(Next::After(chrono::Duration::minutes(i64::from(DELAY_MINUTES))), None));
    }
    let (project, org, name): (i64, i64, String) = (row.get(0), row.get(1), row.get(2));

    let files = recording::of_project(&**tx, project, RECORDINGS_PER_STEP).await?;
    if !files.is_empty() {
        // Sans le dossier des serveurs qui les ont reçus, leurs fichiers resteraient pour toujours.
        let dir = data_dir.join("recordings");
        if !dir.is_dir() {
            return Err(AppError::Internal(format!(
                "dossier des enregistrements introuvable ({}) : l'effacement du projet {project} attend ; lancez la \
                 tâche avec le SYNALYSE_DATA_DIR des serveurs qui reçoivent les enregistrements",
                dir.display()
            )));
        }
        return Ok(Step { files, ..Step::new(Next::Continue, None) });
    }
    let rows = erase::chunk(&**tx, project).await?;
    if rows > 0 {
        return Ok(Step { rows, ..Step::new(Next::Continue, None) });
    }
    tx.execute("DELETE FROM job_state WHERE project_id = $1", &[&project]).await?;
    tx.execute("DELETE FROM projects WHERE id = $1", &[&project]).await?;
    let entry = audit::Entry::system("tâche projects_purge", "project.erase")
        .org(Some(org))
        .project(Some(project))
        .target("project", project)
        .after(json!({ "name": name }));
    audit::record(&**tx, entry).await?;
    // Son dossier d'enregistrements, vidé par les étapes précédentes ; sans effet s'il reste un fichier,
    // que `recordings_purge` efface comme orphelin.
    let _ = std::fs::remove_dir(data_dir.join("recordings").join(project.to_string()));
    Ok(Step::new(Next::Continue, Some(format!("projects_purge : projet {project} effacé"))))
}
