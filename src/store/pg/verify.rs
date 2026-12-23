//! Vérification de la migration 0009 : les nouvelles tables disent la même chose que les
//! anciennes (`*_v1`), par projet et par jour local, puis événement par événement. À lancer
//! juste après la migration, avant que le serveur n'écrive de nouveaux événements.
//!
//! Les écarts n'affichent jamais un identifiant d'utilisateur ni une propriété : seulement des
//! identifiants numériques et la nature de l'écart (architecture § 8.1).

use chrono::NaiveDate;
use tokio_postgres::GenericClient;

use super::v1::{V1_DISTINCT, V1_HASH, V1_NAME, V1_UUID, v1_props};
use crate::error::AppError;
use crate::store::{PAGE_TITLE, action_sql};

/// Un écart : ce que disaient les anciennes tables, ce que disent les nouvelles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub check: &'static str,
    pub project_id: i64,
    pub day: Option<NaiveDate>,
    pub item: String,
    pub before: String,
    pub after: String,
}

/// Vrai si les tables de l'ancien schéma sont encore là (migration 0009 appliquée, 0010 pas encore).
pub async fn has_v1(client: &impl GenericClient) -> Result<bool, AppError> {
    Ok(client
        .query_one(
            "SELECT to_regclass('public.events_v1') IS NOT NULL AND to_regclass('public.sessions_v1') IS NOT NULL
                AND to_regclass('public.visitors_v1') IS NOT NULL",
            &[],
        )
        .await?
        .get(0))
}

/// Chaque contrôle renvoie des lignes (projet, jour, élément, avant, après) seulement en cas d'écart.
fn checks() -> Vec<(&'static str, String)> {
    let metrics = |s: &str, visitor: &str, day: &str| {
        format!(
            "SELECT s.project_id, ({day} AT TIME ZONE p.timezone)::date AS day, COUNT(*)::numeric AS sessions,
                    COUNT(DISTINCT s.{visitor})::numeric AS visitors, SUM(s.pageviews)::numeric AS pageviews,
                    SUM(s.events)::numeric AS events, COUNT(*) FILTER (WHERE s.pageviews <= 1)::numeric AS bounces,
                    SUM(EXTRACT(EPOCH FROM (s.last_at - s.started_at)))::numeric AS seconds
               FROM {s} s JOIN projects p ON p.id = s.project_id GROUP BY 1, 2"
        )
    };
    let sessions = format!(
        "WITH o AS ({}), n AS ({})
         SELECT project_id, day, v.item, v.before::text, v.after::text
           FROM o FULL JOIN n USING (project_id, day)
          CROSS JOIN LATERAL (VALUES ('visites', o.sessions, n.sessions), ('visiteurs distincts', o.visitors, n.visitors),
                 ('pages vues', o.pageviews, n.pageviews), ('événements des visites', o.events, n.events),
                 ('rebonds', o.bounces, n.bounces), ('durée cumulée (s)', o.seconds, n.seconds)) v(item, before, after)
          WHERE v.before IS DISTINCT FROM v.after",
        metrics("sessions_v1", "visitor_id", "s.started_at"),
        metrics("sessions", "actor_id", "s.anchor_at"),
    );
    let new_action = action_sql("e.name");
    let old_action = action_sql("x.name");
    let events = format!(
        "WITH o AS (
              SELECT x.project_id, x.day, x.name, COUNT(*)::numeric AS n, COUNT(DISTINCT x.session_id)::numeric AS sessions,
                     COUNT(DISTINCT x.visitor_id)::numeric AS actors, COUNT(x.distinct_id)::numeric AS distinct_ids,
                     COUNT(*) FILTER (WHERE x.titled)::numeric AS titles,
                     COUNT(*) FILTER (WHERE x.own_title)::numeric AS own_titles,
                     COUNT(*) FILTER (WHERE {old_action})::numeric AS actions
                FROM (SELECT e.project_id, (e.ts AT TIME ZONE p.timezone)::date AS day, {V1_NAME} AS name, e.session_id,
                             e.visitor_id, v.distinct_id, e.title IS NOT NULL AS titled,
                             COALESCE(e.props ? 'title', false) AS own_title
                        FROM events_v1 e JOIN projects p ON p.id = e.project_id
                        LEFT JOIN visitors_v1 v ON v.project_id = e.project_id AND v.id = e.visitor_id) x
               GROUP BY 1, 2, 3),
              n AS (
              SELECT e.project_id, (e.ts AT TIME ZONE p.timezone)::date AS day, e.name, COUNT(*)::numeric AS n,
                     COUNT(DISTINCT e.session_id)::numeric AS sessions, COUNT(DISTINCT e.actor_id)::numeric AS actors,
                     COUNT(e.distinct_id)::numeric AS distinct_ids,
                     COUNT(*) FILTER (WHERE COALESCE(e.props ? '{PAGE_TITLE}', false))::numeric AS titles,
                     COUNT(*) FILTER (WHERE COALESCE(e.props ? 'title', false))::numeric AS own_titles,
                     COUNT(*) FILTER (WHERE {new_action})::numeric AS actions
                FROM events e JOIN projects p ON p.id = e.project_id GROUP BY 1, 2, 3)
         SELECT project_id, day, v.item || ' « ' || name || ' »', v.before::text, v.after::text
           FROM o FULL JOIN n USING (project_id, day, name)
          CROSS JOIN LATERAL (VALUES ('événements', o.n, n.n), ('visites touchées', o.sessions, n.sessions),
                 ('acteurs', o.actors, n.actors), ('identifiants distincts', o.distinct_ids, n.distinct_ids),
                 ('titres de page', o.titles, n.titles), ('propriétés « title » du site', o.own_titles, n.own_titles),
                 ('actions', o.actions, n.actions)) v(item, before, after)
          WHERE v.before IS DISTINCT FROM v.after"
    );
    // Événement par événement : chaque ancienne ligne a sa copie exacte (même uuid déterministe),
    // propriétés et titre compris. Un écart est compté par projet, sans afficher de valeur.
    let props = v1_props();
    let content = format!(
        "SELECT e.project_id, NULL::date, 'événements copiés à l''identique',
                COUNT(*)::text, COUNT(n.uuid)::text
           FROM events_v1 e
           LEFT JOIN visitors_v1 v ON v.project_id = e.project_id AND v.id = e.visitor_id
           {V1_HASH}
           LEFT JOIN events n ON n.project_id = e.project_id AND n.ts = e.ts AND n.uuid = {V1_UUID}
                AND n.name = {V1_NAME} AND n.actor_id = e.visitor_id AND n.session_id IS NOT DISTINCT FROM e.session_id
                AND n.distinct_id IS NOT DISTINCT FROM {V1_DISTINCT} AND n.host = e.host AND n.path = e.path
                AND n.props IS NOT DISTINCT FROM {props}
          GROUP BY 1 HAVING COUNT(*) <> COUNT(n.uuid)"
    );
    // Une seule jointure des événements et des visites, et non une lecture par visite : sans index
    // par visite (retiré en 0015), chaque lecture relirait tous les événements de sa fenêtre.
    let actions = format!(
        "SELECT s.project_id, (s.anchor_at AT TIME ZONE p.timezone)::date AS day, 'actions des visites',
                SUM(COALESCE(a.n, 0))::text, SUM(s.actions)::text
           FROM sessions s JOIN projects p ON p.id = s.project_id
           LEFT JOIN (SELECT e.project_id, e.session_id, COUNT(*) AS n
                        FROM events e JOIN sessions t ON t.project_id = e.project_id AND t.id = e.session_id
                       WHERE e.ts BETWEEN t.started_at AND t.last_at AND {new_action}
                       GROUP BY 1, 2) a ON a.project_id = s.project_id AND a.session_id = s.id
          GROUP BY 1, 2 HAVING SUM(COALESCE(a.n, 0)) <> SUM(s.actions)"
    );
    let orphans = "WITH o AS (SELECT e.project_id, COUNT(*) AS n FROM events_v1 e
                               WHERE NOT EXISTS (SELECT 1 FROM sessions_v1 s WHERE s.project_id = e.project_id
                                                    AND s.id = e.session_id) GROUP BY 1),
                        n AS (SELECT e.project_id, COUNT(*) AS n FROM events e
                               WHERE e.session_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM sessions s
                                     WHERE s.project_id = e.project_id AND s.id = e.session_id) GROUP BY 1)
                   SELECT project_id, NULL::date, 'événements sans visite', COALESCE(o.n, 0)::text, COALESCE(n.n, 0)::text
                     FROM o FULL JOIN n USING (project_id) WHERE COALESCE(o.n, 0) <> COALESCE(n.n, 0)"
        .to_string();
    // La nature de l'écart seulement : ni identifiant d'utilisateur ni propriété dans la sortie.
    let persons = "SELECT COALESCE(v.project_id, p.project_id), NULL::date,
                          'personne ' || COALESCE(v.id, p.id),
                          CASE WHEN v.id IS NULL THEN 'absente' ELSE 'fiche' END,
                          CASE WHEN p.id IS NULL THEN 'absente'
                               ELSE 'différente : ' || concat_ws(', ',
                                    CASE WHEN p.first_seen <> v.first_seen THEN 'première visite' END,
                                    CASE WHEN p.last_seen <> v.last_seen THEN 'dernière visite' END,
                                    CASE WHEN p.first_day <> v.first_day THEN 'premier jour' END,
                                    CASE WHEN p.properties <> v.traits THEN 'propriétés' END,
                                    CASE WHEN p.is_identified <> (v.distinct_id LIKE 'u:%') THEN 'identification' END) END
                     FROM visitors_v1 v FULL JOIN persons p ON p.project_id = v.project_id AND p.id = v.id
                    WHERE v.id IS NULL OR p.id IS NULL OR p.first_seen <> v.first_seen OR p.last_seen <> v.last_seen
                       OR p.first_day <> v.first_day OR p.properties <> v.traits
                       OR p.is_identified <> (v.distinct_id LIKE 'u:%')"
        .to_string();
    // L'identifiant tel qu'il était, puis sa forme sans préfixe, sauf si un autre visiteur la portait déjà.
    let mappings = "SELECT v.project_id, NULL::date, 'correspondance ' || f.form || ' de la personne ' || v.id,
                           v.id::text, COALESCE(m.person_id::text, 'absente')
                      FROM visitors_v1 v
                     CROSS JOIN LATERAL (SELECT v.distinct_id, 'telle quelle' UNION ALL
                                         SELECT substr(v.distinct_id, 3), 'sans préfixe' WHERE v.distinct_id LIKE 'u:_%'
                                            AND NOT EXISTS (SELECT 1 FROM visitors_v1 w WHERE w.project_id = v.project_id
                                                               AND w.distinct_id = substr(v.distinct_id, 3))) f(distinct_id, form)
                      LEFT JOIN person_distinct_ids m ON m.project_id = v.project_id AND m.distinct_id = f.distinct_id
                     WHERE m.person_id IS DISTINCT FROM v.id"
        .to_string();
    // Les libellés de la dimension « event » changent, pas les totaux d'une journée archivée. Les lieux, qu'elle ne connaissait
    // pas, sont ajoutés par la migration 0024.
    let archives = "WITH o AS (SELECT project_id, day, dimension, SUM(hits) AS hits, COUNT(*) AS n
                                 FROM audience_archive_breakdowns_v1 GROUP BY 1, 2, 3),
                         n AS (SELECT project_id, day, dimension, SUM(hits) AS hits, COUNT(*) AS n
                                 FROM audience_archive_breakdowns
                                WHERE dimension NOT IN ('country', 'region', 'city') GROUP BY 1, 2, 3)
                    SELECT project_id, day, 'déclenchements archivés « ' || dimension || ' »',
                           o.hits::text, n.hits::text
                      FROM o FULL JOIN n USING (project_id, day, dimension)
                     WHERE o.hits IS DISTINCT FROM n.hits"
        .to_string();
    vec![
        ("visites", sessions),
        ("événements", events),
        ("contenu", content),
        ("actions", actions),
        ("orphelins", orphans),
        ("personnes", persons),
        ("correspondances", mappings),
        ("archives", archives),
    ]
}

/// Lance tous les contrôles et renvoie les écarts.
pub async fn run(client: &impl GenericClient) -> Result<Vec<Difference>, AppError> {
    let mut differences = Vec::new();
    for (check, sql) in checks() {
        for row in client.query(&sql, &[]).await? {
            differences.push(Difference {
                check,
                project_id: row.get(0),
                day: row.get(1),
                item: row.get(2),
                before: row.get::<_, Option<String>>(3).unwrap_or_else(|| "rien".into()),
                after: row.get::<_, Option<String>>(4).unwrap_or_else(|| "rien".into()),
            });
        }
    }
    Ok(differences)
}

/// Visites qui changent de jour local, par projet : l'ancien schéma gardait le jour calculé avec
/// le fuseau du moment de la collecte, le nouveau le recalcule avec le fuseau courant du projet
/// (architecture § 0.5). C'est attendu quand le fuseau d'un projet a changé : une information,
/// pas un écart.
pub async fn shifted_days(client: &impl GenericClient) -> Result<Vec<(i64, i64)>, AppError> {
    Ok(client
        .query(
            "SELECT s.project_id, COUNT(*) FROM sessions_v1 s JOIN projects p ON p.id = s.project_id
              WHERE s.day <> (s.started_at AT TIME ZONE p.timezone)::date
              GROUP BY 1 ORDER BY 1",
            &[],
        )
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}

/// Supprime les tables de l'ancien schéma, une fois la vérification faite : elles gardent des
/// identifiants et des propriétés que ni la conservation ni la suppression n'atteignent plus.
/// Le rapport de migration, qui ne contient que des comptes, reste.
pub async fn drop_v1(client: &impl GenericClient) -> Result<(), AppError> {
    client
        .batch_execute(
            "DROP TABLE IF EXISTS events_v1, sessions_v1, visitors_v1, audience_archive_breakdowns_v1;
             DROP SEQUENCE IF EXISTS events_id_seq",
        )
        .await?;
    Ok(())
}

/// Rapport de comptes écrit par la migration.
pub async fn report(client: &impl GenericClient, version: i32) -> Result<Vec<(i64, String, i64, i64)>, AppError> {
    Ok(client
        .query(
            "SELECT project_id, item, before, after FROM migration_report WHERE version = $1 ORDER BY project_id, item",
            &[&version],
        )
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect())
}

/// Résumé lisible du rapport de migration : un total par élément sur tous les projets, puis
/// le détail des seuls projets dont le compte a changé, et enfin les compteurs globaux
/// (projet 0). Les lignes arrivent triées par projet puis par élément.
pub fn summarize(rows: &[(i64, String, i64, i64)]) -> Vec<String> {
    let mut totals: Vec<(&str, i64, i64, usize)> = Vec::new();
    for (_, item, before, after) in rows.iter().filter(|r| r.0 > 0) {
        match totals.iter_mut().find(|t| t.0 == item) {
            Some(total) => {
                total.1 += before;
                total.2 += after;
                total.3 += 1;
            }
            None => totals.push((item, *before, *after, 1)),
        }
    }
    let mut lines: Vec<String> = totals
        .iter()
        .map(|(item, before, after, projects)| {
            let s = if *projects > 1 { "s" } else { "" };
            format!("rapport — {item} : {before} → {after} ({projects} projet{s})")
        })
        .collect();
    lines.extend(
        rows.iter()
            .filter(|r| r.0 > 0 && r.2 != r.3)
            .map(|(project, item, before, after)| format!("rapport — projet {project} — {item} : {before} → {after}")),
    );
    lines.extend(rows.iter().filter(|r| r.0 == 0).map(|(_, item, _, after)| format!("rapport — {item} : {after}")));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_shows_totals_and_only_changed_projects() {
        let row = |project: i64, item: &str, before: i64, after: i64| (project, item.to_string(), before, after);
        let rows = [
            row(0, "archives : libellés renommés", 0, 2),
            row(1, "visites", 10, 10),
            row(1, "événements", 40, 40),
            row(2, "visites", 5, 5),
            row(2, "événements", 7, 6),
        ];
        assert_eq!(
            summarize(&rows),
            [
                "rapport — visites : 15 → 15 (2 projets)",
                "rapport — événements : 47 → 46 (2 projets)",
                "rapport — projet 2 — événements : 7 → 6",
                "rapport — archives : libellés renommés : 2",
            ]
        );
    }
}
