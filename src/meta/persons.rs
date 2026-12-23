//! Personnes, identifiants distincts et surcharges.
//!
//! Une personne a une fiche dès qu'elle porte un identifiant stable (consentement, utilisateur
//! connecté, import nommé). Un anonyme sans consentement n'en a jamais.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use deadpool_postgres::Transaction;
use serde_json::Value;
use tokio_postgres::GenericClient;

use crate::error::AppError;
use crate::ingest::stable_visitor;
use crate::store::pg::people::ActorSet;

/// Personnes déjà connues pour des couples (projet, identifiant distinct), en une requête.
pub async fn resolve(tx: &Transaction<'_>, keys: &[(i64, String)]) -> Result<HashMap<(i64, String), i64>, AppError> {
    if keys.is_empty() {
        return Ok(HashMap::new());
    }
    let (projects, distincts): (Vec<i64>, Vec<&str>) = keys.iter().map(|(p, d)| (*p, d.as_str())).unzip();
    let query = tx
        .prepare_cached(
            "SELECT m.project_id, m.distinct_id, m.person_id
               FROM unnest($1::bigint[], $2::text[]) AS k(project_id, distinct_id)
               JOIN person_distinct_ids m ON m.project_id = k.project_id AND m.distinct_id = k.distinct_id",
        )
        .await?;
    Ok(tx.query(&query, &[&projects, &distincts]).await?.iter().map(|r| ((r.get(0), r.get(1)), r.get(2))).collect())
}

/// Acteur d'un identifiant distinct hors du rédacteur (enregistrements de session) : sa
/// personne si elle existe, sinon celle que le rédacteur créera.
pub async fn actor_for(client: &impl GenericClient, project: i64, distinct: &str) -> Result<i64, AppError> {
    let row = client
        .query_opt(
            "SELECT person_id FROM person_distinct_ids WHERE project_id = $1 AND distinct_id = $2",
            &[&project, &distinct],
        )
        .await?;
    Ok(row.map_or_else(|| stable_visitor(project, distinct), |r| r.get(0)))
}

/// Ce qu'un lot apporte à la fiche d'une personne.
#[derive(Debug, Clone)]
pub struct Seen {
    pub project_id: i64,
    pub id: i64,
    pub identified: bool,
    /// Propriétés pliées dans l'ordre du lot : la dernière valeur d'une clé l'emporte.
    pub properties: Option<Value>,
    pub first: DateTime<Utc>,
    pub last: DateTime<Utc>,
    pub first_day: NaiveDate,
}

/// Crée ou met à jour les fiches, triées par clé. Une fiche n'est réécrite qu'en cas de
/// changement réel : propriétés, première visite qui recule, personne qui devient identifiée,
/// ou dernière visite qui avance d'au moins une heure. Les fiches neuves sont insérées d'abord ;
/// la mise à jour ne touche ensuite que les lignes qui changent : PostgreSQL ne verrouille pas
/// celles que son `WHERE` écarte, contrairement à `ON CONFLICT DO UPDATE`.
pub async fn upsert(tx: &Transaction<'_>, seen: &[Seen]) -> Result<(), AppError> {
    if seen.is_empty() {
        return Ok(());
    }
    let mut sorted: Vec<&Seen> = seen.iter().collect();
    sorted.sort_by_key(|s| (s.project_id, s.id));
    let project: Vec<i64> = sorted.iter().map(|s| s.project_id).collect();
    let id: Vec<i64> = sorted.iter().map(|s| s.id).collect();
    let identified: Vec<bool> = sorted.iter().map(|s| s.identified).collect();
    let properties: Vec<Option<&Value>> = sorted.iter().map(|s| s.properties.as_ref()).collect();
    let first: Vec<DateTime<Utc>> = sorted.iter().map(|s| s.first).collect();
    let last: Vec<DateTime<Utc>> = sorted.iter().map(|s| s.last).collect();
    let first_day: Vec<NaiveDate> = sorted.iter().map(|s| s.first_day).collect();
    const ROWS: &str =
        "unnest($1::bigint[], $2::bigint[], $3::bool[], $4::jsonb[], $5::timestamptz[], $6::timestamptz[],
                                $7::date[]) AS r(project_id, id, identified, properties, first, last, first_day)";
    let insert = tx
        .prepare_cached(&format!(
            "INSERT INTO persons (project_id, id, is_identified, properties, version, created_at, first_seen,
                                  last_seen, first_day)
             SELECT r.project_id, r.id, r.identified, COALESCE(r.properties, '{{}}'::jsonb), 0, r.first, r.first, r.last,
                    r.first_day
               FROM {ROWS}
             ON CONFLICT (project_id, id) DO NOTHING"
        ))
        .await?;
    let params: [&(dyn tokio_postgres::types::ToSql + Sync); 7] =
        [&project, &id, &identified, &properties, &first, &last, &first_day];
    tx.execute(&insert, &params).await?;
    let update = tx
        .prepare_cached(&format!(
            "UPDATE persons p SET
                 properties = p.properties || COALESCE(r.properties, '{{}}'::jsonb),
                 version = p.version + (p.properties || COALESCE(r.properties, '{{}}'::jsonb) <> p.properties)::int,
                 is_identified = p.is_identified OR r.identified,
                 first_seen = LEAST(p.first_seen, r.first),
                 first_day = LEAST(p.first_day, r.first_day),
                 last_seen = GREATEST(p.last_seen, r.last)
               FROM {ROWS}
              WHERE p.project_id = r.project_id AND p.id = r.id
                AND (p.properties || COALESCE(r.properties, '{{}}'::jsonb) <> p.properties
                     OR (r.identified AND NOT p.is_identified)
                     OR r.first < p.first_seen
                     OR r.first_day < p.first_day
                     OR r.last >= p.last_seen + interval '1 hour')"
        ))
        .await?;
    tx.execute(&update, &params).await?;
    Ok(())
}

/// Rattache des identifiants distincts à leur personne. Une correspondance existante n'est jamais déplacée.
pub async fn link(tx: &Transaction<'_>, links: &[(i64, String, i64)]) -> Result<(), AppError> {
    if links.is_empty() {
        return Ok(());
    }
    let mut sorted: Vec<&(i64, String, i64)> = links.iter().collect();
    sorted.sort();
    sorted.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    let project: Vec<i64> = sorted.iter().map(|l| l.0).collect();
    let distinct: Vec<&str> = sorted.iter().map(|l| l.1.as_str()).collect();
    let person: Vec<i64> = sorted.iter().map(|l| l.2).collect();
    let insert = tx
        .prepare_cached(
            "INSERT INTO person_distinct_ids (project_id, distinct_id, person_id)
             SELECT * FROM unnest($1::bigint[], $2::text[], $3::bigint[])
             ON CONFLICT DO NOTHING",
        )
        .await?;
    tx.execute(&insert, &[&project, &distinct, &person]).await?;
    Ok(())
}

/// Surcharge limitée à une visite : les événements écrits sous l'empreinte anonyme `old`
/// dans cette visite appartiennent désormais à la personne `new`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Override {
    pub project_id: i64,
    pub old: i64,
    pub session_id: i64,
    pub new: i64,
}

pub async fn add_overrides(tx: &Transaction<'_>, overrides: &[Override]) -> Result<(), AppError> {
    if overrides.is_empty() {
        return Ok(());
    }
    let mut sorted = overrides.to_vec();
    sorted.sort();
    let project: Vec<i64> = sorted.iter().map(|o| o.project_id).collect();
    let old: Vec<i64> = sorted.iter().map(|o| o.old).collect();
    let session: Vec<i64> = sorted.iter().map(|o| o.session_id).collect();
    let new: Vec<i64> = sorted.iter().map(|o| o.new).collect();
    let insert = tx
        .prepare_cached(
            "INSERT INTO person_overrides (project_id, old_person_id, session_id, new_person_id)
             SELECT * FROM unnest($1::bigint[], $2::bigint[], $3::bigint[], $4::bigint[])
             ON CONFLICT DO NOTHING",
        )
        .await?;
    tx.execute(&insert, &[&project, &old, &session, &new]).await?;
    Ok(())
}

/// Identifiants sous lesquels les événements d'une personne ont été écrits.
pub async fn actor_set(client: &impl GenericClient, project: i64, person: i64) -> Result<ActorSet, AppError> {
    let mut set = ActorSet { actors: vec![person], visits: Vec::new() };
    for row in client
        .query(
            "SELECT old_person_id, session_id FROM person_overrides WHERE project_id = $1 AND new_person_id = $2
              ORDER BY old_person_id, session_id",
            &[&project, &person],
        )
        .await?
    {
        let (old, session): (i64, i64) = (row.get(0), row.get(1));
        if session == 0 {
            set.actors.push(old);
        } else {
            set.visits.push((old, session));
        }
    }
    Ok(set)
}

/// Fiche d'une personne telle que l'API la présente.
#[derive(Debug, Clone)]
pub struct Person {
    pub id: i64,
    /// Identifiant d'utilisateur donné par le site, pour une personne identifiée.
    pub user: Option<String>,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    pub properties: Value,
}

/// Colonnes lues sur `persons p` ; l'identifiant affiché est la forme canonique (sans `u:`).
const COLUMNS: &str = "p.id, p.first_seen, p.last_seen, p.properties,
    CASE WHEN p.is_identified THEN (SELECT CASE WHEN m.distinct_id LIKE 'u:_%' THEN substr(m.distinct_id, 3)
                                                ELSE m.distinct_id END
                                       FROM person_distinct_ids m
                                     WHERE m.project_id = p.project_id AND m.person_id = p.id
                                     ORDER BY m.distinct_id LIKE 'u:%', m.created_at, m.distinct_id LIMIT 1) END";

fn person(row: &tokio_postgres::Row) -> Person {
    Person { id: row.get(0), first_seen: row.get(1), last_seen: row.get(2), properties: row.get(3), user: row.get(4) }
}

/// Personnes vues pour la dernière fois avant `before`, de la plus récente à la plus ancienne.
/// `search` est un motif ILIKE déjà échappé, cherché dans les identifiants d'utilisateur.
/// Personnes du projet, de la plus récemment vue à la plus ancienne, après `after` (dernière vue
/// et identifiant de la dernière ligne de la page précédente) s'il est donné.
pub async fn list(
    client: &impl GenericClient,
    project: i64,
    after: Option<(DateTime<Utc>, i64)>,
    users_only: bool,
    search: Option<&str>,
    limit: i64,
) -> Result<Vec<Person>, AppError> {
    let (at, id) = after.unzip();
    Ok(client
        .query(
            &format!(
                "SELECT {COLUMNS} FROM persons p
                  WHERE p.project_id = $1 AND p.deleted_at IS NULL
                    AND ($2::timestamptz IS NULL OR (p.last_seen <= $2 AND (p.last_seen < $2 OR p.id > $6)))
                    AND (NOT $3 OR p.is_identified)
                    AND ($4::text IS NULL OR EXISTS (
                         SELECT 1 FROM person_distinct_ids m WHERE m.project_id = p.project_id AND m.person_id = p.id
                            AND m.distinct_id NOT LIKE 'u:%' AND m.distinct_id ILIKE $4))
                  ORDER BY p.last_seen DESC, p.id LIMIT $5"
            ),
            &[&project, &at, &users_only, &search, &limit, &id],
        )
        .await?
        .iter()
        .map(person)
        .collect())
}

/// Nombre de personnes et de personnes identifiées du projet.
pub async fn totals(client: &impl GenericClient, project: i64) -> Result<(i64, i64), AppError> {
    let row = client
        .query_one(
            "SELECT COUNT(*), COUNT(*) FILTER (WHERE is_identified) FROM persons
              WHERE project_id = $1 AND deleted_at IS NULL",
            &[&project],
        )
        .await?;
    Ok((row.get(0), row.get(1)))
}

pub async fn get(client: &impl GenericClient, project: i64, id: i64) -> Result<Option<Person>, AppError> {
    Ok(client
        .query_opt(
            &format!("SELECT {COLUMNS} FROM persons p WHERE p.project_id = $1 AND p.id = $2 AND p.deleted_at IS NULL"),
            &[&project, &id],
        )
        .await?
        .as_ref()
        .map(person))
}

/// Fiches de ces personnes, de la plus récemment vue à la plus ancienne.
pub async fn several(client: &impl GenericClient, project: i64, ids: &[i64]) -> Result<Vec<Person>, AppError> {
    Ok(client
        .query(
            &format!(
                "SELECT {COLUMNS} FROM persons p WHERE p.project_id = $1 AND p.id = ANY($2) AND p.deleted_at IS NULL
                  ORDER BY p.last_seen DESC, p.id"
            ),
            &[&project, &ids],
        )
        .await?
        .iter()
        .map(person)
        .collect())
}

/// Premier jour de chaque personne arrivée pendant la période (cohortes de rétention).
pub async fn first_days(
    client: &impl GenericClient,
    project: i64,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<(i64, NaiveDate)>, AppError> {
    Ok(client
        .query(
            "SELECT id, first_day FROM persons WHERE project_id = $1 AND first_day BETWEEN $2 AND $3",
            &[&project, &from, &to],
        )
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}

/// Supprime les personnes inactives depuis `before`, avec leurs identifiants et leurs surcharges.
pub async fn purge_inactive(client: &impl GenericClient, project: i64, before: DateTime<Utc>) -> Result<u64, AppError> {
    let gone: Vec<i64> = client
        .query("DELETE FROM persons WHERE project_id = $1 AND last_seen < $2 RETURNING id", &[&project, &before])
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    if gone.is_empty() {
        return Ok(0);
    }
    client
        .execute("DELETE FROM person_distinct_ids WHERE project_id = $1 AND person_id = ANY($2)", &[&project, &gone])
        .await?;
    client
        .execute("DELETE FROM person_overrides WHERE project_id = $1 AND new_person_id = ANY($2)", &[&project, &gone])
        .await?;
    Ok(gone.len() as u64)
}
