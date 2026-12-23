//! Effacer une personne : sa fiche et ses identifiants tout de suite, ses visites, ses événements et ses
//! enregistrements par étapes (tâche `people_purge`).
//!
//! Les journées déjà archivées ne tiennent que des nombres, sans personne : elles ne changent pas. Revenue après sa
//! demande, la personne est une inconnue, sous un numéro neuf : rien de ce qui lui arrive alors n'est effacé.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use deadpool_postgres::Transaction;
use tokio_postgres::GenericClient;

use super::persons;
use crate::error::AppError;
use crate::ingest::stable_visitor;
use crate::jobs::{self, Task};
use crate::store::pg::people::ActorSet;

/// Second passage, pour ce qui était encore en route à la demande : un navigateur hors ligne garde ses envois une
/// heure, et une base arrêtée laisse une file à écrire.
const SECOND_PASS_HOURS: i32 = 25;

/// Effacement demandé, tel que l'API le présente.
#[derive(Debug, Clone)]
pub struct Erasure {
    pub id: i64,
    pub asked_at: DateTime<Utc>,
    /// Instant où tout ce qui était écrit a été effacé.
    pub erased_at: Option<DateTime<Utc>>,
    pub events: i64,
    pub sessions: i64,
    pub recordings: i64,
}

const COLUMNS: &str = "id, asked_at, erased_at, events, sessions, recordings";

fn erasure(row: &tokio_postgres::Row) -> Erasure {
    Erasure {
        id: row.get(0),
        asked_at: row.get(1),
        erased_at: row.get(2),
        events: row.get(3),
        sessions: row.get(4),
        recordings: row.get(5),
    }
}

/// Demande la plus récente, parmi les effacements en cours, de chacun de ces auteurs (projet, [`persons::author`]). Ce
/// qu'il a fait avant ne s'écrit plus ; revenu ensuite, il s'ouvre sous un numéro que l'effacement ne connaît pas
/// ([`persons::taken`]).
pub async fn pending(
    tx: &Transaction<'_>,
    authors: &[(i64, i64)],
) -> Result<HashMap<(i64, i64), DateTime<Utc>>, AppError> {
    if authors.is_empty() {
        return Ok(HashMap::new());
    }
    let (projects, numbers): (Vec<i64>, Vec<i64>) = authors.iter().copied().unzip();
    let query = tx
        .prepare_cached(
            "SELECT project_id, number, max(asked_at) FROM person_erasure_numbers
               JOIN unnest($1::bigint[], $2::bigint[]) AS k(project_id, number) USING (project_id, number)
              GROUP BY 1, 2",
        )
        .await?;
    let rows = tx.query(&query, &[&projects, &numbers]).await?;
    Ok(rows.iter().map(|row| ((row.get(0), row.get(1)), row.get(2))).collect())
}

/// Fois où l'on suit un utilisateur dont la fiche est réunie à une autre pendant la demande.
const FOLLOWED: usize = 8;

/// Efface l'utilisateur que le site nomme ainsi ([`ask`]). Une réunion en cours finit d'abord : c'est la fiche gardée qui
/// part.
pub async fn ask_user(tx: &Transaction<'_>, project: i64, user: &str) -> Result<Erasure, AppError> {
    tx.batch_execute("SET LOCAL statement_timeout = '5s'").await?;
    let mut person = persons::find(&**tx, project, user, true).await?.ok_or(AppError::NotFound)?;
    for _ in 0..FOLLOWED {
        persons::lock(tx, project, &[person]).await?;
        let now = persons::find(&**tx, project, user, true).await?.ok_or(AppError::NotFound)?;
        if now == person {
            return ask(tx, project, person, true).await;
        }
        person = now;
    }
    Err(AppError::Moved)
}

/// Retire la fiche d'une personne, et inscrit le reste à effacer. Sous le verrou de la personne : un lot qui s'écrivait
/// a fini, le suivant ne la connaît plus. `user` : elle est désignée par un identifiant d'utilisateur, même si sa fiche ne
/// sait pas encore qu'elle en est un.
pub async fn ask(tx: &Transaction<'_>, project: i64, person: i64, user: bool) -> Result<Erasure, AppError> {
    tx.batch_execute("SET LOCAL statement_timeout = '5s'").await?;
    persons::lock(tx, project, &[person]).await?;
    let ActorSet { actors, visits } = persons::actor_set(&**tx, project, person).await?;
    // Ses identifiants s'oublient : seuls des numéros restent, le temps de l'effacement. Celui d'un consentement réuni ne
    // vaut pas pour l'utilisateur qui s'écrirait pareil : c'est quelqu'un d'autre. Celui d'un visiteur sans nom non plus.
    let named = "SELECT m.distinct_id, NOT m.joined AND (p.is_identified OR $3)
                   FROM person_distinct_ids m JOIN persons p ON p.project_id = m.project_id AND p.id = m.person_id
                  WHERE m.project_id = $1 AND m.person_id = $2";
    let named = tx.query(named, &[&project, &person, &user]).await?;
    let mut authors: Vec<i64> = Vec::with_capacity(named.len() * 3);
    let mut own: Vec<(i64, i64)> = Vec::with_capacity(named.len());
    for row in &named {
        let (distinct, user): (&str, bool) = (row.get(0), row.get(1));
        authors.push(persons::author(project, distinct, false));
        if user {
            authors.push(persons::author(project, distinct, true));
        }
        own.push((project, stable_visitor(project, distinct)));
    }
    if persons::remove(&**tx, project, &[person]).await? == 0 {
        return Err(AppError::NotFound);
    }
    // Le numéro que donne son identifiant n'est pas toujours celui de sa fiche. S'il n'est à personne, un enregistrement
    // d'avant la demande peut encore s'y ranger.
    let taken = persons::taken(&**tx, &own).await?;
    authors.extend(own.iter().filter(|one| !taken.contains(one)).map(|one| one.1));
    let (visit_actors, visit_ids): (Vec<i64>, Vec<i64>) = visits.into_iter().unzip();
    let row = tx
        .query_one(
            &format!(
                "INSERT INTO person_erasures (project_id, person_id, actors, visit_actors, visit_ids, authors, asked_at)
                 VALUES ($1, $2, $3, $4, $5, $6, clock_timestamp()) RETURNING {COLUMNS}"
            ),
            &[&project, &person, &actors, &visit_actors, &visit_ids, &authors],
        )
        .await?;
    tx.execute(
        "INSERT INTO person_erasure_numbers (project_id, number, erasure_id, asked_at)
         SELECT DISTINCT e.project_id, n, e.id, e.asked_at
           FROM person_erasures e, unnest(e.actors || e.authors) AS n WHERE e.id = $1",
        &[&row.get::<_, i64>(0)],
    )
    .await?;
    jobs::wake(&**tx, Task::PeoplePurge).await?;
    Ok(erasure(&row))
}

/// Derniers effacements d'un site, du plus récent au plus ancien.
pub async fn recent(client: &impl GenericClient, project: i64, limit: i64) -> Result<Vec<Erasure>, AppError> {
    let rows = client
        .query(
            &format!(
                "SELECT {COLUMNS} FROM person_erasures WHERE project_id = $1 ORDER BY asked_at DESC, id DESC LIMIT $2"
            ),
            &[&project, &limit],
        )
        .await?;
    Ok(rows.iter().map(erasure).collect())
}

/// Effacement à poursuivre.
pub struct Due {
    pub id: i64,
    pub project: i64,
    pub set: ActorSet,
    /// Numéros sous lesquels ses enregistrements peuvent être rangés.
    pub films: Vec<i64>,
    pub asked_at: DateTime<Utc>,
    /// Le second passage.
    pub again: bool,
}

/// L'effacement qui attend depuis le plus longtemps, ou le délai avant le prochain.
pub async fn due(tx: &Transaction<'_>) -> Result<Result<Due, Option<chrono::Duration>>, AppError> {
    let row = tx
        .query_opt(
            "SELECT id, project_id, actors, visit_actors, visit_ids, asked_at, erased_at IS NOT NULL,
                    due_at <= clock_timestamp(), extract(epoch FROM due_at - clock_timestamp())::float8, authors
               FROM person_erasures WHERE due_at IS NOT NULL ORDER BY due_at, id LIMIT 1 FOR UPDATE",
            &[],
        )
        .await?;
    let Some(row) = row else { return Ok(Err(None)) };
    if !row.get::<_, bool>(7) {
        return Ok(Err(Some(chrono::Duration::seconds(row.get::<_, f64>(8) as i64 + 1))));
    }
    let visits = row.get::<_, Vec<i64>>(3).into_iter().zip(row.get::<_, Vec<i64>>(4)).collect();
    let actors: Vec<i64> = row.get(2);
    let films = actors.iter().copied().chain(row.get::<_, Vec<i64>>(9)).collect();
    Ok(Ok(Due {
        id: row.get(0),
        project: row.get(1),
        set: ActorSet { actors, visits },
        films,
        asked_at: row.get(5),
        again: row.get(6),
    }))
}

/// Compte ce qu'une tranche a effacé, et passe son tour : une personne très active ne retient pas les autres.
pub async fn count(tx: &Transaction<'_>, id: i64, events: u64, sessions: u64, recordings: u64) -> Result<(), AppError> {
    let [events, sessions, recordings] = [events, sessions, recordings].map(|n| n as i64);
    tx.execute(
        "UPDATE person_erasures SET events = events + $2, sessions = sessions + $3, recordings = recordings + $4,
                due_at = clock_timestamp()
          WHERE id = $1",
        &[&id, &events, &sessions, &recordings],
    )
    .await?;
    Ok(())
}

/// Plus rien à effacer pour l'instant : le second passage est noté, ou l'effacement finit et ne désigne plus personne.
pub async fn finish(tx: &Transaction<'_>, due: &Due) -> Result<(), AppError> {
    if due.again {
        tx.execute(
            "UPDATE person_erasures
                SET due_at = NULL, person_id = 0, actors = '{}', visit_actors = '{}', visit_ids = '{}', authors = '{}'
              WHERE id = $1",
            &[&due.id],
        )
        .await?;
        tx.execute("DELETE FROM person_erasure_numbers WHERE erasure_id = $1", &[&due.id]).await?;
    } else {
        tx.execute(
            "UPDATE person_erasures SET erased_at = now(), due_at = asked_at + make_interval(hours => $2) WHERE id = $1",
            &[&due.id, &SECOND_PASS_HOURS],
        )
        .await?;
    }
    Ok(())
}
