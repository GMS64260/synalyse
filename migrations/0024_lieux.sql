-- 0024 « lieux » : la région et la ville d'une visite, à côté de son pays.
--
-- Ils viennent d'une base posée sur le serveur (`synalyse geoip install`), cherchés à la réception ; l'adresse IP n'est
-- pas gardée. Sans base, ou en mode sans bandeau, ils restent vides.
--
-- Migration légère. Les colonnes, vides, s'ajoutent en dernier : le verrou qu'elles demandent arrêterait sinon toute
-- lecture et toute écriture des visites pendant que les pays sont réécrits.

-- Le pays, que seul un import Matomo remplissait, s'écrit désormais en capitales (« FR »), sans les codes d'un pays inconnu.
UPDATE sessions
   SET country = CASE WHEN country ~ '^[A-Za-z]{2}$' AND lower(country) NOT IN ('xx', 'zz') THEN upper(country) END
 WHERE country IS NOT NULL
   AND (country !~ '^[A-Z]{2}$' OR country IN ('XX', 'ZZ'));

-- Une journée déjà archivée n'a gardé aucun lieu : ses visites comptent comme venues d'un lieu inconnu, au lieu de manquer.
INSERT INTO audience_archive_breakdowns (project_id, day, dimension, label, visitors, sessions, pageviews, bounces, hits)
SELECT d.project_id, d.day, place.dimension, '', d.visitors, d.sessions, d.pageviews, d.bounces, 0
  FROM audience_archive_days d CROSS JOIN (VALUES ('country'), ('region'), ('city')) AS place (dimension)
 WHERE d.sessions > 0
   AND EXISTS (SELECT 1 FROM audience_archive_breakdowns b
                WHERE b.project_id = d.project_id AND b.day = d.day AND b.dimension = 'channel')
   AND NOT EXISTS (SELECT 1 FROM audience_archive_breakdowns b
                    WHERE b.project_id = d.project_id AND b.day = d.day AND b.dimension = place.dimension);

ALTER TABLE sessions ADD COLUMN region TEXT, ADD COLUMN city TEXT;
