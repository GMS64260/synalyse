//! Vérification d'une base, notamment après une restauration (`synalyse migrate verify`).
//!
//! Une sauvegarde (`bin/backup`) copie la base par `pg_dump --no-unlogged-table-data`, puis le
//! dossier `SYNALYSE_DATA_DIR`. Après la restauration et `synalyse migrate`, cette vérification
//! dit si l'instance peut repartir : schéma à jour, table du sel du jour toujours UNLOGGED (vide
//! après restauration : le sel du jour se recrée à la première visite), partitions du mois courant et des
//! deux suivants, fichier de chaque enregistrement présent. Elle compte aussi les lignes des
//! tables principales, à comparer avec la base d'origine.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use crate::db::{month_of, next_month};
use crate::error::AppError;
use crate::recording;
use crate::store::pg::partitions;

/// Tables comptées, dans l'ordre du rapport.
const COUNTED: [(&str, &str); 9] = [
    ("organizations", "organisations"),
    ("users", "comptes"),
    ("projects", "projets"),
    ("api_tokens", "jetons"),
    ("persons", "personnes"),
    ("sessions", "visites"),
    ("events", "événements"),
    ("recordings", "enregistrements"),
    ("audit_log", "entrées du journal"),
];

/// Bilan : lignes à afficher, avertissements, et erreurs qui font échouer la commande.
#[derive(Debug, Default)]
pub struct Report {
    pub lines: Vec<String>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

pub async fn check(client: &tokio_postgres::Client, data_dir: &Path, now: DateTime<Utc>) -> Result<Report, AppError> {
    let mut report = Report::default();
    match super::schema_problem(client).await? {
        Some(problem) => {
            report.errors.push(problem);
            // Sans schéma à jour, le reste ne se lit pas.
            return Ok(report);
        }
        None => report.lines.push("Schéma à jour.".into()),
    }

    let salts = client
        .query_one(
            "SELECT c.relpersistence::text, (SELECT count(*) FROM visitor_salts)::bigint
               FROM pg_class c WHERE c.oid = 'public.visitor_salts'::regclass",
            &[],
        )
        .await?;
    let (persistence, count): (String, i64) = (salts.get(0), salts.get(1));
    if persistence == "u" {
        report.lines.push(format!(
            "Sel du jour : table UNLOGGED, {count} sel(s) ; une base restaurée n'en a aucun ; celui du jour, \
             commun à toute l'instance, se recrée à la première visite."
        ));
    } else {
        report.errors.push(format!(
            "la table visitor_salts n'est plus UNLOGGED (relpersistence « {persistence} ») : le sel du jour serait \
             copié par les sauvegardes et les répliques"
        ));
    }

    let current = month_of(now.date_naive());
    let months = [current, next_month(current), next_month(next_month(current))];
    let missing = partitions::missing(client, &months).await?;
    if missing.is_empty() {
        report.lines.push(format!("Partitions présentes de {} à {}.", fmt_month(months[0]), fmt_month(months[2])));
    } else {
        let list = missing.iter().map(|m| fmt_month(*m)).collect::<Vec<_>>().join(", ");
        report.errors.push(format!("partitions manquantes ({list}) : lancez « synalyse migrate »"));
    }

    let mut counts = Vec::new();
    for (table, label) in COUNTED {
        let n: i64 = client.query_one(&format!("SELECT count(*)::bigint FROM {table}"), &[]).await?.get(0);
        counts.push(format!("{label} {n}"));
    }
    report.lines.push(format!("Lignes : {}.", counts.join(", ")));

    // Le dossier doit porter la marque de cette base : sinon ce n'est pas le dossier restauré.
    let id = recording::instance_id(client).await?;
    match recording::read_mark(data_dir) {
        Ok(Some(mark)) if mark == id => report.lines.push("Dossier de données marqué pour cette base.".into()),
        Ok(Some(mark)) => report.warnings.push(format!(
            "SYNALYSE_DATA_DIR ({}) est marqué pour une autre base ({mark}, celle-ci : {id}) : est-ce bien le \
             dossier restauré ? La purge n'y effacera aucun fichier orphelin",
            data_dir.display()
        )),
        Ok(None) => report
            .lines
            .push("Dossier de données sans marque : la purge des enregistrements la posera si la base en connaît au moins la moitié des fichiers.".into()),
        Err(e) => report.warnings.push(format!("marque du dossier de données illisible : {e}")),
    }

    let rows = client.query("SELECT project_id, id FROM recordings", &[]).await?;
    let known: HashSet<(i64, String)> = rows.iter().map(|r| (r.get(0), r.get(1))).collect();
    let wanted: Vec<PathBuf> = known.iter().map(|(project, id)| recording::file_path(data_dir, *project, id)).collect();
    let total = wanted.len();
    let dir = data_dir.to_path_buf();
    let (missing, on_disk) =
        tokio::task::spawn_blocking(move || (missing_files(&wanted), recording::files_on_disk(&dir)))
            .await
            .map_err(|e| AppError::Internal(format!("lecture du dossier de données : {e}")))?;
    let on_disk = on_disk.map_err(|e| AppError::Internal(format!("lecture du dossier de données : {e}")))?;
    let orphans = on_disk.iter().filter(|(project, id, _)| !known.contains(&(*project, id.clone()))).count();
    if orphans > 0 {
        // Un enregistrement commencé entre la copie de la base et celle du dossier a son fichier,
        // pas sa ligne : la purge des enregistrements l'efface au bout d'un jour.
        report.warnings.push(format!(
            "{orphans} fichier(s) d'enregistrement sans ligne dans la base : la tâche recordings_purge les efface \
             un jour après leur dernière écriture"
        ));
    }
    report.lines.push(format!(
        "Fichiers des enregistrements dans {} : {} présent(s), {} manquant(s).",
        data_dir.display(),
        total - missing.len(),
        missing.len()
    ));
    if !missing.is_empty() {
        // Un enregistrement supprimé entre la copie de la base et celle du dossier laisse sa ligne
        // sans fichier : il ne se rejoue plus, le reste de l'instance n'en souffre pas.
        let first = missing.iter().take(3).map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ");
        report.warnings.push(format!(
            "{} enregistrement(s) sans fichier (par exemple {first}) : SYNALYSE_DATA_DIR est-il celui de la \
             sauvegarde ? Un enregistrement supprimé pendant la sauvegarde laisse aussi une ligne sans fichier",
            missing.len()
        ));
    }
    Ok(report)
}

fn fmt_month(month: chrono::NaiveDate) -> String {
    month.format("%Y-%m").to_string()
}

/// Fichiers attendus absents du disque.
fn missing_files(wanted: &[PathBuf]) -> Vec<PathBuf> {
    wanted.iter().filter(|path| !path.is_file()).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_recording_files_are_listed() {
        let dir = std::env::temp_dir().join(format!("synalyse-verif-{}", std::process::id()));
        let present = recording::file_path(&dir, 3, "0123456789abcdef");
        std::fs::create_dir_all(present.parent().unwrap()).unwrap();
        std::fs::write(&present, b"x").unwrap();
        let absent = recording::file_path(&dir, 3, "fedcba9876543210");
        assert_eq!(missing_files(&[present.clone(), absent.clone()]), vec![absent]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
