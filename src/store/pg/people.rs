//! Personnes : leurs visites détaillées, leur fil d'événements et leur activité pour la rétention.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use tokio_postgres::GenericClient;

use crate::error::AppError;
use crate::exempt;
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
                    channel, referrer_host, device, browser, os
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
        })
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
    let rows = client
        .query(
            "SELECT ts, uuid::text, name, path, props, session_id FROM (
                (SELECT x.* FROM unnest($2::bigint[]) AS a(actor) CROSS JOIN LATERAL (
                     SELECT e.ts, e.uuid, e.name, e.path, e.props, e.session_id FROM events e
                      WHERE e.project_id = $1 AND e.actor_id = a.actor
                        AND e.ts <= COALESCE($3::timestamptz, 'infinity'::timestamptz)
                        AND ($3::timestamptz IS NULL OR e.ts < $3 OR e.uuid < $7::text::uuid)
                      ORDER BY e.ts DESC, e.uuid DESC LIMIT $6) x)
                UNION ALL
                (SELECT e.ts, e.uuid, e.name, e.path, e.props, e.session_id
                   FROM unnest($4::bigint[], $5::bigint[]) AS o(actor, session)
                   JOIN events e ON e.project_id = $1 AND e.actor_id = o.actor AND e.session_id = o.session
                  WHERE e.actor_id <> ALL($2) AND e.ts <= COALESCE($3::timestamptz, 'infinity'::timestamptz)
                    AND ($3::timestamptz IS NULL OR e.ts < $3 OR e.uuid < $7::text::uuid)
                  ORDER BY e.ts DESC, e.uuid DESC LIMIT $6)
             ) fil ORDER BY fil.ts DESC, fil.uuid DESC LIMIT $6",
            &[&project, &actors, &before, &old, &session, &limit, &last],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| FeedEvent {
            ts: r.get(0),
            uuid: r.get(1),
            name: r.get(2),
            path: r.get(3),
            props: r.get(4),
            session_id: r.get(5),
        })
        .collect())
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
