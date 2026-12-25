//! Personnes : leurs visites détaillées, leur fil d'événements et leur activité pour la rétention.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use tokio_postgres::GenericClient;

use crate::error::AppError;
use crate::exempt;
use crate::meta::groups::TYPES;
use crate::store::{DayRange, QueryContext};

/// Nombre de visites détaillées de chaque acteur demandé. Une visite archivée n'est plus comptée.
pub async fn session_counts(
    client: &impl GenericClient,
    project: i64,
    actors: &[i64],
) -> Result<HashMap<i64, i64>, AppError> {
    if actors.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(client
        .query(
            "SELECT actor_id, COUNT(*) FROM sessions WHERE project_id = $1 AND actor_id = ANY($2) GROUP BY actor_id",
            &[&project, &actors],
        )
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}

/// Nombre d'enregistrements de chaque acteur demandé.
pub async fn recording_counts(
    client: &impl GenericClient,
    project: i64,
    actors: &[i64],
) -> Result<HashMap<i64, i64>, AppError> {
    if actors.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(client
        .query(
            "SELECT actor_id, COUNT(*) FROM recordings WHERE project_id = $1 AND actor_id = ANY($2) GROUP BY actor_id",
            &[&project, &actors],
        )
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}

/// Visite telle que la fiche d'une personne la présente.
#[derive(Debug, Clone)]
pub struct SessionSummary {
    pub id: i64,
    pub started_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
    pub entry_path: String,
    pub exit_path: String,
    pub pageviews: i32,
    pub events: i32,
    pub channel: i16,
    pub referrer_host: Option<String>,
    pub device: i16,
    pub browser: String,
    pub os: String,
    pub country: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
}

/// Dernières visites d'une personne, de la plus récemment active à la plus ancienne. Les visites
/// d'une personne ne se chevauchent pas : les plus récentes par ancre, que l'index
/// `(project_id, actor_id, anchor_at DESC)` donne dans l'ordre, sont les plus récemment actives.
pub async fn recent_sessions(
    client: &impl GenericClient,
    project: i64,
    actor: i64,
    limit: i64,
) -> Result<Vec<SessionSummary>, AppError> {
    Ok(client
        .query(
            "SELECT id, started_at, last_at, COALESCE(entry_path, ''), COALESCE(exit_path, ''), pageviews, events,
                    channel, referrer_host, device, browser, os, country, region, city
               FROM (SELECT * FROM sessions WHERE project_id = $1 AND actor_id = $2
                      ORDER BY anchor_at DESC LIMIT $3) recent
              ORDER BY last_at DESC",
            &[&project, &actor, &limit],
        )
        .await?
        .iter()
        .map(|s| SessionSummary {
            id: s.get(0),
            started_at: s.get(1),
            last_at: s.get(2),
            entry_path: s.get(3),
            exit_path: s.get(4),
            pageviews: s.get(5),
            events: s.get(6),
            channel: s.get(7),
            referrer_host: s.get(8),
            device: s.get(9),
            browser: s.get(10),
            os: s.get(11),
            country: s.get(12),
            region: s.get(13),
            city: s.get(14),
        })
        .collect())
}

/// Visites d'une personne telles qu'elles sont gardées, pour un export : ancre, identifiant et ligne, de la plus ancienne à
/// la plus récente, après `after`.
pub async fn session_rows(
    client: &impl GenericClient,
    project: i64,
    actor: i64,
    after: Option<(DateTime<Utc>, i64)>,
    limit: i64,
) -> Result<Vec<(DateTime<Utc>, i64, Value)>, AppError> {
    let (at, id) = after.unzip();
    Ok(client
        .query(
            "SELECT s.anchor_at, s.id,
                    to_jsonb(s) - '{project_id,actor_id,anchor_at}'::text[] || jsonb_build_object('id', s.id::text)
               FROM sessions s
              WHERE s.project_id = $1 AND s.actor_id = $2
                AND ($3::timestamptz IS NULL OR (s.anchor_at >= $3 AND (s.anchor_at > $3 OR s.id > $4)))
              ORDER BY s.anchor_at, s.id LIMIT $5",
            &[&project, &actor, &at, &id, &limit],
        )
        .await?
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect())
}

/// Enregistrements d'une personne, pour un export, sans leur contenu.
pub async fn recording_rows(client: &impl GenericClient, project: i64, actor: i64) -> Result<Vec<Value>, AppError> {
    Ok(client
        .query(
            "SELECT to_jsonb(r) - '{project_id,actor_id}'::text[] FROM recordings r
              WHERE r.project_id = $1 AND r.actor_id = $2 ORDER BY r.started_at, r.id",
            &[&project, &actor],
        )
        .await?
        .iter()
        .map(|row| row.get(0))
        .collect())
}

/// Événement du fil d'une personne.
#[derive(Debug, Clone)]
pub struct FeedEvent {
    pub ts: DateTime<Utc>,
    /// Identifiant de l'événement, en texte : il sert de curseur avec l'instant.
    pub uuid: String,
    pub name: String,
    pub path: String,
    pub props: Option<Value>,
    /// None pour un événement hors visite.
    pub session_id: Option<i64>,
}

/// Identifiants sous lesquels les événements d'une personne ont été écrits : la personne
/// elle-même, les personnes fusionnées dans elle (toute leur histoire) et les couples
/// (empreinte, visite) qui lui ont été rattachés.
#[derive(Debug, Clone, Default)]
pub struct ActorSet {
    pub actors: Vec<i64>,
    pub visits: Vec<(i64, i64)>,
}

/// Fil d'une personne, du plus récent au plus ancien, après `after` (instant et uuid de la
/// dernière ligne de la page précédente) s'il est donné.
pub async fn feed(
    client: &impl GenericClient,
    project: i64,
    set: &ActorSet,
    after: Option<(DateTime<Utc>, String)>,
    limit: i64,
) -> Result<Vec<FeedEvent>, AppError> {
    let rows = events_of(client, project, set, after, limit, "e.name, e.path, e.props, e.session_id").await?;
    Ok(rows
        .iter()
        .map(|r| FeedEvent {
            uuid: r.get(0),
            ts: r.get(1),
            name: r.get(3),
            path: r.get(4),
            props: r.get(5),
            session_id: r.get(6),
        })
        .collect())
}

/// Événements d'une personne tels qu'ils sont gardés, pour un export, dans l'ordre du fil : instant, uuid et ligne.
pub async fn event_rows(
    client: &impl GenericClient,
    project: i64,
    set: &ActorSet,
    after: Option<(DateTime<Utc>, String)>,
    limit: i64,
) -> Result<Vec<(DateTime<Utc>, String, Value)>, AppError> {
    // Les groupes par leur clé : leur numéro ne dirait rien à qui lit le fichier.
    const WHOLE: &str = "to_jsonb(e) - '{project_id,actor_id,session_id,group_0,group_1,group_2,group_3,group_4}'::text[]
                         || jsonb_build_object('session', e.session_id::text, 'groups',
                                (SELECT jsonb_object_agg(t.key, g.key) FROM group_types t
                                   JOIN groups g ON g.project_id = t.project_id AND g.type_idx = t.idx
                                    AND g.id = (ARRAY[e.group_0, e.group_1, e.group_2, e.group_3, e.group_4])[t.idx + 1]
                                  WHERE t.project_id = e.project_id AND t.key IS NOT NULL AND g.key IS NOT NULL)) AS whole";
    let rows = events_of(client, project, set, after, limit, WHOLE).await?;
    Ok(rows
        .iter()
        .map(|row| {
            let mut whole: Value = row.get(3);
            if let Some(columns) = whole.as_object_mut() {
                columns.retain(|_, value| !value.is_null());
            }
            (row.get(1), row.get(0), whole)
        })
        .collect())
}

/// Événements d'une personne lus pour dire ses groupes.
const PERSON_SAMPLE: i64 = 5_000;

/// Groupes où une personne a agi depuis `since`, d'après ses derniers événements : leur numéro, et sa dernière fois.
pub async fn groups_of(
    client: &impl GenericClient,
    project: i64,
    set: &ActorSet,
    since: DateTime<Utc>,
) -> Result<HashMap<i64, DateTime<Utc>>, AppError> {
    const GROUPS: &str = "e.group_0, e.group_1, e.group_2, e.group_3, e.group_4";
    let rows = events_of(client, project, set, None, PERSON_SAMPLE, GROUPS).await?;
    let mut last = HashMap::new();
    // Du plus récent au plus ancien : la première fois lue est la dernière.
    let recent = rows.iter().map(|row| (row, row.get::<_, DateTime<Utc>>(1))).take_while(|(_, ts)| *ts >= since);
    for (row, ts) in recent {
        for group in (0..TYPES).filter_map(|place| row.get::<_, Option<i64>>(3 + place)) {
            last.entry(group).or_insert(ts);
        }
    }
    Ok(last)
}

/// Lignes d'événements d'une personne, pour [`feed`], [`event_rows`] et [`groups_of`] : uuid en texte, instant, uuid, puis
/// `columns`, lues sur `events e`.
async fn events_of(
    client: &impl GenericClient,
    project: i64,
    set: &ActorSet,
    after: Option<(DateTime<Utc>, String)>,
    limit: i64,
    columns: &str,
) -> Result<Vec<tokio_postgres::Row>, AppError> {
    let (old, session): (Vec<i64>, Vec<i64>) = set.visits.iter().copied().unzip();
    let mut actors = set.actors.clone();
    actors.sort_unstable();
    actors.dedup();
    // Lectures par l'index (project_id, actor_id, ts), une par identifiant, chacune arrêtée à
    // `limit` lignes : une personne très active n'est jamais relue en entier. Puis les visites
    // rattachées ; une ligne ne peut venir des deux, la seconde lecture écarte les premiers.
    // La borne `ts <= instant` passe par l'index ; l'uuid départage les événements du même instant.
    // Le tri final nomme `fil.uuid` (type uuid) : sans le préfixe, il prendrait la colonne de sortie
    // `uuid::text`, dont l'ordre dépend de la collation.
    let (before, last) = after.unzip();
    Ok(client
        .query(
            &format!(
                "SELECT fil.uuid::text, fil.* FROM (
                (SELECT x.* FROM unnest($2::bigint[]) AS a(actor) CROSS JOIN LATERAL (
                     SELECT e.ts, e.uuid, {columns} FROM events e
                      WHERE e.project_id = $1 AND e.actor_id = a.actor
                        AND e.ts <= COALESCE($3::timestamptz, 'infinity'::timestamptz)
                        AND ($3::timestamptz IS NULL OR e.ts < $3 OR e.uuid < $7::text::uuid)
                      ORDER BY e.ts DESC, e.uuid DESC LIMIT $6) x)
                UNION ALL
                (SELECT e.ts, e.uuid, {columns}
                   FROM unnest($4::bigint[], $5::bigint[]) AS o(actor, session)
                   JOIN events e ON e.project_id = $1 AND e.actor_id = o.actor AND e.session_id = o.session
                  WHERE e.actor_id <> ALL($2) AND e.ts <= COALESCE($3::timestamptz, 'infinity'::timestamptz)
                    AND ($3::timestamptz IS NULL OR e.ts < $3 OR e.uuid < $7::text::uuid)
                  ORDER BY e.ts DESC, e.uuid DESC LIMIT $6)
             ) fil ORDER BY fil.ts DESC, fil.uuid DESC LIMIT $6"
            ),
            &[&project, &actors, &before, &old, &session, &limit, &last],
        )
        .await?)
}

/// Jours d'activité (jour local de chaque visite identifiée) des personnes arrivées pendant la période.
/// Suivre les mêmes personnes d'une semaine à l'autre est fermé en mode sans bandeau.
pub async fn retention_activity(
    client: &impl GenericClient,
    scope: &QueryContext,
    range: &DayRange,
) -> Result<Vec<(i64, NaiveDate)>, AppError> {
    if scope.exempt {
        return Err(exempt::closed("la rétention, qui suit une même personne dans le temps, est fermée."));
    }
    Ok(client
        .query(
            "SELECT DISTINCT s.actor_id, (s.anchor_at AT TIME ZONE $5)::date FROM sessions s
              WHERE s.project_id = $1 AND s.identified AND s.anchor_at >= $2
                AND EXISTS (SELECT 1 FROM persons p WHERE p.project_id = s.project_id AND p.id = s.actor_id
                             AND p.first_day BETWEEN $3 AND $4)",
            &[&scope.id, &range.start, &range.from, &range.to, &scope.tz.name()],
        )
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}

/// Événements d'un groupe lus pour dire ce qu'il a fait dernièrement.
const GROUP_SAMPLE: i64 = 20_000;

/// Ce que dit l'activité récente d'un groupe : ses événements depuis `since`, les 20 000 derniers au plus.
pub struct GroupActivity {
    pub sessions: i64,
    /// Personnes et visiteurs anonymes.
    pub visitors: i64,
    /// Personnes reconnues, avec leur dernier passage dans ce groupe, de la plus récente à la plus ancienne.
    pub people: Vec<(i64, DateTime<Utc>)>,
    /// Il en a eu davantage : ces nombres sont des minimums.
    pub partial: bool,
}

/// Activité récente d'un groupe, `most` personnes au plus. `place` : celle de son type.
pub async fn group_activity(
    client: &impl GenericClient,
    project: i64,
    (place, group): (usize, i64),
    since: DateTime<Utc>,
    most: i64,
) -> Result<GroupActivity, AppError> {
    let row = client
        .query_one(
            &format!(
                "WITH recent AS MATERIALIZED (
                     SELECT e.session_id, e.ts FROM events e
                      WHERE e.project_id = $1 AND e.group_{place} = $2 AND e.group_{place} IS NOT NULL AND e.ts >= $3
                      ORDER BY e.ts DESC LIMIT {GROUP_SAMPLE}),
                 visits AS MATERIALIZED (
                     SELECT s.id, s.actor_id, r.last
                       FROM (SELECT session_id, MAX(ts) AS last FROM recent WHERE session_id IS NOT NULL GROUP BY 1) r
                       JOIN sessions s ON s.id = r.session_id AND s.project_id = $1 AND s.anchor_at >= $3 - interval '2 days'),
                 people AS (
                     SELECT p.id, MAX(v.last) AS last FROM visits v
                       JOIN persons p ON p.project_id = $1 AND p.id = v.actor_id AND p.deleted_at IS NULL
                      GROUP BY p.id ORDER BY last DESC, p.id LIMIT $4)
                 SELECT (SELECT COUNT(*) FROM visits), (SELECT COUNT(DISTINCT actor_id) FROM visits),
                        (SELECT COUNT(*) FROM recent) = {GROUP_SAMPLE},
                        ARRAY(SELECT id FROM people ORDER BY last DESC, id),
                        ARRAY(SELECT last FROM people ORDER BY last DESC, id)"
            ),
            &[&project, &group, &since, &most],
        )
        .await?;
    let people = row.get::<_, Vec<i64>>(3).into_iter().zip(row.get::<_, Vec<DateTime<Utc>>>(4)).collect();
    Ok(GroupActivity { sessions: row.get(0), visitors: row.get(1), partial: row.get(2), people })
}

/// Fil d'un groupe et qui a fait chaque événement, du plus récent au plus ancien, après `after`.
pub async fn group_feed(
    client: &impl GenericClient,
    project: i64,
    (place, group): (usize, i64),
    after: Option<(DateTime<Utc>, String)>,
    limit: i64,
) -> Result<Vec<(FeedEvent, Option<i64>)>, AppError> {
    let (before, last) = after.unzip();
    let rows = client
        .query(
            &format!(
                "SELECT f.uuid::text, f.ts, f.name, f.path, f.props, f.session_id, s.actor_id FROM (
                 SELECT e.uuid, e.ts, e.name, e.path, e.props, e.session_id FROM events e
                  WHERE e.project_id = $1 AND e.group_{place} = $2 AND e.group_{place} IS NOT NULL
                    AND e.ts <= COALESCE($3::timestamptz, 'infinity'::timestamptz)
                    AND ($3::timestamptz IS NULL OR e.ts < $3 OR e.uuid < $4::text::uuid)
                  ORDER BY e.ts DESC, e.uuid DESC LIMIT $5) f
                 LEFT JOIN sessions s ON s.id = f.session_id AND s.project_id = $1
                 ORDER BY f.ts DESC, f.uuid DESC"
            ),
            &[&project, &group, &before, &last, &limit],
        )
        .await?;
    let event = |row: &tokio_postgres::Row| {
        let event = FeedEvent {
            uuid: row.get(0),
            ts: row.get(1),
            name: row.get(2),
            path: row.get(3),
            props: row.get(4),
            session_id: row.get(5),
        };
        (event, row.get(6))
    };
    Ok(rows.iter().map(event).collect())
}
