//! Les personnes derrière un nombre d'une analyse. Chaque lecture (`trends`, `journeys`, `cohorts`) écrit qui elle compte
//! avec ses propres règles ([`Who`]) ; ici, ces acteurs deviennent des fiches.
//!
//! Seules les personnes reconnues ont une fiche. Un visiteur anonyme se compte, et ne se consulte pas : son empreinte
//! change chaque jour, et suivre ses visites une à une est ce que la mesure sans accord promet de ne pas faire.

use chrono::{DateTime, NaiveDate, Utc};
use tokio_postgres::GenericClient;

use super::Sql;
use super::people;
use crate::error::AppError;
use crate::meta::groups::{self, File};
use crate::meta::persons::{self, Person};

/// Les acteurs d'un nombre, en SQL : une colonne `who`, où chacun peut revenir plusieurs fois.
pub struct Who {
    pub(super) sql: Sql,
    /// Lectures préalables, telles qu'elles s'écrivent après `WITH` ; vide s'il n'y en a pas.
    pub(super) with: String,
    pub(super) text: String,
}

impl Who {
    /// Des acteurs déjà connus.
    pub fn known(actors: Vec<i64>) -> Self {
        let mut sql = Sql::new();
        let text = format!("SELECT unnest({}::int8[]) AS who", sql.bind(actors));
        Self { sql, with: String::new(), text }
    }
}

/// Une page de personnes, et combien elles sont.
pub struct Crowd {
    pub people: Vec<Seen>,
    /// Au lieu de personnes, les groupes que compte ce nombre.
    pub groups: Option<Vec<File>>,
    /// Personnes reconnues, ou groupes, sur toutes les pages.
    pub known: i64,
    /// Visiteurs anonymes, ou dont la fiche a été effacée ; groupes sans fiche.
    pub others: i64,
    /// D'autres suivent.
    pub more: bool,
    /// Premier jour encore détaillé, si la période commence avant.
    pub detailed_from: Option<NaiveDate>,
}

pub struct Seen {
    pub person: Person,
    /// Visites encore détaillées.
    pub sessions: i64,
    pub recordings: i64,
}

/// Numéros des fiches de ces acteurs, `most` au plus.
pub async fn ids(client: &impl GenericClient, project: i64, who: Who, most: i64) -> Result<Vec<i64>, AppError> {
    let Who { mut sql, with, text } = who;
    let (own, most) = (sql.bind(project), sql.bind(most));
    let with = if with.is_empty() { with } else { format!("WITH {with} ") };
    sql.text = format!(
        "{with}SELECT p.id FROM (SELECT DISTINCT who FROM ({text}) counted) w
           JOIN persons p ON p.project_id = {own} AND p.id = w.who AND p.deleted_at IS NULL LIMIT {most}"
    );
    Ok(client.query(&sql.text, &sql.refs()).await?.iter().map(|row| row.get(0)).collect())
}

/// Lit les fiches de ces acteurs, de la plus récemment vue à la plus ancienne, après `after`. `groups` : ce sont des groupes.
pub async fn read(
    client: &impl GenericClient,
    project: i64,
    who: Who,
    groups: bool,
    after: Option<(DateTime<Utc>, i64)>,
    limit: i64,
) -> Result<Crowd, AppError> {
    let Who { mut sql, with, text } = who;
    let (at, id) = after.unzip();
    let (own, at, id, most) = (sql.bind(project), sql.bind(at), sql.bind(id), sql.bind(limit + 1));
    let with = if with.is_empty() { with } else { format!("{with}, ") };
    let files = if groups {
        "(SELECT project_id, id, last_seen, NULL AS deleted_at FROM groups WHERE key IS NOT NULL)"
    } else {
        "persons"
    };
    sql.text = format!(
        "WITH {with}who AS (SELECT DISTINCT who FROM ({text}) counted),
              found AS (SELECT p.id, p.last_seen FROM who w
                          LEFT JOIN {files} p ON p.project_id = {own} AND p.id = w.who AND p.deleted_at IS NULL)
         SELECT (SELECT COUNT(id) FROM found), (SELECT COUNT(*) - COUNT(id) FROM found),
                ARRAY(SELECT id FROM found
                       WHERE id IS NOT NULL AND ({at}::timestamptz IS NULL OR last_seen < {at} OR (last_seen = {at} AND id > {id}::int8))
                       ORDER BY last_seen DESC, id LIMIT {most})"
    );
    let row = client.query_one(&sql.text, &sql.refs()).await?;
    let mut ids: Vec<i64> = row.get(2);
    let more = ids.len() as i64 > limit;
    ids.truncate(limit as usize);
    let (known, others) = (row.get(0), row.get(1));
    if groups {
        let files = Some(groups::several(client, project, &ids).await?);
        return Ok(Crowd { people: Vec::new(), groups: files, known, others, more, detailed_from: None });
    }
    let sessions = people::session_counts(client, project, &ids).await?;
    let recordings = people::recording_counts(client, project, &ids).await?;
    let of = |counts: &std::collections::HashMap<i64, i64>, id: i64| counts.get(&id).copied().unwrap_or_default();
    let people = (persons::several(client, project, &ids).await?.into_iter())
        .map(|person| Seen { sessions: of(&sessions, person.id), recordings: of(&recordings, person.id), person })
        .collect();
    Ok(Crowd { people, groups: None, known, others, more, detailed_from: None })
}
