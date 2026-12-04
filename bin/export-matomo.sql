-- Matomo 5, préfixe matomo_. Définir @site_id, @from et @to avant cet export.
-- Bornes UTC sur la fin des visites, @from comprise et @to exclue.
SET time_zone = '+00:00';
SET SESSION group_concat_max_len = 4194304;

WITH visits AS (
    SELECT idvisit, idsite, idvisitor, visit_first_action_time, visit_last_action_time,
           visit_entry_idaction_url, referer_url, referer_type, referer_name,
           config_device_type, config_browser_name, config_os, location_browser_lang, location_country
    FROM matomo_log_visit
    WHERE idsite = @site_id AND visit_last_action_time >= @from AND visit_last_action_time < @to
), urls AS (
    SELECT idaction, type, CONCAT(
        CASE url_prefix WHEN 0 THEN 'http://' WHEN 1 THEN 'http://www.'
                        WHEN 2 THEN 'https://' WHEN 3 THEN 'https://www.' ELSE 'https://' END,
        name) AS url
    FROM matomo_log_action
    WHERE type IN (1, 2, 3)
), actions AS (
    SELECT v.idvisit, a.server_time, 0 AS is_goal, a.idlink_va AS source_id,
           JSON_OBJECT(
               'time', DATE_FORMAT(a.server_time, '%Y-%m-%dT%H:%i:%sZ'),
               'url', CASE WHEN u.type = 1 THEN u.url ELSE COALESCE(previous.url, entry.url) END,
               'action_name', CASE WHEN title.type = 4 THEN title.name END,
               'e_c', category.name, 'e_a', event_action.name,
               'e_n', CASE WHEN title.type = 12 THEN title.name END,
               'e_v', CASE WHEN event_action.idaction IS NOT NULL THEN CAST(a.custom_float AS CHAR) END,
               'link', CASE WHEN u.type = 2 THEN u.url END,
               'download', CASE WHEN u.type = 3 THEN u.url END,
               'ca', CASE WHEN u.type IS NULL AND event_action.idaction IS NULL THEN '1' END
           ) AS hit
    FROM visits v
    JOIN matomo_log_link_visit_action a ON a.idvisit = v.idvisit AND a.idsite = v.idsite
    LEFT JOIN urls u ON u.idaction = a.idaction_url
    LEFT JOIN urls previous ON previous.idaction = a.idaction_url_ref AND previous.type = 1
    LEFT JOIN urls entry ON entry.idaction = v.visit_entry_idaction_url AND entry.type = 1
    LEFT JOIN matomo_log_action title ON title.idaction = a.idaction_name
    LEFT JOIN matomo_log_action category ON category.idaction = a.idaction_event_category AND category.type = 10
    LEFT JOIN matomo_log_action event_action ON event_action.idaction = a.idaction_event_action AND event_action.type = 11
    UNION ALL
    SELECT v.idvisit, c.server_time, 1, c.idlink_va,
           JSON_OBJECT('time', DATE_FORMAT(c.server_time, '%Y-%m-%dT%H:%i:%sZ'),
                       'url', COALESCE(NULLIF(c.url, ''), u.url, entry.url),
                       'idgoal', CAST(c.idgoal AS CHAR), 'revenue', CAST(c.revenue AS CHAR))
    FROM visits v
    JOIN matomo_log_conversion c ON c.idvisit = v.idvisit AND c.idsite = v.idsite AND c.idgoal > 0
    LEFT JOIN urls u ON u.idaction = c.idaction_url AND u.type = 1
    LEFT JOIN urls entry ON entry.idaction = v.visit_entry_idaction_url AND entry.type = 1
), by_visit AS (
    SELECT idvisit,
           COUNT(*) AS expected,
           JSON_ARRAYAGG(JSON_QUERY(hit, '$') ORDER BY server_time, is_goal, source_id) AS hits
    FROM actions
    GROUP BY idvisit
)
SELECT JSON_OBJECT(
    'site', v.idsite, 'id', v.idvisit, 'visitor', HEX(v.idvisitor),
    'first', DATE_FORMAT(v.visit_first_action_time, '%Y-%m-%dT%H:%i:%sZ'),
    'last', DATE_FORMAT(v.visit_last_action_time, '%Y-%m-%dT%H:%i:%sZ'),
    'entry', entry.url, 'referrer', v.referer_url, 'referrer_type', v.referer_type,
    'campaign', v.referer_name, 'device', v.config_device_type,
    'browser', v.config_browser_name, 'os', v.config_os,
    'language', v.location_browser_lang, 'country', v.location_country,
    'expected', COALESCE(a.expected, 0), 'hits', JSON_QUERY(COALESCE(a.hits, '[]'), '$')
)
FROM visits v
LEFT JOIN urls entry ON entry.idaction = v.visit_entry_idaction_url AND entry.type = 1
LEFT JOIN by_visit a ON a.idvisit = v.idvisit
ORDER BY v.visit_last_action_time, v.idvisit;
