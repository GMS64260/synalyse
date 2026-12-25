//! Écritures du rédacteur : événements par lot (`INSERT … SELECT FROM unnest`, une instruction
//! par lot, architecture § 5.4), visites créées par lot puis complétées par leurs deltas.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use deadpool_postgres::Transaction;

use crate::error::AppError;
use crate::ids::{self, Uuid};
use crate::meta::groups::TYPES;
use crate::store::{EventRow, NewSession, SessionDelta, SessionKey};

/// Sérialise les imports datés d'un même projet, d'un serveur à l'autre, jusqu'à la fin de la
/// transaction : un import rejoué pendant que le premier s'écrit voit ses événements et les
/// compte comme doublons, au lieu de heurter la clé primaire. Sans attendre (le rédacteur sert
/// aussi le direct) : faux si un autre import du projet s'écrit.
pub async fn try_lock_import(tx: &Transaction<'_>, project: i64) -> Result<bool, AppError> {
    let key = ids::hash_to_id(&[b"synalyse:import", &project.to_be_bytes()]);
    Ok(tx.query_one("SELECT pg_try_advisory_xact_lock($1)", &[&key]).await?.get(0))
}

/// Prend, jusqu'à la fin de la transaction, les verrous consultatifs des clés données, triées et
/// sans doublon, en une seule instruction : `unnest` les rend dans l'ordre du tableau, donc deux
/// transactions qui partagent des clés les prennent dans le même ordre et ne s'interbloquent pas
/// (architecture § 3.3).
pub async fn lock_actors(tx: &Transaction<'_>, sorted_keys: &[i64]) -> Result<(), AppError> {
    debug_assert!(sorted_keys.windows(2).all(|w| w[0] < w[1]), "clés triées et distinctes");
    if !sorted_keys.is_empty() {
        tx.execute("SELECT pg_advisory_xact_lock(k) FROM unnest($1::bigint[]) AS u(k)", &[&sorted_keys]).await?;
    }
    Ok(())
}

/// Prend ces verrous s'ils sont tous libres, sans attendre : à qui en tient déjà, attendre ferait un interblocage.
pub async fn try_lock_actors(tx: &Transaction<'_>, keys: &[i64]) -> Result<bool, AppError> {
    if keys.is_empty() {
        return Ok(true);
    }
    let sql = "SELECT bool_and(pg_try_advisory_xact_lock(k)) FROM unnest($1::bigint[]) AS u(k)";
    Ok(tx.query_one(sql, &[&keys]).await?.get(0))
}

/// Événements d'un import déjà présents : rangs (dans `keys`) de ceux dont la clé primaire
/// `(project_id, ts, uuid)` existe.
pub async fn existing(
    tx: &Transaction<'_>,
    project: i64,
    keys: &[(DateTime<Utc>, Uuid)],
) -> Result<HashSet<usize>, AppError> {
    if keys.is_empty() {
        return Ok(HashSet::new());
    }
    let ts: Vec<DateTime<Utc>> = keys.iter().map(|k| k.0).collect();
    let uuid: Vec<Uuid> = keys.iter().map(|k| k.1).collect();
    let rows = tx
        .query(
            "SELECT k.i FROM unnest($2::timestamptz[], $3::uuid[]) WITH ORDINALITY AS k(ts, uuid, i)
              WHERE EXISTS (SELECT 1 FROM events e WHERE e.project_id = $1 AND e.ts = k.ts AND e.uuid = k.uuid)",
            &[&project, &ts, &uuid],
        )
        .await?;
    Ok(rows.iter().map(|row| row.get::<_, i64>(0) as usize - 1).collect())
}

/// Vrai si l'événement `(project_id, ts, uuid)` est en base.
pub async fn event_present(
    client: &impl tokio_postgres::GenericClient,
    project: i64,
    ts: DateTime<Utc>,
    uuid: Uuid,
) -> Result<bool, AppError> {
    let row = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM events WHERE project_id = $1 AND ts = $2 AND uuid = $3)",
            &[&project, &ts, &uuid],
        )
        .await?;
    Ok(row.get(0))
}

/// Écrit les événements d'un lot en une seule instruction. Le titre de page est déjà dans `props`.
pub async fn insert_events(tx: &Transaction<'_>, events: &[EventRow<'_>]) -> Result<u64, AppError> {
    if events.is_empty() {
        return Ok(0);
    }
    let n = events.len();
    let (mut project, mut ts, mut uuid, mut name, mut actor) = (
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
    );
    let (mut distinct, mut session, mut host, mut path, mut props) = (
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
    );
    let mut groups = [const { Vec::<Option<i64>>::new() }; TYPES];
    for e in events {
        for (column, group) in groups.iter_mut().zip(e.groups) {
            column.push(group);
        }
        project.push(e.project_id);
        ts.push(e.ts);
        uuid.push(e.uuid);
        name.push(e.name.as_ref());
        actor.push(e.actor_id);
        distinct.push(e.distinct_id.as_deref());
        session.push(e.session_id);
        host.push(e.host.as_ref());
        path.push(e.path.as_ref());
        props.push(e.props.as_deref());
    }
    let insert = tx
        .prepare_cached(
            "INSERT INTO events (project_id, ts, uuid, name, actor_id, distinct_id, session_id, host, path, props,
                                 group_0, group_1, group_2, group_3, group_4)
             SELECT p, t, u, n, a, d, s, h, pa, pr, g0, g1, g2, g3, g4
               FROM unnest($1::bigint[], $2::timestamptz[], $3::uuid[], $4::text[], $5::bigint[], $6::text[],
                           $7::bigint[], $8::text[], $9::text[], $10::jsonb[], $11::bigint[], $12::bigint[],
                           $13::bigint[], $14::bigint[], $15::bigint[])
                    AS r(p, t, u, n, a, d, s, h, pa, pr, g0, g1, g2, g3, g4)",
        )
        .await?;
    let [g0, g1, g2, g3, g4] = &groups;
    let params: [&(dyn tokio_postgres::types::ToSql + Sync); 15] =
        [&project, &ts, &uuid, &name, &actor, &distinct, &session, &host, &path, &props, g0, g1, g2, g3, g4];
    Ok(tx.execute(&insert, &params).await?)
}

/// Crée des visites, triées par clé. Les compteurs sont ceux de la création (zéro pour le direct,
/// définitifs pour une visite importée d'un bloc).
pub async fn insert_sessions(tx: &Transaction<'_>, sessions: &[&NewSession]) -> Result<(), AppError> {
    if sessions.is_empty() {
        return Ok(());
    }
    let mut sorted = sessions.to_vec();
    sorted.sort_by_key(|s| (s.project_id, s.anchor_at, s.id));
    macro_rules! copied {
        ($field:ident) => {
            sorted.iter().map(|s| s.$field).collect::<Vec<_>>()
        };
    }
    macro_rules! text {
        ($field:ident) => {
            sorted.iter().map(|s| s.$field.as_deref()).collect::<Vec<Option<&str>>>()
        };
    }
    macro_rules! column {
        ($field:ident) => {
            sorted.iter().map(|s| s.$field.as_str()).collect::<Vec<&str>>()
        };
    }
    let insert = tx
        .prepare_cached(
            "INSERT INTO sessions (project_id, anchor_at, id, actor_id, identified, started_at, last_at, pageviews,
                                   actions, events, entry_host, entry_path, entry_at, exit_path, exit_at, channel,
                                   referrer_host, utm_source, utm_medium, utm_campaign, device, browser, os, lang,
                                   screen_w, country, region, city)
             SELECT p, an, i, a, idf, st, la, pv, ac, ev, eh, ep, st, xp, xa, ch, rh, us, um, uc, dv, br, os, lg, sw, co,
                    rg, ci
               FROM unnest($1::bigint[], $2::timestamptz[], $3::bigint[], $4::bigint[], $5::bool[], $6::timestamptz[],
                           $7::timestamptz[], $8::int[], $9::int[], $10::int[], $11::text[], $12::text[], $13::text[],
                           $14::timestamptz[], $15::smallint[], $16::text[], $17::text[], $18::text[], $19::text[],
                           $20::smallint[], $21::text[], $22::text[], $23::text[], $24::int[], $25::text[],
                           $26::text[], $27::text[])
                 AS r(p, an, i, a, idf, st, la, pv, ac, ev, eh, ep, xp, xa, ch, rh, us, um, uc, dv, br, os, lg, sw, co,
                      rg, ci)",
        )
        .await?;
    tx.execute(
        &insert,
        &[
            &copied!(project_id),
            &copied!(anchor_at),
            &copied!(id),
            &copied!(actor_id),
            &copied!(identified),
            &copied!(started_at),
            &copied!(last_at),
            &copied!(pageviews),
            &copied!(actions),
            &copied!(events),
            &column!(entry_host),
            &column!(entry_path),
            &column!(exit_path),
            &copied!(exit_at),
            &copied!(channel),
            &text!(referrer_host),
            &text!(utm_source),
            &text!(utm_medium),
            &text!(utm_campaign),
            &copied!(device),
            &column!(browser),
            &column!(os),
            &text!(lang),
            &copied!(screen_w),
            &text!(country),
            &text!(region),
            &text!(city),
        ],
    )
    .await?;
    Ok(())
}

/// Applique les deltas d'un lot en une instruction, triés par clé de visite. Aucune colonne
/// indexée n'y change : PostgreSQL peut faire des mises à jour HOT.
///
/// Une visite tenue en mémoire a pu disparaître de la base (personne effacée) : [`AppError::moved`], et le nouvel
/// essai relit les visites.
pub async fn apply_deltas(tx: &Transaction<'_>, deltas: &[(SessionKey, SessionDelta)]) -> Result<(), AppError> {
    if deltas.is_empty() {
        return Ok(());
    }
    let mut sorted: Vec<_> = deltas.iter().collect();
    sorted.sort_by_key(|(key, _)| *key);
    let project: Vec<i64> = sorted.iter().map(|((p, _, _), _)| *p).collect();
    let anchor: Vec<DateTime<Utc>> = sorted.iter().map(|((_, a, _), _)| *a).collect();
    let id: Vec<i64> = sorted.iter().map(|((_, _, i), _)| *i).collect();
    let last_at: Vec<Option<DateTime<Utc>>> = sorted.iter().map(|(_, d)| d.last_at).collect();
    let pageviews: Vec<i32> = sorted.iter().map(|(_, d)| d.pageviews).collect();
    let actions: Vec<i32> = sorted.iter().map(|(_, d)| d.actions).collect();
    let events: Vec<i32> = sorted.iter().map(|(_, d)| d.events).collect();
    let exit_path: Vec<Option<&str>> = sorted.iter().map(|(_, d)| d.exit_path.as_deref()).collect();
    let exit_at: Vec<Option<DateTime<Utc>>> = sorted.iter().map(|(_, d)| d.exit_at).collect();
    let update = tx
        .prepare_cached(
            "UPDATE sessions s
                SET last_at = GREATEST(s.last_at, d.last_at),
                    pageviews = s.pageviews + d.pageviews, actions = s.actions + d.actions, events = s.events + d.events,
                    exit_path = CASE WHEN d.exit_at IS NOT NULL AND (s.exit_at IS NULL OR d.exit_at >= s.exit_at)
                                     THEN d.exit_path ELSE s.exit_path END,
                    exit_at = GREATEST(s.exit_at, d.exit_at)
               FROM unnest($1::bigint[], $2::timestamptz[], $3::bigint[], $4::timestamptz[], $5::int[], $6::int[],
                           $7::int[], $8::text[], $9::timestamptz[])
                    AS d(project_id, anchor_at, id, last_at, pageviews, actions, events, exit_path, exit_at)
              WHERE s.project_id = d.project_id AND s.anchor_at = d.anchor_at AND s.id = d.id",
        )
        .await?;
    let updated = tx
        .execute(&update, &[&project, &anchor, &id, &last_at, &pageviews, &actions, &events, &exit_path, &exit_at])
        .await?;
    if updated < deltas.len() as u64 { Err(AppError::Moved) } else { Ok(()) }
}

/// Donne à la personne `into` les visites de `from`. Comme pour [`adopt_session`], la lecture d'une analyse n'a pas de
/// jointure à faire.
pub async fn move_sessions(tx: &Transaction<'_>, project: i64, from: i64, into: i64) -> Result<u64, AppError> {
    let sql = "UPDATE sessions SET actor_id = $3 WHERE project_id = $1 AND actor_id = $2";
    Ok(tx.execute(sql, &[&project, &from, &into]).await?)
}

/// Visite en cours d'un acteur : commencée moins de `max_hours` avant l'instant, active depuis
/// moins de `gap_minutes`. Lue par l'index `(project_id, actor_id, anchor_at)`.
#[derive(Debug, Clone, Copy)]
pub struct OpenSession {
    pub id: i64,
    pub actor_id: i64,
    pub anchor_at: DateTime<Utc>,
    pub started_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
}

pub async fn find_open_session(
    tx: &Transaction<'_>,
    project_id: i64,
    actor: i64,
    ts: DateTime<Utc>,
    max_hours: i64,
    gap_minutes: i64,
) -> Result<Option<OpenSession>, AppError> {
    let query = tx
        .prepare_cached(
            "SELECT id, actor_id, anchor_at, started_at, last_at
               FROM sessions
              WHERE project_id = $1 AND actor_id = $2
                AND anchor_at >= $3 AND anchor_at <= $4 AND last_at >= $5
              ORDER BY last_at DESC
              LIMIT 1",
        )
        .await?;
    let oldest_start = ts - chrono::Duration::hours(max_hours);
    let oldest_activity = ts - chrono::Duration::minutes(gap_minutes);
    let row = tx.query_opt(&query, &[&project_id, &actor, &oldest_start, &ts, &oldest_activity]).await?;
    Ok(row.map(|row| OpenSession {
        id: row.get(0),
        actor_id: row.get(1),
        anchor_at: row.get(2),
        started_at: row.get(3),
        last_at: row.get(4),
    }))
}

/// (projet, acteur) et premier et dernier instant de ses événements dans le lot.
pub type ActorWindow = ((i64, i64), (DateTime<Utc>, DateTime<Utc>));

/// Visites ouvertes de plusieurs acteurs en une requête : pour chaque (projet, acteur) et sa
/// fenêtre [premier, dernier instant] dans le lot, la visite la plus récemment active parmi
/// celles commencées entre `max_hours` avant le premier instant et le dernier, et actives
/// depuis moins de `gap_minutes` avant le premier. Lue par l'index `(project_id, actor_id, anchor_at)`.
pub async fn find_open_sessions(
    tx: &Transaction<'_>,
    keys: &[ActorWindow],
    max_hours: i64,
    gap_minutes: i64,
) -> Result<HashMap<(i64, i64), OpenSession>, AppError> {
    if keys.is_empty() {
        return Ok(HashMap::new());
    }
    let project: Vec<i64> = keys.iter().map(|((p, _), _)| *p).collect();
    let actor: Vec<i64> = keys.iter().map(|((_, a), _)| *a).collect();
    let anchor_from: Vec<DateTime<Utc>> =
        keys.iter().map(|(_, (first, _))| *first - chrono::Duration::hours(max_hours)).collect();
    let anchor_to: Vec<DateTime<Utc>> = keys.iter().map(|(_, (_, last))| *last).collect();
    let active_from: Vec<DateTime<Utc>> =
        keys.iter().map(|(_, (first, _))| *first - chrono::Duration::minutes(gap_minutes)).collect();
    let query = tx
        .prepare_cached(
            "SELECT k.p, k.a, s.id, s.actor_id, s.anchor_at, s.started_at, s.last_at
               FROM unnest($1::bigint[], $2::bigint[], $3::timestamptz[], $4::timestamptz[], $5::timestamptz[])
                    AS k(p, a, af, at, lf)
              CROSS JOIN LATERAL (
                    SELECT id, actor_id, anchor_at, started_at, last_at FROM sessions
                     WHERE project_id = k.p AND actor_id = k.a AND anchor_at >= k.af AND anchor_at <= k.at
                       AND last_at >= k.lf
                     ORDER BY last_at DESC LIMIT 1) s",
        )
        .await?;
    Ok(tx
        .query(&query, &[&project, &actor, &anchor_from, &anchor_to, &active_from])
        .await?
        .iter()
        .map(|row| {
            let session = OpenSession {
                id: row.get(2),
                actor_id: row.get(3),
                anchor_at: row.get(4),
                started_at: row.get(5),
                last_at: row.get(6),
            };
            ((row.get(0), row.get(1)), session)
        })
        .collect())
}

/// Rattache une visite à la personne qui vient d'être reconnue. Les événements déjà écrits ne
/// changent pas : une surcharge limitée à cette visite les lui attribue à la lecture.
///
/// Écart accepté à la règle 2 du § 3.6 (colonnes indexées immuables) : `actor_id` change, et la
/// mise à jour n'est pas HOT. C'est rare (une connexion en cours de visite) et cela garde les
/// lectures d'audience sans jointure sur les surcharges (`COUNT(DISTINCT s.actor_id)`). Au palier
/// L, la visite ne sera plus une ligne mise à jour et la surcharge de visite s'appliquera à la lecture.
pub async fn adopt_session(
    tx: &Transaction<'_>,
    project_id: i64,
    anchor_at: DateTime<Utc>,
    id: i64,
    actor: i64,
) -> Result<(), AppError> {
    tx.execute(
        "UPDATE sessions SET actor_id = $4, identified = true WHERE project_id = $1 AND anchor_at = $2 AND id = $3",
        &[&project_id, &anchor_at, &id, &actor],
    )
    .await?;
    Ok(())
}
