//! Cohortes d'un site : leurs règles ou leur liste, leur dernier calcul, et ce qui s'en sert.
//!
//! Leurs personnes sont rangées d'avance (`store::pg::members`). La tâche `cohorts` les recalcule chaque heure, et aussitôt
//! quand on le demande, chacune à son tour : en redemander une sans cesse ne retarde pas les autres. Quand une cohorte
//! change, celles qui la citent suivent.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tokio_postgres::{GenericClient, Row};

use crate::analysis::cohort::{MAX_DEPTH, Rules};
use crate::error::AppError;
use crate::jobs::{self, Task};
use crate::store::pg::members;

/// Cohortes d'un site, au plus.
pub const MAX_COHORTS: i64 = 200;
/// Délai entre deux calculs.
const EVERY_SECONDS: f64 = 3600.0;
/// Délai avant de reprendre un calcul qu'un conflit passager a arrêté.
const SOON_SECONDS: f64 = 60.0;

#[derive(Debug, Clone)]
pub struct Cohort {
    pub id: i64,
    pub name: String,
    pub note: String,
    /// None pour une liste, ou pour des règles qu'une version plus récente a écrites.
    pub rules: Option<Rules>,
    pub list: bool,
    pub people: i64,
    pub computed_at: Option<DateTime<Utc>>,
    /// Un calcul est demandé.
    pub pending: bool,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Colonnes d'une cohorte. Une liste se compte à la lecture : une personne effacée ou réunie à une autre en est déjà sortie.
/// Une cohorte à règles aussi, quand on la lit seule (`exact`) ; parmi les autres, son dernier calcul suffit.
fn columns(exact: bool) -> String {
    let counted = "(SELECT COUNT(*) FROM cohort_people m WHERE m.cohort_id = c.id)";
    let people =
        if exact { counted.into() } else { format!("CASE WHEN c.rules IS NULL THEN {counted} ELSE c.people END") };
    format!("c.id, c.name, c.note, c.rules, {people}, c.computed_at, c.asked, c.error, c.created_at, c.updated_at")
}

fn cohort(row: &Row) -> Cohort {
    let rules: Option<Value> = row.get(3);
    Cohort {
        id: row.get(0),
        name: row.get(1),
        note: row.get(2),
        list: rules.is_none(),
        rules: rules.and_then(|rules| serde_json::from_value(rules).ok()),
        people: row.get(4),
        computed_at: row.get(5),
        pending: row.get(6),
        error: row.get(7),
        created_at: row.get(8),
        updated_at: row.get(9),
    }
}

/// Cohortes d'un site, par nom.
pub async fn list(client: &impl GenericClient, project: i64) -> Result<Vec<Cohort>, AppError> {
    let text = format!("SELECT {} FROM cohorts c WHERE c.project_id = $1 ORDER BY lower(c.name), c.id", columns(false));
    Ok(client.query(&text, &[&project]).await?.iter().map(cohort).collect())
}

pub async fn get(client: &impl GenericClient, project: i64, id: i64) -> Result<Cohort, AppError> {
    let text = format!("SELECT {} FROM cohorts c WHERE c.project_id = $1 AND c.id = $2", columns(true));
    client.query_opt(&text, &[&project, &id]).await?.as_ref().map(cohort).ok_or(AppError::NotFound)
}

/// Un seul changement à la fois parmi les cohortes d'un site : deux d'entre elles ne se citent pas l'une l'autre.
pub async fn lock(client: &impl GenericClient, project: i64) -> Result<(), AppError> {
    client.execute("SELECT pg_advisory_xact_lock(hashtextextended('cohortes', $1))", &[&project]).await?;
    Ok(())
}

/// Numéro et nom des cohortes d'une personne.
pub async fn of_person(client: &impl GenericClient, project: i64, person: i64) -> Result<Vec<(i64, String)>, AppError> {
    let text = "SELECT c.id, c.name FROM cohort_people m JOIN cohorts c ON c.id = m.cohort_id
                 WHERE m.project_id = $1 AND m.person_id = $2 ORDER BY lower(c.name), c.id";
    Ok(client.query(text, &[&project, &person]).await?.iter().map(|row| (row.get(0), row.get(1))).collect())
}

/// Ce qu'une lecture trouve dans une cohorte.
#[derive(Debug, Clone)]
pub struct Content {
    pub id: i64,
    /// Édition de ses personnes ; None tant qu'aucun calcul n'a abouti.
    pub version: Option<i64>,
    /// Pourquoi, si l'on n'attend plus ce calcul.
    error: Option<String>,
}

/// Contenu de ces cohortes ; celles qui n'existent plus n'y sont pas.
pub async fn contents(client: &impl GenericClient, project: i64, ids: &[i64]) -> Result<Vec<Content>, AppError> {
    let text =
        "SELECT id, CASE WHEN computed_at IS NOT NULL THEN version END, CASE WHEN NOT asked THEN error END FROM cohorts
                 WHERE project_id = $1 AND id = ANY($2) ORDER BY id";
    let content = |row: &Row| Content { id: row.get(0), version: row.get(1), error: row.get(2) };
    Ok(client.query(text, &[&project, &ids]).await?.iter().map(content).collect())
}

/// Refuse de lire une cohorte dont les personnes n'ont jamais été connues : elle semblerait vide.
pub fn known(contents: &[Content]) -> Result<(), AppError> {
    let Some(one) = contents.iter().find(|one| one.version.is_none()) else { return Ok(()) };
    Err(match &one.error {
        Some(why) => AppError::bad(format!("Une cohorte à lire n'a encore jamais pu être calculée. {why}")),
        None => filling("Une cohorte à lire se calcule encore"),
    })
}

/// Retient une cohorte, le temps de copier ses personnes ; la refuse si elles n'ont jamais été connues, ou se rangent encore.
pub async fn hold(client: &impl GenericClient, project: i64, id: i64) -> Result<(), AppError> {
    let text = "SELECT moving IS NOT NULL FROM cohorts WHERE project_id = $1 AND id = $2 FOR SHARE";
    let moving: bool = client.query_opt(text, &[&project, &id]).await?.ok_or(AppError::NotFound)?.get(0);
    known(&contents(client, project, &[id]).await?)?;
    if moving { Err(filling("Cette cohorte se range encore")) } else { Ok(()) }
}

/// Refus passager : des personnes se rangent encore.
pub fn filling(what: &str) -> AppError {
    AppError::Unavailable { message: format!("{what} : réessayez dans quelques secondes."), retry_after: 5 }
}

/// Règles de chaque cohorte du site ; une liste n'en a pas.
pub async fn rules(client: &impl GenericClient, project: i64) -> Result<BTreeMap<i64, Option<Rules>>, AppError> {
    let rows = client.query("SELECT id, rules FROM cohorts WHERE project_id = $1", &[&project]).await?;
    let read = |row: &Row| row.get::<_, Option<Value>>(1).and_then(|rules| serde_json::from_value(rules).ok());
    Ok(rows.iter().map(|row| (row.get(0), read(row))).collect())
}

/// Refuse des règles qui citent une cohorte inconnue, tournent en rond, ou s'enchaînent trop loin. `id` : la cohorte
/// qu'elles définissent ; None si elle est à créer.
pub async fn nest(client: &impl GenericClient, project: i64, id: Option<i64>, new: &Rules) -> Result<(), AppError> {
    let cited = new.cohorts();
    if cited.is_empty() {
        return Ok(());
    }
    let known = rules(client, project).await?;
    if cited.iter().any(|one| !known.contains_key(one)) {
        return Err(AppError::bad("Une cohorte que citent ces règles n'existe pas sur ce site."));
    }
    let mut graph: BTreeMap<i64, BTreeSet<i64>> =
        known.into_iter().map(|(id, rules)| (id, rules.map(|rules| rules.cohorts()).unwrap_or_default())).collect();
    graph.insert(id.unwrap_or(0), cited);
    // Un tour complet dépasse la profondeur permise : les deux défauts se voient ensemble.
    if graph.keys().any(|one| depth(&graph, *one, 0) > MAX_DEPTH) {
        return Err(AppError::bad(format!(
            "{MAX_DEPTH} cohortes au plus se citent l'une l'autre, sans tourner en rond."
        )));
    }
    Ok(())
}

/// Combien de cohortes se suivent à partir de celle-ci, elle comprise.
fn depth(graph: &BTreeMap<i64, BTreeSet<i64>>, id: i64, above: usize) -> usize {
    if above > MAX_DEPTH {
        return above;
    }
    let below = graph.get(&id).into_iter().flatten().map(|one| depth(graph, *one, above + 1)).max();
    below.unwrap_or(above + 1)
}

/// Ce qu'une cohorte garde d'une demande.
pub struct Draft<'a> {
    pub name: &'a str,
    pub note: &'a str,
    /// None pour une liste.
    pub rules: Option<&'a Rules>,
}

pub async fn insert(
    client: &impl GenericClient,
    project: i64,
    draft: &Draft<'_>,
    user: Option<i64>,
) -> Result<i64, AppError> {
    let count: i64 = client.query_one("SELECT COUNT(*) FROM cohorts WHERE project_id = $1", &[&project]).await?.get(0);
    if count >= MAX_COHORTS {
        return Err(AppError::bad(format!("{MAX_COHORTS} cohortes au plus par site. Supprimez-en une d'abord.")));
    }
    let row = client
        .query_one(
            "INSERT INTO cohorts (project_id, name, note, rules, created_by) VALUES ($1, $2, $3, $4, $5) RETURNING id",
            &[&project, &draft.name, &draft.note, &draft.rules.map(|rules| json!(rules)), &user],
        )
        .await?;
    Ok(row.get(0))
}

/// Remplace le nom, la note et les règles. D'autres règles demandent un nouveau calcul.
pub async fn update(client: &impl GenericClient, id: i64, draft: &Draft<'_>) -> Result<(), AppError> {
    client
        .execute(
            "UPDATE cohorts
                SET name = $2, note = $3, rules = $4, updated_at = now(),
                    edition = edition + (rules IS DISTINCT FROM $4)::int,
                    asked = asked OR rules IS DISTINCT FROM $4,
                    due_at = CASE WHEN rules IS DISTINCT FROM $4 THEN LEAST(due_at, now()) ELSE due_at END
              WHERE id = $1",
            &[&id, &draft.name, &draft.note, &draft.rules.map(|rules| json!(rules))],
        )
        .await?;
    Ok(())
}

/// Ce que devient une cohorte dont on demande le calcul.
const ASKED: &str = "asked = true, due_at = LEAST(c.due_at, now()), edition = c.edition + 1";

/// Demande un calcul.
pub async fn ask(client: &impl GenericClient, id: i64) -> Result<(), AppError> {
    client.execute(&format!("UPDATE cohorts c SET {ASKED} WHERE c.id = $1"), &[&id]).await?;
    jobs::wake(client, Task::Cohorts).await
}

/// Beaucoup de personnes entrent dans une liste : la tâche de fond finit de les ranger.
pub async fn fill(client: &impl GenericClient, id: i64) -> Result<(), AppError> {
    client.execute("UPDATE cohorts SET asked = true, moving = edition, due_at = now() WHERE id = $1", &[&id]).await?;
    jobs::wake(client, Task::Cohorts).await
}

/// Les personnes d'une liste ont changé : ce qui la cite suit.
pub async fn listed(client: &impl GenericClient, project: i64, id: i64) -> Result<(), AppError> {
    client
        .execute(
            "UPDATE cohorts
                SET version = version + 1, computed_at = clock_timestamp(), updated_at = now(), asked = false, moving = NULL
              WHERE id = $1",
            &[&id],
        )
        .await?;
    follow(client, project, id).await?;
    jobs::wake(client, Task::Cohorts).await
}

/// Condition SQL : les règles de `c` citent la cohorte `$2`.
const CITES: &str = "c.rules @> jsonb_build_object('groups', jsonb_build_array(jsonb_build_object('rules',
                         jsonb_build_array(jsonb_build_object('kind', 'cohort', 'cohort', $2::int8)))))";

/// Demande le calcul de celles qui citent celle-ci.
async fn follow(client: &impl GenericClient, project: i64, id: i64) -> Result<(), AppError> {
    let text = format!("UPDATE cohorts c SET {ASKED} WHERE c.project_id = $1 AND {CITES}");
    client.execute(&text, &[&project, &id]).await?;
    Ok(())
}

/// Ce qui se sert d'une cohorte.
pub struct Uses {
    /// Cohortes qui la citent : numéro et nom.
    pub cohorts: Vec<(i64, String)>,
    /// Analyses et tableaux de bord dont une condition ou la répartition la lit.
    pub insights: i64,
    pub dashboards: i64,
}

pub async fn uses(client: &impl GenericClient, project: i64, id: i64) -> Result<Uses, AppError> {
    let text =
        format!("SELECT c.id, c.name FROM cohorts c WHERE c.project_id = $1 AND {CITES} ORDER BY lower(c.name), c.id");
    let cohorts = client.query(&text, &[&project, &id]).await?;
    let read = |column: &str| {
        format!(
            "jsonb_path_exists({column}, '$.** ? (@.on == \"cohort\" && @.key == $key)', jsonb_build_object('key', $2::int8::text))"
        )
    };
    let text = format!(
        "SELECT (SELECT COUNT(*) FROM insights i WHERE i.project_id = $1 AND i.deleted_at IS NULL AND {}),
                (SELECT COUNT(*) FROM dashboards d WHERE d.project_id = $1 AND d.deleted_at IS NULL AND {})",
        read("i.query"),
        read("d.content")
    );
    let row = client.query_one(&text, &[&project, &id]).await?;
    Ok(Uses {
        cohorts: cohorts.iter().map(|row| (row.get(0), row.get(1))).collect(),
        insights: row.get(0),
        dashboards: row.get(1),
    })
}

/// Cohorte à calculer, ou à finir de ranger.
pub struct Due {
    pub id: i64,
    pub project: i64,
    pub timezone: String,
    /// None : une liste, dont les personnes se rangent encore.
    pub rules: Option<Value>,
    /// Ses personnes sont choisies : il ne reste qu'à les ranger.
    pub chosen: bool,
    /// Aucun calcul n'a encore abouti.
    first: bool,
    edition: i64,
}

/// La plus en retard ; ou le délai jusqu'à la prochaine. Un site sans bandeau n'en a pas.
pub async fn due(client: &impl GenericClient) -> Result<Result<Due, Option<chrono::Duration>>, AppError> {
    let row = client
        .query_opt(
            "SELECT c.id, c.project_id, p.timezone, c.rules, c.rules IS NULL OR c.moving IS NOT DISTINCT FROM c.edition,
                    c.computed_at IS NULL, c.edition, extract(epoch FROM c.due_at - clock_timestamp())::float8
               FROM cohorts c JOIN projects p ON p.id = c.project_id
              WHERE p.archived_at IS NULL AND NOT p.exempt_mode AND (c.rules IS NOT NULL OR c.moving IS NOT NULL)
              ORDER BY c.due_at, c.id LIMIT 1",
            &[],
        )
        .await?;
    let Some(row) = row else { return Ok(Err(None)) };
    let left: f64 = row.get(7);
    if left > 0.0 {
        return Ok(Err(Some(chrono::Duration::seconds(left as i64 + 1))));
    }
    let (id, project, timezone, rules) = (row.get(0), row.get(1), row.get(2), row.get(3));
    Ok(Ok(Due { id, project, timezone, rules, chosen: row.get(4), first: row.get(5), edition: row.get(6) }))
}

/// Ses personnes sont choisies, et trop nombreuses à changer pour se ranger en une fois.
pub async fn moving(client: &impl GenericClient, due: &Due) -> Result<(), AppError> {
    client.execute("UPDATE cohorts SET moving = $2 WHERE id = $1", &[&due.id, &due.edition]).await?;
    Ok(())
}

/// Fin d'un calcul abouti. `changed` : des personnes y sont entrées ou en sont sorties. Redemandé entre-temps, il reprend
/// après les autres.
pub async fn computed(client: &impl GenericClient, due: &Due, changed: bool) -> Result<(), AppError> {
    let people = members::count(client, due.id).await?;
    client
        .execute(
            "UPDATE cohorts
                SET people = $2, version = version + ($3 OR computed_at IS NULL)::int, computed_at = clock_timestamp(),
                    error = NULL, moving = NULL, asked = edition <> $4,
                    due_at = clock_timestamp() + make_interval(secs => CASE WHEN edition = $4 THEN $5::float8 ELSE 0 END)
              WHERE id = $1",
            &[&due.id, &people, &changed, &due.edition, &EVERY_SECONDS],
        )
        .await?;
    // Celles qui la citent attendaient son premier calcul, même s'il ne réunit personne.
    if changed || due.first { follow(client, due.project, due.id).await } else { Ok(()) }
}

/// Fin d'un calcul manqué : la cohorte garde ses personnes d'avant. Sans `why`, un conflit passager : il reprend vite. Sinon il
/// repart de zéro ; une liste, elle, garde ce qu'il lui reste à ranger, et l'attend toujours.
pub async fn failed(client: &impl GenericClient, due: &Due, why: Option<&str>) -> Result<(), AppError> {
    let rest = if why.is_some() { EVERY_SECONDS } else { SOON_SECONDS };
    client
        .execute(
            "UPDATE cohorts
                SET error = COALESCE($2, error), asked = asked AND (edition <> $3 OR $2 IS NULL OR rules IS NULL),
                    moving = CASE WHEN $2 IS NULL OR rules IS NULL THEN moving END,
                    due_at = clock_timestamp() + make_interval(secs => CASE WHEN edition = $3 THEN $4::float8 ELSE 0 END)
              WHERE id = $1",
            &[&due.id, &why, &due.edition, &rest],
        )
        .await?;
    Ok(())
}

/// Une personne réunie à une autre lui laisse sa place dans ses cohortes.
pub async fn hand_over(client: &impl GenericClient, project: i64, from: i64, into: i64) -> Result<(), AppError> {
    client
        .execute(
            "INSERT INTO cohort_people (cohort_id, project_id, person_id)
             SELECT cohort_id, project_id, $3 FROM cohort_people WHERE project_id = $1 AND person_id = $2
             ON CONFLICT DO NOTHING",
            &[&project, &from, &into],
        )
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chains_are_short_and_never_loop() {
        let graph = |links: &[(i64, &[i64])]| -> BTreeMap<i64, BTreeSet<i64>> {
            links.iter().map(|(id, cited)| (*id, cited.iter().copied().collect())).collect()
        };
        let three = graph(&[(1, &[2]), (2, &[3]), (3, &[]), (4, &[1])]);
        assert_eq!([3, 2, 1, 4].map(|id| depth(&three, id, 0)), [1, 2, 3, 4]);
        for loops in [graph(&[(1, &[1])]), graph(&[(1, &[2]), (2, &[1])])] {
            assert!(depth(&loops, 1, 0) > MAX_DEPTH);
        }
    }
}
