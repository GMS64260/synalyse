//! Reprise des tables du schéma 0008 (`events_v1`, `sessions_v1`, `visitors_v1`) dans le nouveau
//! schéma, pour la migration 0009 « étendre ». Chaque fonction est idempotente : la copie
//! reprend là où elle s'est arrêtée (`ON CONFLICT DO NOTHING` et uuid déterministe).

use chrono::{DateTime, Utc};
use tokio_postgres::GenericClient;

use crate::error::AppError;
use crate::store::{PAGE_TITLE, action_sql};

/// Nom d'un événement de `events_v1 e` dans le nouveau schéma (correspondance de la section 10.3) :
/// les pages vues deviennent `$pageview`, les noms réservés du pont Matomo passent sous `$`
/// seulement quand le prédicat historique les reconnaît.
pub const V1_NAME: &str = "(CASE WHEN e.kind = 0 THEN '$pageview'
      WHEN e.name IN ('outlink', 'download') AND e.props ? 'target_host' THEN '$' || e.name
      WHEN e.name = 'matomo_goal' AND e.props ? 'goal_id' THEN '$matomo_goal'
      ELSE COALESCE(e.name, '') END)";

/// Uuid version 8 d'un événement de `events_v1 e` : les six premiers octets portent l'ancien
/// identifiant de séquence, les suivants une empreinte de (projet, instant, identifiant).
/// `ORDER BY ts, uuid` redonne ainsi l'ordre `ORDER BY ts, id` d'avant la migration.
pub const V1_UUID: &str = "encode(set_byte(set_byte(substr(int8send(e.id), 3, 6) || substr(k.h, 1, 10),
      6, 128 | (get_byte(k.h, 0) & 15)), 8, 128 | (get_byte(k.h, 2) & 63)), 'hex')::uuid";

/// Empreinte qui complète l'uuid, en jointure latérale `k`.
pub const V1_HASH: &str = "CROSS JOIN LATERAL (SELECT sha256(convert_to('synalyse:0009:' || e.project_id || ':'
      || (EXTRACT(EPOCH FROM e.ts) * 1000000)::bigint || ':' || e.id, 'UTF8')) AS h) k";

/// Bornes [début, fin) des partitions de `events_v1` et `sessions_v1`, lues dans le catalogue :
/// les mois à copier sans parcourir les données. None si l'une des tables n'est pas partitionnée
/// par plages lisibles (partition DEFAULT, par exemple) : il faut alors lire `time_span`.
pub async fn partition_bounds(
    client: &impl GenericClient,
) -> Result<Option<Vec<(DateTime<Utc>, DateTime<Utc>)>>, AppError> {
    let partitioned: bool = client
        .query_one(
            "SELECT bool_and(relkind = 'p') FROM pg_class
              WHERE oid IN ('public.events_v1'::regclass, 'public.sessions_v1'::regclass)",
            &[],
        )
        .await?
        .get(0);
    if !partitioned {
        return Ok(None);
    }
    let rows = client
        .query(
            r"SELECT b[1]::timestamptz, b[2]::timestamptz
                FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
               CROSS JOIN LATERAL regexp_match(pg_get_expr(c.relpartbound, c.oid),
                                               $$FROM \('([^']+)'\) TO \('([^']+)'\)$$) b
               WHERE i.inhparent IN ('public.events_v1'::regclass, 'public.sessions_v1'::regclass)",
            &[],
        )
        .await?;
    let mut bounds = Vec::with_capacity(rows.len());
    for row in &rows {
        match (row.get::<_, Option<DateTime<Utc>>>(0), row.get::<_, Option<DateTime<Utc>>>(1)) {
            (Some(start), Some(end)) => bounds.push((start, end)),
            _ => return Ok(None),
        }
    }
    Ok(Some(bounds))
}

/// Volume sur disque (table, index et TOAST, partitions comprises) d'une table.
pub async fn total_size(client: &impl GenericClient, table: &str) -> Result<i64, AppError> {
    Ok(client
        .query_one(
            "SELECT CASE WHEN c.relkind = 'p'
                         THEN (SELECT COALESCE(SUM(pg_total_relation_size(t.relid)), 0) FROM pg_partition_tree(c.oid) t)
                         ELSE pg_total_relation_size(c.oid) END::bigint
               FROM pg_class c WHERE c.oid = $1::text::regclass",
            &[&table],
        )
        .await?
        .get(0))
}

/// Premier et dernier instant présents dans les anciennes tables : parcours complet, seulement
/// quand les bornes des partitions ne suffisent pas.
pub async fn time_span(client: &impl GenericClient) -> Result<Option<(DateTime<Utc>, DateTime<Utc>)>, AppError> {
    let row = client
        .query_one(
            "SELECT LEAST((SELECT MIN(ts) FROM events_v1), (SELECT MIN(started_at) FROM sessions_v1)),
                    GREATEST((SELECT MAX(ts) FROM events_v1), (SELECT MAX(started_at) FROM sessions_v1))",
            &[],
        )
        .await?;
    Ok(row.get::<_, Option<DateTime<Utc>>>(0).zip(row.get::<_, Option<DateTime<Utc>>>(1)))
}

/// Copie les visites commencées dans [début, fin), dans l'ordre de la clé primaire. `actions` et
/// l'instant de sortie sont recalculés depuis les événements de la visite, lus d'un bloc entre
/// le début du mois et la fin de la dernière de ses visites.
pub async fn copy_sessions(
    client: &impl GenericClient,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<u64, AppError> {
    let last: Option<DateTime<Utc>> = client
        .query_one("SELECT MAX(last_at) FROM sessions_v1 WHERE started_at >= $1 AND started_at < $2", &[&start, &end])
        .await?
        .get(0);
    let Some(last) = last else { return Ok(0) };
    let action = action_sql("x.name");
    Ok(client
        .execute(
            &format!(
                "WITH a AS (
                      SELECT x.project_id, x.session_id, COUNT(*) FILTER (WHERE {action})::int AS actions,
                             MAX(x.ts) FILTER (WHERE x.kind = 0) AS exit_at
                        FROM (SELECT e.project_id, e.session_id, e.ts, e.kind, {V1_NAME} AS name
                                FROM events_v1 e JOIN sessions_v1 s ON s.project_id = e.project_id AND s.id = e.session_id
                               WHERE s.started_at >= $1 AND s.started_at < $2 AND e.ts >= $1 AND e.ts <= $3
                                 AND e.ts BETWEEN s.started_at AND s.last_at) x
                       GROUP BY 1, 2)
                 INSERT INTO sessions (project_id, anchor_at, id, actor_id, identified, started_at, last_at, pageviews,
                                       actions, events, entry_host, entry_path, entry_at, exit_path, exit_at, channel,
                                       referrer_host, utm_source, utm_medium, utm_campaign, device, browser, os, lang,
                                       screen_w, country)
                 SELECT s.project_id, s.started_at, s.id, s.visitor_id, s.identified, s.started_at, s.last_at,
                        s.pageviews, COALESCE(a.actions, 0), s.events, s.entry_host, s.entry_path, s.started_at,
                        s.exit_path, a.exit_at, s.channel, s.referrer_host, s.utm_source, s.utm_medium, s.utm_campaign,
                        s.device, s.browser, s.os, s.lang, s.screen_w, s.country
                   FROM sessions_v1 s LEFT JOIN a ON a.project_id = s.project_id AND a.session_id = s.id
                  WHERE s.started_at >= $1 AND s.started_at < $2
                  ORDER BY s.project_id, s.started_at, s.id
                 ON CONFLICT DO NOTHING"
            ),
            &[&start, &end, &last],
        )
        .await?)
}

/// Propriétés d'un événement de `events_v1 e` dans le nouveau schéma : le titre de page rejoint
/// `props` sous la clé système `$title`, sans écraser une propriété `title` envoyée par le site.
pub fn v1_props() -> String {
    format!(
        "CASE WHEN e.title IS NULL THEN e.props
              ELSE COALESCE(e.props, '{{}}'::jsonb) || jsonb_build_object('{PAGE_TITLE}', e.title) END"
    )
}

/// Identifiant distinct d'un événement de `events_v1 e` : celui de la fiche `visitors_v1 v` du
/// visiteur, sans le préfixe `u:`.
pub const V1_DISTINCT: &str = "CASE WHEN v.distinct_id LIKE 'u:%' THEN substr(v.distinct_id, 3) ELSE v.distinct_id END";

/// Copie les événements de [début, fin), dans l'ordre de la clé primaire : l'index de la clé se
/// remplit par ajout, sans pages coupées en deux.
pub async fn copy_events(
    client: &impl GenericClient,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<u64, AppError> {
    let props = v1_props();
    Ok(client
        .execute(
            &format!(
                "INSERT INTO events (project_id, ts, uuid, name, actor_id, distinct_id, session_id, host, path, props)
                 SELECT e.project_id, e.ts, {V1_UUID}, {V1_NAME}, e.visitor_id, {V1_DISTINCT},
                        e.session_id, e.host, e.path, {props}
                   FROM events_v1 e
                   LEFT JOIN visitors_v1 v ON v.project_id = e.project_id AND v.id = e.visitor_id
                   {V1_HASH}
                  WHERE e.ts >= $1 AND e.ts < $2
                  ORDER BY 1, 2, 3
                 ON CONFLICT DO NOTHING"
            ),
            &[&start, &end],
        )
        .await?)
}

/// Personnes et correspondances, depuis `visitors_v1`. Renvoie le nombre de correspondances
/// sans préfixe qui n'ont pas pu être écrites, parce qu'un autre visiteur portait déjà cet identifiant.
pub async fn copy_persons(client: &impl GenericClient) -> Result<u64, AppError> {
    client
        .execute(
            "INSERT INTO persons (project_id, id, is_identified, properties, version, created_at, first_seen, last_seen,
                                  first_day)
             SELECT project_id, id, distinct_id LIKE 'u:%', traits, 0, first_seen, first_seen, last_seen, first_day
               FROM visitors_v1
             ON CONFLICT DO NOTHING",
            &[],
        )
        .await?;
    // Chaque identifiant tel qu'il était, puis la forme canonique des identifiants d'utilisateur.
    client
        .execute(
            "INSERT INTO person_distinct_ids (project_id, distinct_id, person_id, created_at)
             SELECT project_id, distinct_id, id, first_seen FROM visitors_v1
             ON CONFLICT DO NOTHING",
            &[],
        )
        .await?;
    client
        .execute(
            "INSERT INTO person_distinct_ids (project_id, distinct_id, person_id, created_at)
             SELECT project_id, substr(distinct_id, 3), id, first_seen FROM visitors_v1 WHERE distinct_id LIKE 'u:_%'
             ON CONFLICT DO NOTHING",
            &[],
        )
        .await?;
    // Une reprise après interruption retrouve les lignes déjà écrites : on compte les manquantes.
    let missing: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM visitors_v1 v WHERE v.distinct_id LIKE 'u:_%' AND NOT EXISTS (
                 SELECT 1 FROM person_distinct_ids m WHERE m.project_id = v.project_id
                    AND m.distinct_id = substr(v.distinct_id, 3) AND m.person_id = v.id)",
            &[],
        )
        .await?
        .get(0);
    Ok(missing.max(0) as u64)
}

/// Renomme les libellés archivés de la dimension `event` avec le même prédicat que les
/// événements : la partie « pont Matomo » d'un libellé passe sous `$`. Quand une journée
/// contient les deux (un `outlink` personnalisé et un lien sortant du pont), la ligne est
/// scindée : la partie personnalisée garde ses chiffres, la ligne `$…` reçoit le reste des
/// déclenchements et, faute de mieux, les visiteurs et visites de la ligne d'origine.
/// Renvoie (lignes renommées, lignes scindées).
pub async fn rename_archive_labels(client: &impl GenericClient) -> Result<(u64, u64), AppError> {
    const PAIRS: &str = "audience_archive_breakdowns b JOIN audience_archive_breakdowns c
          ON c.project_id = b.project_id AND c.day = b.day AND c.dimension = 'custom_event' AND c.label = b.label
       WHERE b.dimension = 'event' AND b.label IN ('outlink', 'download', 'matomo_goal')
         AND c.hits > 0 AND b.hits > c.hits";
    let split = client
        .execute(
            &format!(
                "INSERT INTO audience_archive_breakdowns (project_id, day, dimension, label, visitors, sessions,
                                                         pageviews, bounces, hits)
                 SELECT b.project_id, b.day, 'event', '$' || b.label, b.visitors, b.sessions, 0, 0, b.hits - c.hits
                   FROM {PAIRS}"
            ),
            &[],
        )
        .await?;
    client
        .execute(
            &format!(
                "UPDATE audience_archive_breakdowns u SET visitors = c.visitors, sessions = c.sessions, hits = c.hits
                   FROM {PAIRS}
                    AND u.project_id = b.project_id AND u.day = b.day AND u.dimension = b.dimension AND u.label = b.label"
            ),
            &[],
        )
        .await?;
    let renamed = client
        .execute(
            "UPDATE audience_archive_breakdowns b SET label = '$' || b.label
              WHERE b.dimension = 'event' AND b.label IN ('outlink', 'download', 'matomo_goal')
                AND NOT EXISTS (SELECT 1 FROM audience_archive_breakdowns c
                                 WHERE c.project_id = b.project_id AND c.day = b.day AND c.dimension = 'custom_event'
                                   AND c.label = b.label AND c.hits > 0)",
            &[],
        )
        .await?;
    Ok((renamed, split))
}

/// Comptes avant et après, par projet, écrits dans `migration_report`.
pub async fn write_report(
    client: &impl GenericClient,
    version: i32,
    archive: (u64, u64),
    collisions: u64,
) -> Result<(), AppError> {
    // Écarts de définition à connaître : un ancien événement personnalisé nommé « $… » n'est
    // plus ni une action ni un événement personnalisé ; un identifiant d'utilisateur qui commence
    // lui-même par « u: » a une forme canonique qui peut rejoindre la correspondance brute d'un autre.
    let dollars: i64 =
        client.query_one("SELECT COUNT(*) FROM events_v1 WHERE kind = 1 AND left(name, 1) = '$'", &[]).await?.get(0);
    let prefixed: i64 =
        client.query_one("SELECT COUNT(*) FROM visitors_v1 WHERE distinct_id LIKE 'u:u:_%'", &[]).await?.get(0);
    client
        .execute(
            "INSERT INTO migration_report (version, project_id, item, before, after)
             SELECT $1, p.id, v.item, v.before, v.after FROM projects p
              CROSS JOIN LATERAL (VALUES
                 ('visites', (SELECT COUNT(*) FROM sessions_v1 WHERE project_id = p.id),
                             (SELECT COUNT(*) FROM sessions WHERE project_id = p.id)),
                 ('événements', (SELECT COUNT(*) FROM events_v1 WHERE project_id = p.id),
                                (SELECT COUNT(*) FROM events WHERE project_id = p.id)),
                 ('personnes', (SELECT COUNT(*) FROM visitors_v1 WHERE project_id = p.id),
                               (SELECT COUNT(*) FROM persons WHERE project_id = p.id)),
                 ('correspondances', (SELECT COUNT(*) + COUNT(*) FILTER (WHERE distinct_id LIKE 'u:_%')
                                        FROM visitors_v1 WHERE project_id = p.id),
                                     (SELECT COUNT(*) FROM person_distinct_ids WHERE project_id = p.id)),
                 ('pages vues', (SELECT COALESCE(SUM(pageviews), 0) FROM sessions_v1 WHERE project_id = p.id),
                                (SELECT COALESCE(SUM(pageviews), 0) FROM sessions WHERE project_id = p.id)),
                 ('actions (ancienne définition : événements)',
                     (SELECT COALESCE(SUM(events), 0) FROM sessions_v1 WHERE project_id = p.id),
                     (SELECT COALESCE(SUM(actions), 0) FROM sessions WHERE project_id = p.id))
              ) v(item, before, after)
             ON CONFLICT DO NOTHING",
            &[&version],
        )
        .await?;
    client
        .execute(
            "INSERT INTO migration_report (version, project_id, item, before, after)
             VALUES ($1, 0, 'archives : libellés renommés', 0, $2), ($1, 0, 'archives : libellés scindés', 0, $3),
                    ($1, 0, 'correspondances sans préfixe en collision', 0, $4),
                    ($1, 0, 'événements personnalisés nommés « $… » (ni actions ni événements personnalisés désormais)',
                     0, $5),
                    ($1, 0, 'identifiants d''utilisateur commençant eux-mêmes par « u: »', 0, $6)
             ON CONFLICT DO NOTHING",
            &[&version, &(archive.0 as i64), &(archive.1 as i64), &(collisions as i64), &dollars, &prefixed],
        )
        .await?;
    Ok(())
}
