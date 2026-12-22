-- 0022 « entonnoirs » : les entonnoirs de `funnels` deviennent des analyses, sous le même numéro.
--
-- `insights` commence à un million (0018) : aucun numéro ne se croise. `funnels` reste, pour les routes `/funnels` de
-- l'API ; l'interface ne montre plus que les analyses.
--
-- Une étape d'entonnoir enregistré compare un chemin ou un nom d'événement. Une étape d'analyse vise une page exacte ou
-- des événements nommés, et peut avoir des conditions :
-- - une page exacte acceptait aussi son adresse finie par « / » : une condition sur le chemin garde les deux, sauf pour
--   un site mesuré sans bandeau, où les conditions sont fermées ;
-- - un nom d'événement comparé en partie devient la liste des événements reçus depuis quatre-vingt-dix jours qui y
--   répondent. Elle ne grandira pas seule : le nom de l'analyse finit alors par « (à revoir) ».
--
-- Migration légère : quelques lignes par site. Les événements ne se lisent que pour ces noms-là.

DO $$
DECLARE
    funnel   RECORD;
    step     JSONB;
    rank     INT;
    pattern  TEXT;
    op       TEXT;
    one      JSONB;
    series   JSONB;
    names    TEXT[];
    review   BOOLEAN;
BEGIN
    FOR funnel IN
        SELECT f.*, p.exempt_mode FROM funnels f JOIN projects p ON p.id = f.project_id
         WHERE f.deleted_at IS NULL ORDER BY f.id
    LOOP
        series := '[]';
        review := false;
        rank := 0;
        FOR step IN SELECT value FROM jsonb_array_elements(funnel.steps) LOOP
            pattern := step ->> 'pattern';
            op := COALESCE(step ->> 'match', 'equals');
            IF step ->> 'kind' = 'page' THEN
                IF op = 'equals' AND left(pattern, 1) = '/' AND (funnel.exempt_mode OR rtrim(pattern, '/') = '') THEN
                    one := jsonb_build_object('page', pattern);
                ELSE
                    one := jsonb_build_object('events', jsonb_build_array('$pageview'), 'filters', jsonb_build_array(
                        jsonb_build_object('on', 'page', 'key', 'path',
                            'op', CASE op WHEN 'equals' THEN 'is' WHEN 'regex' THEN 'matches' ELSE op END,
                            'values', CASE op
                                WHEN 'equals' THEN jsonb_build_array(rtrim(pattern, '/'), rtrim(pattern, '/') || '/')
                                ELSE jsonb_build_array(pattern) END)));
                END IF;
            ELSE
                names := ARRAY[pattern];
                IF op <> 'equals' THEN
                    review := true;
                    -- Un motif que PostgreSQL ne sait pas lire garde l'étape telle quelle, à refaire.
                    BEGIN
                        SELECT COALESCE(NULLIF(array_agg(found.name), '{}'), names) INTO names FROM (
                            SELECT e.name FROM events e
                             WHERE e.project_id = funnel.project_id AND e.ts >= now() - interval '90 days'
                               AND e.name <> '$pageview'
                               AND CASE op
                                   WHEN 'contains' THEN strpos(e.name, pattern) > 0
                                   WHEN 'starts_with' THEN starts_with(e.name, pattern)
                                   WHEN 'ends_with' THEN right(e.name, length(pattern)) = pattern
                                   ELSE e.name ~ pattern END
                             GROUP BY e.name ORDER BY count(*) DESC, e.name LIMIT 20) found;
                    EXCEPTION WHEN invalid_regular_expression THEN names := ARRAY[pattern];
                    END;
                ELSIF pattern IN ('outlink', 'download', 'matomo_goal') THEN
                    names := ARRAY['$' || pattern, pattern];
                END IF;
                one := jsonb_build_object('events', to_jsonb(names));
            END IF;
            one := one || jsonb_build_object('id', chr(65 + rank));
            -- Sans nom à elle, une étape portait déjà ce qu'elle compare.
            IF COALESCE(step ->> 'name', '') NOT IN ('', left(pattern, 80)) OR one ? 'filters' THEN
                one := one || jsonb_build_object('label', COALESCE(NULLIF(step ->> 'name', ''), left(pattern, 80)));
            END IF;
            series := series || jsonb_build_array(one);
            rank := rank + 1;
        END LOOP;
        INSERT INTO insights (id, project_id, name, kind, query, created_by, created_at, updated_at)
            OVERRIDING SYSTEM VALUE
            VALUES (funnel.id, funnel.project_id,
                CASE WHEN review THEN left(funnel.name, 88) || ' (à revoir)' ELSE funnel.name END, 'funnel',
                jsonb_build_object('kind', 'funnel', 'series', series, 'period', '30d'),
                funnel.created_by, funnel.created_at, funnel.updated_at);
    END LOOP;
END $$;
