-- Une journée d'activité d'un projet, écrite directement dans les tables (tests/volume/remplir.sh) :
-- visites, leurs événements dans l'ordre de leurs instants, événements serveur hors visite et
-- personnes identifiées. Sert à mesurer le stockage à volume (étape 5a-4c) ; jamais en production.
--
-- Variables psql :
--   projet      identifiant du projet (il doit exister) ;
--   jour        date UTC de la journée, par exemple 2026-11-03 ;
--   rang, jours rang de la journée (0 à jours - 1) dans la période remplie ;
--   n           nombre d'événements visé pour la journée ;
--   larges      part des visites aux événements larges (0 : traceur c.js et pont Matomo seulement,
--               1 : application instrumentée partout, avec 10 % d'événements serveur) ;
--   identifies  part des visites d'une personne identifiée ;
--   personnes   personnes identifiées sur toute la période (elles arrivent au fil des jours) ;
--   hote        domaine du site ;
--   graine      graine du tirage.
--
-- Propriétés : celles que garde la politique de normalize.rs. Une page vue du traceur ne garde
-- que son titre (une trentaine d'octets) ; un événement large en garde 0,3 à 1,8 Kio
-- (identifiants de fenêtre et de page, défilement de la page précédente, drapeaux, chaîne
-- d'éléments d'un clic), sous le plafond de 2 Kio du palier S.
\set ON_ERROR_STOP on
BEGIN;
SET LOCAL synchronous_commit = off;
SET LOCAL work_mem = '16MB';
SELECT setseed(((:graine * 7919 + :rang * 104729) % 199999) / 200000.0) \g /dev/null

-- Visites : environ cinq événements chacune (loi géométrique, au plus 60), de 10 à 90 s d'écart.
CREATE TEMP TABLE v ON COMMIT DROP AS
SELECT g AS rang_visite,
       (random() * 9.2e18)::bigint AS id,
       u_large < :larges AS large,
       u_id < :identifies AS identifie,
       -- Personne : les premières arrivées sont les plus actives.
       1 + floor(power(random(), 2) * greatest(1, floor(:personnes * (:rang + 1)::numeric / :jours)))::bigint AS personne,
       (random() * 9.2e18)::bigint AS anonyme,
       timestamptz :'jour' + make_interval(secs => CASE WHEN random() < 0.85 THEN 25200 + random() * 57000
                                                       ELSE random() * 82000 END) AS started_at,
       least(60, 1 + floor(ln(1 - random()) / ln(0.8))::int) AS nb,
       10 + random() * 80 AS ecart,
       random() AS u_canal, random() AS u_app, random() AS u_os, random() AS u_nav, random() AS u_pays,
       gen_random_uuid()::text AS fenetre
  FROM (SELECT g, random() AS u_large, random() AS u_id
          FROM generate_series(1, greatest(1, round(:n / 5.0)::int)) g) t;

-- Événements des visites, puis événements serveur hors visite : 10 % du jour pour la part
-- des événements larges.
CREATE TEMP TABLE e ON COMMIT DROP AS
WITH brut AS (
  SELECT v.*, k,
         v.started_at + make_interval(secs => (k - 1) * v.ecart + random() * 0.9) AS ts,
         random() AS u_nom, random() AS u_chemin, random() AS u_detail
    FROM v CROSS JOIN LATERAL generate_series(1, v.nb) AS k
  UNION ALL
  SELECT NULL, NULL, true, true,
         1 + floor(power(random(), 2) * greatest(1, floor(:personnes * (:rang + 1)::numeric / :jours)))::bigint,
         NULL, NULL, 1, 0, 0, 0, 0, 0, 0, NULL, 1,
         timestamptz :'jour' + make_interval(secs => 25200 + random() * 57000), random(), random(), random()
    FROM generate_series(1, floor(:n * :larges * 0.1)::int)
), nomme AS (
  SELECT b.*,
         CASE WHEN b.id IS NULL THEN
                CASE WHEN b.u_nom < 0.5 THEN 'commande validée' WHEN b.u_nom < 0.8 THEN 'facture émise'
                     ELSE 'abonnement renouvelé' END
              WHEN NOT b.large THEN
                CASE WHEN b.k = 1 OR b.u_nom < 0.80 THEN '$pageview' WHEN b.u_nom < 0.87 THEN '$outlink'
                     WHEN b.u_nom < 0.89 THEN '$download' WHEN b.u_nom < 0.95 THEN 'Formulaire envoyé'
                     ELSE 'Clic sur le bouton' END
              ELSE
                CASE WHEN b.k = 1 OR b.u_nom < 0.38 THEN '$pageview' WHEN b.u_nom < 0.66 THEN '$autocapture'
                     WHEN b.u_nom < 0.78 THEN '$pageleave' WHEN b.u_nom < 0.86 THEN 'saisie enregistrée'
                     WHEN b.u_nom < 0.92 THEN 'récolte saisie' WHEN b.u_nom < 0.96 THEN 'export demandé'
                     ELSE 'carte ouverte' END
         END AS nom,
         CASE WHEN b.u_chemin < 0.15 THEN '/' WHEN b.u_chemin < 0.22 THEN '/tarifs'
              WHEN b.u_chemin < 0.55 THEN '/produits/' || (1 + floor(800 * power(b.u_detail, 3)))::int
              WHEN b.u_chemin < 0.70 THEN '/blog/article-' || (1 + floor(200 * power(b.u_detail, 2)))::int
              WHEN b.u_chemin < 0.85 THEN '/tableau-de-bord' WHEN b.u_chemin < 0.93 THEN '/parcelles/' || (1 + floor(60 * b.u_detail))::int
              ELSE '/aide/' || (1 + floor(40 * b.u_detail))::int END AS chemin
    FROM brut b
)
SELECT n.id AS session_id, n.ts, gen_random_uuid() AS uuid, n.nom AS name,
       CASE WHEN n.identifie THEN hashint8extended(n.personne, :graine) & 9223372036854775807 ELSE n.anonyme END AS actor_id,
       CASE WHEN n.identifie THEN 'utilisateur-' || :graine || '-' || n.personne END AS distinct_id,
       n.personne, n.identifie, n.chemin AS path,
       CASE
         WHEN n.id IS NULL THEN jsonb_build_object(
           '$lib', 'serveur-node', '$lib_version', '5.10.0', 'commande', gen_random_uuid(),
           'montant', round((5 + n.u_detail * 400)::numeric, 2), 'devise', 'EUR', 'canal', 'boutique',
           'lignes', 1 + floor(n.u_detail * 12)::int)
         WHEN NOT n.large THEN
           CASE n.nom
             WHEN '$pageview' THEN jsonb_build_object('$title', 'Site de démonstration — page ' || n.chemin)
             WHEN '$outlink' THEN jsonb_build_object('target_host', 'partenaire-' || floor(n.u_detail * 30)::int || '.test',
                                                     'target_path', '/accueil')
             WHEN '$download' THEN jsonb_build_object('target_host', :'hote', 'target_path', '/documents/fiche-' || floor(n.u_detail * 50)::int || '.pdf')
             ELSE jsonb_build_object('formulaire', 'contact', 'etape', 1 + floor(n.u_detail * 3)::int)
           END
         ELSE
           jsonb_build_object('$window_id', n.fenetre, '$pageview_id', gen_random_uuid(), 'exploitation', 'ferme-' || (n.personne % 97),
                              '$active_feature_flags', jsonb_build_array('carte-parcelles', 'export-csv'),
                              '$feature/carte-parcelles', true, '$feature/export-csv', n.u_detail < 0.5,
                              '$viewport_height', CASE WHEN n.u_app < 0.55 THEN 900 ELSE 780 END,
                              '$viewport_width', CASE WHEN n.u_app < 0.55 THEN 1440 ELSE 390 END,
                              '$configured_session_timeout_ms', 1800000, '$sdk_debug_retry_queue_size', 0)
           || CASE n.nom
             WHEN '$pageview' THEN jsonb_build_object(
               '$title', 'Application — ' || n.chemin, '$prev_pageview_id', gen_random_uuid(),
               '$prev_pageview_pathname', '/tableau-de-bord', '$prev_pageview_duration', round((n.u_detail * 240)::numeric, 1),
               '$prev_pageview_last_scroll', floor(n.u_detail * 3000)::int, '$prev_pageview_last_scroll_percentage', round(n.u_detail::numeric, 2),
               '$prev_pageview_max_scroll', floor(n.u_detail * 3600)::int, '$prev_pageview_max_scroll_percentage', round(least(1, n.u_detail * 1.2)::numeric, 2),
               '$prev_pageview_last_content', floor(n.u_detail * 3900)::int, '$prev_pageview_last_content_percentage', round(n.u_detail::numeric, 2),
               '$prev_pageview_max_content', floor(n.u_detail * 4500)::int, '$prev_pageview_max_content_percentage', round(least(1, n.u_detail * 1.2)::numeric, 2),
               '$recording_status', 'disabled', '$web_vitals_enabled_server_side', false,
               '$dead_clicks_enabled_server_side', false, '$exception_capture_enabled_server_side', false,
               '$console_log_recording_enabled_server_side', false, '$session_recording_canvas_recording', '{}'::jsonb)
             WHEN '$autocapture' THEN jsonb_build_object(
               '$event_type', CASE WHEN n.u_detail < 0.85 THEN 'click' ELSE 'change' END, '$ce_version', 1,
               '$el_text', CASE WHEN n.u_detail < 0.3 THEN 'Enregistrer' WHEN n.u_detail < 0.6 THEN 'Ajouter une récolte' ELSE 'Voir la parcelle ' || floor(n.u_detail * 60)::int END,
               '$elements_chain',
                 'button.bouton.bouton--principal.bouton--plein:text="Enregistrer"nth-child="' || (1 + floor(n.u_detail * 4)::int)
                 || '"nth-of-type="1"attr__type="submit"attr__class="bouton bouton--principal bouton--plein";'
                 || 'form.formulaire.formulaire--fiche:attr__id="fiche-' || floor(n.u_detail * 900)::int || '"nth-child="2"nth-of-type="1";'
                 || 'div.carte.carte--pleine.carte--ombre:nth-child="' || (1 + floor(n.u_detail * 9)::int) || '"nth-of-type="2";'
                 || 'section.panneau.panneau--principal:attr__aria-labelledby="titre-panneau"nth-child="1"nth-of-type="1";'
                 || 'div.conteneur.conteneur--large:nth-child="2"nth-of-type="1";main.contenu:attr__id="contenu"nth-child="2"nth-of-type="1";'
                 || 'div.application.application--connectee:attr__data-theme="clair"nth-child="1"nth-of-type="1";body:nth-child="2"nth-of-type="1"')
             WHEN '$pageleave' THEN jsonb_build_object(
               '$prev_pageview_pathname', n.chemin, '$prev_pageview_duration', round((n.u_detail * 240)::numeric, 1),
               '$prev_pageview_last_scroll', floor(n.u_detail * 3000)::int, '$prev_pageview_max_scroll', floor(n.u_detail * 3600)::int,
               '$prev_pageview_last_content', floor(n.u_detail * 3900)::int, '$prev_pageview_max_content', floor(n.u_detail * 4500)::int)
             ELSE jsonb_build_object('module', CASE WHEN n.u_detail < 0.5 THEN 'maraîchage' ELSE 'verger' END,
                                     'parcelle', 'P' || floor(n.u_detail * 60)::int, 'quantite', round((n.u_detail * 80)::numeric, 1),
                                     'unite', 'kg', 'saisie_rapide', n.u_detail < 0.3)
           END
       END AS props,
       n.large, n.u_canal, n.u_app, n.u_os, n.u_nav, n.u_pays, n.started_at
  FROM nomme n;

-- Les événements dans l'ordre de leurs instants, comme les écrirait le rédacteur.
INSERT INTO events (project_id, ts, uuid, name, actor_id, distinct_id, session_id, host, path, props)
SELECT :projet, ts, uuid, name, actor_id, distinct_id, session_id, :'hote', path, props
  FROM e ORDER BY ts;

-- Visites, avec leurs compteurs et leurs pages d'entrée et de sortie.
INSERT INTO sessions (project_id, anchor_at, id, actor_id, identified, started_at, last_at, pageviews, actions,
                      events, entry_host, entry_path, entry_at, exit_path, exit_at, channel, referrer_host,
                      utm_source, utm_medium, utm_campaign, device, browser, os, lang, screen_w, country)
SELECT :projet, v.started_at, v.id, x.actor_id, v.identifie, v.started_at, x.last_at, x.pageviews, x.actions, x.events,
       :'hote', x.entry_path, v.started_at, x.exit_path, x.last_at,
       CASE WHEN v.u_canal < 0.40 THEN 0 WHEN v.u_canal < 0.70 THEN 1 WHEN v.u_canal < 0.80 THEN 2
            WHEN v.u_canal < 0.90 THEN 3 WHEN v.u_canal < 0.98 THEN 4 ELSE 5 END,
       CASE WHEN v.u_canal < 0.40 THEN NULL WHEN v.u_canal < 0.70 THEN 'www.google.com' WHEN v.u_canal < 0.80 THEN 'www.linkedin.com'
            WHEN v.u_canal < 0.90 THEN 'blog.example.org' WHEN v.u_canal < 0.98 THEN NULL ELSE 'chatgpt.com' END,
       CASE WHEN v.u_canal >= 0.90 AND v.u_canal < 0.98 THEN 'lettre' END,
       CASE WHEN v.u_canal >= 0.90 AND v.u_canal < 0.98 THEN 'email' END,
       CASE WHEN v.u_canal >= 0.90 AND v.u_canal < 0.98 THEN 'automne' END,
       CASE WHEN v.u_app < 0.55 THEN 1 WHEN v.u_app < 0.95 THEN 2 ELSE 3 END,
       CASE WHEN v.u_nav < 0.55 THEN 'Chrome' WHEN v.u_nav < 0.80 THEN 'Safari' WHEN v.u_nav < 0.88 THEN 'Firefox'
            WHEN v.u_nav < 0.96 THEN 'Edge' ELSE 'Samsung Internet' END,
       CASE WHEN v.u_app < 0.55 THEN (CASE WHEN v.u_os < 0.6 THEN 'Windows' WHEN v.u_os < 0.9 THEN 'macOS' ELSE 'Linux' END)
            WHEN v.u_app < 0.95 THEN (CASE WHEN v.u_os < 0.6 THEN 'Android' ELSE 'iOS' END)
            ELSE 'iPadOS' END,
       CASE WHEN v.u_pays < 0.80 THEN 'fr' WHEN v.u_pays < 0.90 THEN 'en' ELSE 'es' END,
       CASE WHEN v.u_app < 0.55 THEN 1920 WHEN v.u_app < 0.95 THEN 390 ELSE 820 END,
       CASE WHEN v.u_pays < 0.80 THEN 'FR' WHEN v.u_pays < 0.85 THEN 'BE' WHEN v.u_pays < 0.90 THEN 'CH'
            WHEN v.u_pays < 0.95 THEN 'ES' ELSE 'CA' END
  FROM v
  JOIN (SELECT session_id, min(actor_id) AS actor_id, max(ts) AS last_at,
               count(*) FILTER (WHERE name = '$pageview')::int AS pageviews,
               count(*) FILTER (WHERE name IN ('$pageview', '$outlink', '$download') OR left(name, 1) <> '$')::int AS actions,
               count(*)::int AS events,
               (array_agg(path ORDER BY ts))[1] AS entry_path,
               (array_agg(path ORDER BY ts DESC))[1] AS exit_path
          FROM e WHERE session_id IS NOT NULL GROUP BY session_id) x ON x.session_id = v.id
 ORDER BY v.started_at;

-- Personnes identifiées vues ce jour, et leur identifiant.
INSERT INTO persons AS p (project_id, id, is_identified, properties, version, created_at, first_seen, last_seen, first_day)
SELECT :projet, actor_id, true, jsonb_build_object('offre', CASE WHEN min(personne) % 10 < 7 THEN 'découverte' ELSE 'complète' END),
       0, min(ts), min(ts), max(ts), date :'jour'
  FROM e WHERE identifie GROUP BY actor_id
ON CONFLICT (project_id, id) DO UPDATE SET last_seen = GREATEST(p.last_seen, EXCLUDED.last_seen),
                                           first_seen = LEAST(p.first_seen, EXCLUDED.first_seen),
                                           first_day = LEAST(p.first_day, EXCLUDED.first_day);
INSERT INTO person_distinct_ids (project_id, distinct_id, person_id)
SELECT DISTINCT :projet, distinct_id, actor_id FROM e WHERE identifie
ON CONFLICT DO NOTHING;
COMMIT;
