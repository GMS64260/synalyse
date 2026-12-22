-- 0022 « entonnoirs » : les entonnoirs de `funnels` deviennent des analyses, sous le même numéro.
--
-- `insights` commence à un million (0018) : aucun numéro ne se croise. `funnels` reste, pour les routes `/funnels` de
-- l'API ; l'interface ne montre plus que les analyses.
--
-- Une étape d'entonnoir enregistré compare un chemin ou un nom d'événement. Une étape d'analyse vise une page exacte ou
-- des événements nommés, et peut avoir des conditions :
-- - une page exacte acceptait aussi son adresse finie par « / » : une condition sur le chemin garde les deux. Un site
--   mesuré sans bandeau n'a pas de conditions : l'étape y vise celle des deux écritures qu'il a le plus reçue, si cinq
--   visiteurs au moins l'ont vue. En dire plus trahirait une page que presque personne n'a ouverte ;
-- - `outlink` et `download` se rangent sous `$outlink` et `$download` quand ils ont un hôte cible, et gardent leur nom
--   sinon : l'étape vise les deux, ou le plus reçu sans bandeau, choisi comme une page ;
-- - un nom d'événement comparé en partie devient la liste des vingt événements les plus reçus depuis quatre-vingt-dix
--   jours qui y répondent. Elle ne grandira pas seule ;
-- - un motif que les analyses n'admettent pas (src/analysis/pattern.rs) reste tel quel : l'ouvrir dira pourquoi.
--
-- Le nom de l'analyse finit par « (à revoir) » quand elle ne compte peut-être plus la même chose.
--
-- Migration légère : quelques lignes par site. Les événements ne se lisent que pour ces noms et ces adresses-là.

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
    bare     TEXT;
    one_way  BIGINT;
    other    BIGINT;
    refused  BOOLEAN;
    spelled  TEXT[];
    doubled  CONSTANT TEXT[] := ARRAY['outlink', 'download', 'matomo_goal'];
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
            refused := false;
            IF op = 'regex' THEN
                -- La comparaison ne regarde déjà plus la casse.
                pattern := regexp_replace(pattern, '^\(\?i\)', '');
                bare := regexp_replace(pattern, '\\.', '', 'g');
                refused := length(pattern) > 200 OR pattern = '' OR pattern ~ '\\([<>]|b\{)'
                    OR bare ~ '\(\?[^:]|&&|--|~~|\[[^]]*\[(?!:)'
                    OR strpos(regexp_replace(pattern, '\\[dwsDWSbB[:punct:][:space:]]', '', 'g'), '\') > 0;
                -- Une répétition comptée peut dépasser ce qu'admettent les analyses, une répétition répétée n'y passe pas.
                review := review OR refused OR strpos(bare, '{') > 0 OR bare ~ '[*+?][*+]|[$^][*+?]';
            END IF;
            -- Sans bandeau, une étape n'a qu'une page ou qu'un nom : entre les deux écritures possibles, la plus suivie.
            spelled := CASE
                WHEN step ->> 'kind' = 'page' THEN ARRAY['/' || trim(BOTH '/' FROM pattern), '/' || trim(BOTH '/' FROM pattern) || '/']
                ELSE ARRAY['$' || pattern, pattern] END;
            one_way := 0;
            other := 0;
            IF funnel.exempt_mode AND op = 'equals' AND (step ->> 'kind' = 'page' OR pattern = ANY (doubled)) THEN
                SELECT count(DISTINCT e.actor_id) FILTER (WHERE spelled[1] IN (e.path, e.name)),
                       count(DISTINCT e.actor_id) FILTER (WHERE spelled[2] IN (e.path, e.name))
                  INTO one_way, other FROM events e
                 WHERE e.project_id = funnel.project_id AND e.ts >= now() - interval '90 days'
                   AND CASE WHEN step ->> 'kind' = 'page' THEN e.name = '$pageview' AND e.path = ANY (spelled) ELSE e.name = ANY (spelled) END;
                one_way := CASE WHEN one_way < 5 THEN 0 ELSE one_way END;
                other := CASE WHEN other < 5 THEN 0 ELSE other END;
                review := review OR (one_way > 0 AND other > 0);
            END IF;
            IF step ->> 'kind' = 'page' THEN
                IF op = 'equals' AND rtrim(pattern, '/') = '' AND pattern <> '' THEN
                    one := jsonb_build_object('page', pattern);
                ELSIF op = 'equals' AND funnel.exempt_mode THEN
                    review := review OR left(pattern, 1) <> '/' OR pattern ~ '[?#]';
                    one := jsonb_build_object('page', CASE
                        WHEN one_way = 0 AND other = 0 AND left(pattern, 1) = '/' THEN pattern
                        WHEN other > one_way THEN spelled[2] ELSE spelled[1] END);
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
                review := review OR op <> 'equals' OR length(pattern) > 200;
                IF op = 'equals' AND pattern = ANY (doubled) THEN
                    names := CASE WHEN NOT funnel.exempt_mode THEN spelled WHEN other > one_way THEN ARRAY[pattern] ELSE ARRAY['$' || pattern] END;
                -- Sans bandeau, un nom peu reçu ne se dit pas. Une répétition comptée pourrait coûter cher à lire.
                ELSIF op <> 'equals' AND NOT funnel.exempt_mode AND NOT refused
                    AND NOT (op = 'regex' AND strpos(pattern, '{') > 0) THEN
                    BEGIN
                        SELECT COALESCE(NULLIF(array_agg(found.name), '{}'), names) INTO names FROM (
                            SELECT e.name FROM events e
                             WHERE e.project_id = funnel.project_id AND e.ts >= now() - interval '90 days'
                               AND e.name <> '$pageview'
                               AND CASE op
                                   WHEN 'contains' THEN strpos(e.name, pattern) > 0
                                   WHEN 'starts_with' THEN starts_with(e.name, pattern)
                                   WHEN 'ends_with' THEN right(e.name, length(pattern)) = pattern
                                   -- Une limite de mot s'écrit autrement ici.
                                   ELSE e.name ~ replace(pattern, '\b', '\y') END
                             GROUP BY e.name ORDER BY count(*) DESC, e.name LIMIT 20) found;
                    EXCEPTION WHEN invalid_regular_expression THEN names := ARRAY[pattern];
                    END;
                END IF;
                one := jsonb_build_object('events', to_jsonb(names));
            END IF;
            one := one || jsonb_build_object('id', chr(65 + rank));
            -- Sans nom à elle, une étape portait ce qu'elle compare, ou comparait avant d'être corrigée : l'écran le dit déjà, et
            -- un nom sort par les liens de partage.
            IF COALESCE(step ->> 'name', '') NOT IN ('', left(step ->> 'pattern', 80))
                AND NOT (step ->> 'kind' = 'page' AND starts_with(step ->> 'name', '/')) THEN
                one := one || jsonb_build_object('label', step ->> 'name');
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
