//! Groupes : ce à quoi des visiteurs appartiennent (une entreprise, un foyer, une école). Un projet en a cinq types au plus,
//! chacun à sa place dans les événements (`group_0` à `group_4`), créés la première fois que le site les nomme.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use deadpool_postgres::Transaction;
use serde::Serialize;
use serde_json::Value;
use tokio_postgres::{GenericClient, Row};

use super::persons::Change;
use crate::error::AppError;
use crate::ids;

/// Types de groupes d'un projet, au plus.
pub const TYPES: usize = 5;

/// Groupe d'un visiteur, tel que le site le nomme : la clé du type, et celle du groupe.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Group {
    pub kind: String,
    pub key: String,
}

/// Place d'un type dans les événements. Rendue par un type puis reprise, elle n'est plus la même : `since` dit depuis quand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub rank: usize,
    pub since: Option<DateTime<Utc>>,
}

impl Group {
    /// Son numéro, dans les événements et pour sa fiche. Un type retiré puis renvoyé repart de zéro : ses groupes en ont
    /// d'autres, et ce qui est écrit sous les anciens n'est plus à personne.
    pub fn number(&self, project: i64, place: Place) -> i64 {
        let since = place.since.map_or(0, |since| since.timestamp_micros());
        ids::hash_to_id(&[
            b"group",
            &project.to_be_bytes(),
            &place.rank.to_be_bytes(),
            &since.to_be_bytes(),
            self.kind.as_bytes(),
            self.key.as_bytes(),
        ])
    }
}

/// Type de groupe d'un projet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Kind {
    pub key: String,
    /// Nom affiché ; vide : la clé.
    pub name: String,
    pub place: usize,
    /// Un autre type a rendu cette place à cet instant : des événements d'avant portent encore ses groupes.
    pub since: Option<DateTime<Utc>>,
}

/// Types de groupes du projet, par place.
pub async fn kinds(client: &impl GenericClient, project: i64) -> Result<Vec<Kind>, AppError> {
    let rows = client
        .query(
            "SELECT key, name, idx, NULLIF(since, '-infinity') FROM group_types
              WHERE project_id = $1 AND key IS NOT NULL ORDER BY idx",
            &[&project],
        )
        .await?;
    let kind =
        |row: &Row| Kind { key: row.get(0), name: row.get(1), place: row.get::<_, i16>(2) as usize, since: row.get(3) };
    Ok(rows.iter().map(kind).collect())
}

/// Place d'un type, par projet et par clé.
pub type Places = HashMap<(i64, String), Place>;

/// Places de ces types (triés, sans doublon), qui restent les leurs jusqu'à la fin de la transaction. Un type nouveau prend
/// une place libre, une qui n'a jamais servi d'abord ; quand il n'y en a plus, il n'est pas rendu.
pub async fn places(tx: &Transaction<'_>, wanted: &[(i64, &str)]) -> Result<Places, AppError> {
    let mut places = held(tx, wanted).await?;
    let missing = |places: &Places| -> Vec<(i64, &str)> {
        wanted.iter().filter(|(project, key)| !places.contains_key(&(*project, key.to_string()))).copied().collect()
    };
    if missing(&places).is_empty() {
        return Ok(places);
    }
    let mut projects: Vec<i64> = missing(&places).iter().map(|(project, _)| *project).collect();
    projects.dedup();
    // Un site dont les places sont prises n'attend rien : sa clé d'envoi est publique, et un type inventé à chaque message
    // ferait la queue devant tous les autres.
    let mut full = full(tx, &projects).await?;
    // Un type à la fois se crée dans un projet : deux rédacteurs ne lui donnent pas deux places. Les projets sont triés.
    projects.retain(|project| !full.contains(project));
    if projects.is_empty() {
        return Ok(places);
    }
    for project in projects {
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&creation_lock(project)]).await?;
    }
    places = held(tx, wanted).await?;
    for (project, key) in missing(&places) {
        if full.contains(&project) {
            continue;
        }
        let row = tx
            .query_opt(
                "INSERT INTO group_types AS t (project_id, idx, key)
                 SELECT $1, free.idx, $2 FROM generate_series(0, 4) AS free(idx)
                   LEFT JOIN group_types held ON held.project_id = $1 AND held.idx = free.idx
                  WHERE held.key IS NULL AND EXISTS (SELECT 1 FROM projects WHERE id = $1)
                  ORDER BY held.idx IS NOT NULL, free.idx LIMIT 1
                 ON CONFLICT (project_id, idx) DO UPDATE SET key = EXCLUDED.key, name = ''
                 RETURNING idx, NULLIF(since, '-infinity')",
                &[&project, &key],
            )
            .await?;
        match row {
            Some(row) => {
                places.insert((project, key.to_string()), place(&row, 0));
            }
            // Ses autres types n'en auront pas non plus.
            None => {
                full.insert(project);
            }
        }
    }
    Ok(places)
}

/// Une place, à partir de cette colonne.
fn place(row: &Row, at: usize) -> Place {
    Place { rank: row.get::<_, i16>(at) as usize, since: row.get(at + 1) }
}

/// Parmi ces projets, ceux qui n'ont plus de place pour un type.
async fn full(tx: &Transaction<'_>, projects: &[i64]) -> Result<HashSet<i64>, AppError> {
    let read = tx
        .prepare_cached(
            "SELECT project_id FROM group_types WHERE project_id = ANY($1) AND key IS NOT NULL
              GROUP BY project_id HAVING COUNT(*) >= $2",
        )
        .await?;
    let rows = tx.query(&read, &[&projects, &(TYPES as i64)]).await?;
    Ok(rows.iter().map(|row| row.get(0)).collect())
}

/// Verrou sous lequel un projet reçoit un type de plus.
fn creation_lock(project: i64) -> i64 {
    ids::hash_to_id(&[b"synalyse:group-types", &project.to_be_bytes()])
}

/// Places déjà données à ces types.
async fn held(tx: &Transaction<'_>, wanted: &[(i64, &str)]) -> Result<Places, AppError> {
    let project: Vec<i64> = wanted.iter().map(|(project, _)| *project).collect();
    let key: Vec<&str> = wanted.iter().map(|(_, key)| *key).collect();
    let read = tx
        .prepare_cached(
            "SELECT t.project_id, t.key, t.idx, NULLIF(t.since, '-infinity') FROM group_types t
               JOIN unnest($1::bigint[], $2::text[]) AS w(project_id, key) USING (project_id, key)
              ORDER BY 1, 3 FOR KEY SHARE OF t",
        )
        .await?;
    let rows = tx.query(&read, &[&project, &key]).await?;
    Ok(rows.iter().map(|row| ((row.get(0), row.get(1)), place(row, 2))).collect())
}

/// Ce qu'un lot apporte à la fiche d'un groupe.
#[derive(Debug, Clone)]
pub struct Seen {
    pub place: usize,
    pub key: String,
    /// Changements pliés dans l'ordre du lot.
    pub change: Change,
    /// Absent si le lot n'a de lui que des messages : personne n'y a rien fait.
    pub first: Option<DateTime<Utc>>,
    pub last: DateTime<Utc>,
}

/// Crée ou met à jour les fiches de groupes, triées par numéro. Comme pour une personne, une fiche n'est réécrite que si
/// quelque chose y change vraiment : ses propriétés, sa première fois qui recule, ou une heure de plus depuis la dernière.
/// Une fiche supprimée retrouve sa clé.
pub async fn upsert(tx: &Transaction<'_>, seen: &BTreeMap<(i64, i64), Seen>) -> Result<(), AppError> {
    if seen.is_empty() {
        return Ok(());
    }
    let project: Vec<i64> = seen.keys().map(|(project, _)| *project).collect();
    let id: Vec<i64> = seen.keys().map(|(_, id)| *id).collect();
    let place: Vec<i16> = seen.values().map(|s| s.place as i16).collect();
    let key: Vec<&str> = seen.values().map(|s| s.key.as_str()).collect();
    let first: Vec<Option<DateTime<Utc>>> = seen.values().map(|s| s.first).collect();
    let last: Vec<DateTime<Utc>> = seen.values().map(|s| s.last).collect();
    let [mut once, mut gone, mut given] = [const { Vec::<Option<Value>>::new() }; 3];
    for seen in seen.values() {
        let [a, b, c] = seen.change.columns();
        once.push(a);
        gone.push(b);
        given.push(c);
    }
    const ROWS: &str =
        "unnest($1::bigint[], $2::bigint[], $3::int2[], $4::text[], $5::timestamptz[], $6::timestamptz[],
                                $7::jsonb[], $8::jsonb[], $9::jsonb[])
                             AS r(project_id, id, type_idx, key, first, last, once, gone, given)";
    // Un lot ordinaire ne change aucune propriété : la fonction, lente, ne se lit pas.
    const QUIET: &str = "COALESCE(r.once, r.gone, r.given) IS NULL";
    let params: [&(dyn tokio_postgres::types::ToSql + Sync); 9] =
        [&project, &id, &place, &key, &first, &last, &once, &gone, &given];
    let insert = tx
        .prepare_cached(&format!(
            "INSERT INTO groups (project_id, id, type_idx, key, properties, first_seen, last_seen)
             SELECT r.project_id, r.id, r.type_idx, r.key,
                    CASE WHEN {QUIET} THEN '{{}}' ELSE person_properties('{{}}', r.once, r.gone, r.given) END,
                    r.first, r.last
               FROM {ROWS}
             ON CONFLICT (project_id, id) DO NOTHING"
        ))
        .await?;
    tx.execute(&insert, &params).await?;
    let update = tx
        .prepare_cached(&format!(
            "UPDATE groups g SET key = r.key,
                 properties = CASE WHEN {QUIET} THEN g.properties
                                   ELSE person_properties(g.properties, r.once, r.gone, r.given) END,
                 version = g.version + CASE WHEN {QUIET} THEN 0
                     ELSE (person_properties(g.properties, r.once, r.gone, r.given) <> g.properties)::int END,
                 first_seen = LEAST(g.first_seen, r.first), last_seen = GREATEST(g.last_seen, r.last)
               FROM {ROWS}
              WHERE g.project_id = r.project_id AND g.id = r.id
                AND (CASE WHEN {QUIET} THEN false
                          ELSE person_properties(g.properties, r.once, r.gone, r.given) <> g.properties END
                     OR g.key IS NULL OR r.first < COALESCE(g.first_seen, 'infinity')
                     OR r.last >= g.last_seen + interval '1 hour')"
        ))
        .await?;
    tx.execute(&update, &params).await?;
    Ok(())
}

/// Supprime les fiches des groupes sans visite depuis `before` ; rend leur nombre.
pub async fn purge_inactive(client: &impl GenericClient, project: i64, before: DateTime<Utc>) -> Result<u64, AppError> {
    Ok(client.execute("DELETE FROM groups WHERE project_id = $1 AND last_seen < $2", &[&project, &before]).await?)
}

/// Fiche d'un groupe.
#[derive(Debug, Clone)]
pub struct File {
    pub id: i64,
    pub place: usize,
    pub key: String,
    pub properties: Value,
    /// Absent tant que le site n'a fait que parler de lui.
    pub first_seen: Option<DateTime<Utc>>,
    pub last_seen: DateTime<Utc>,
}

impl File {
    /// Son nom : la propriété « name » que le site lui donne, ou à défaut sa clé.
    pub fn name(&self) -> String {
        match self.properties.get("name") {
            Some(Value::String(name)) if !name.is_empty() => name.clone(),
            Some(value @ (Value::Number(_) | Value::Bool(_))) => value.to_string(),
            _ => self.key.clone(),
        }
    }
}

const COLUMNS: &str = "g.id, g.type_idx, g.key, g.properties, g.first_seen, g.last_seen";

fn file(row: &Row) -> File {
    File {
        id: row.get(0),
        place: row.get::<_, i16>(1) as usize,
        key: row.get(2),
        properties: row.get(3),
        first_seen: row.get(4),
        last_seen: row.get(5),
    }
}

/// Groupes d'un type, du plus récemment vu au plus ancien, après `after` ; `search` : motif cherché dans leur clé et leur nom.
pub async fn list(
    client: &impl GenericClient,
    project: i64,
    place: usize,
    after: Option<(DateTime<Utc>, i64)>,
    search: Option<&str>,
    limit: i64,
) -> Result<Vec<File>, AppError> {
    let (at, id) = after.unzip();
    let text = format!(
        "SELECT {COLUMNS} FROM groups g
          WHERE g.project_id = $1 AND g.type_idx = $2 AND g.key IS NOT NULL
            AND ($3::timestamptz IS NULL OR (g.last_seen <= $3 AND (g.last_seen < $3 OR g.id > $4)))
            AND ($5::text IS NULL OR g.key ILIKE $5 OR g.properties->>'name' ILIKE $5)
          ORDER BY g.last_seen DESC, g.id LIMIT $6"
    );
    let rows = client.query(&text, &[&project, &(place as i16), &at, &id, &search, &limit]).await?;
    Ok(rows.iter().map(file).collect())
}

/// Nombre de groupes de chaque type, par place.
pub async fn totals(client: &impl GenericClient, project: i64) -> Result<HashMap<usize, i64>, AppError> {
    let text = "SELECT type_idx, COUNT(*) FROM groups WHERE project_id = $1 AND key IS NOT NULL GROUP BY type_idx";
    let rows = client.query(text, &[&project]).await?;
    Ok(rows.iter().map(|row| (row.get::<_, i16>(0) as usize, row.get(1))).collect())
}

pub async fn get(client: &impl GenericClient, project: i64, id: i64) -> Result<Option<File>, AppError> {
    Ok(several(client, project, &[id]).await?.pop())
}

/// Fiches de ces groupes, du plus récemment vu au plus ancien.
pub async fn several(client: &impl GenericClient, project: i64, ids: &[i64]) -> Result<Vec<File>, AppError> {
    let text = format!(
        "SELECT {COLUMNS} FROM groups g WHERE g.project_id = $1 AND g.id = ANY($2) AND g.key IS NOT NULL
          ORDER BY g.last_seen DESC, g.id"
    );
    Ok(client.query(&text, &[&project, &ids]).await?.iter().map(file).collect())
}

/// Change les propriétés d'un groupe ; rend les noms de celles qui ont vraiment changé.
pub async fn change(tx: &Transaction<'_>, project: i64, id: i64, change: Change) -> Result<Vec<String>, AppError> {
    tx.batch_execute("SET LOCAL statement_timeout = '5s'").await?;
    let held = "SELECT properties FROM groups WHERE project_id = $1 AND id = $2 AND key IS NOT NULL FOR UPDATE";
    let row = tx.query_opt(held, &[&project, &id]).await?.ok_or(AppError::NotFound)?;
    let (kept, changed) = change.applied(tx, row.get(0)).await?;
    if !changed.is_empty() {
        let text = "UPDATE groups SET properties = $3, version = version + 1 WHERE project_id = $1 AND id = $2";
        tx.execute(text, &[&project, &id, &kept]).await?;
    }
    Ok(changed)
}

/// Supprime la fiche d'un groupe ; faux s'il n'y en a pas. Ses événements gardent son numéro, qui ne dit plus rien de lui, et
/// il compte toujours : la ligne reste, sans clé ni propriété, pour dire depuis quand.
pub async fn forget(tx: &Transaction<'_>, project: i64, id: i64) -> Result<bool, AppError> {
    let text = "UPDATE groups SET key = NULL, properties = '{}', version = version + 1
                 WHERE project_id = $1 AND id = $2 AND key IS NOT NULL";
    Ok(tx.execute(text, &[&project, &id]).await? > 0)
}

/// Donne un nom affiché à un type ; rend celui d'avant. Vide : sa clé.
pub async fn rename(tx: &Transaction<'_>, project: i64, key: &str, name: &str) -> Result<String, AppError> {
    let held = "SELECT name FROM group_types WHERE project_id = $1 AND key = $2 FOR NO KEY UPDATE";
    let before = tx.query_opt(held, &[&project, &key]).await?.ok_or(AppError::NotFound)?.get(0);
    tx.execute("UPDATE group_types SET name = $3 WHERE project_id = $1 AND key = $2", &[&project, &key, &name]).await?;
    Ok(before)
}

/// Retire un type et toutes ses fiches ; rend le nombre de celles qui se voyaient. Sa place redevient libre, et `since` la
/// distingue de ce qu'elle était.
pub async fn retire(tx: &Transaction<'_>, project: i64, key: &str) -> Result<u64, AppError> {
    let text = "UPDATE group_types SET key = NULL, name = '', since = clock_timestamp()
                 WHERE project_id = $1 AND key = $2 RETURNING idx";
    let place: i16 = tx.query_opt(text, &[&project, &key]).await?.ok_or(AppError::NotFound)?.get(0);
    let text = "WITH gone AS (DELETE FROM groups WHERE project_id = $1 AND type_idx = $2 RETURNING key)
                SELECT COUNT(key) FROM gone";
    Ok(tx.query_one(text, &[&project, &place]).await?.get::<_, i64>(0).unsigned_abs())
}
