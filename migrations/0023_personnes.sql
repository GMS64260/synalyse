-- 0023 « personnes » : corriger, réunir et effacer une personne.
--
-- Toutes les analyses lisent la personne dans `sessions.actor_id` : réunir deux personnes réécrit leurs visites, et
-- aucune lecture n'a besoin d'une jointure. `events.actor_id` ne change jamais ; `person_overrides` garde sous quels
-- numéros les événements d'une personne ont été écrits.
--
-- Migration légère : deux petites tables, une colonne sans réécriture, un index sur les enregistrements.

-- Une fiche ouverte par un message sur la personne, sans page vue ni événement, n'a pas encore de premier jour.
ALTER TABLE persons ALTER COLUMN first_day DROP NOT NULL;

-- Vrai pour l'identifiant d'un consentement, une fois sa fiche réunie à celle d'un utilisateur. Il ne la nomme pas, et ne
-- vaut pas pour l'utilisateur dont l'identifiant s'écrirait pareil : la clé d'un site est publique, et rien ne prouve qu'un
-- consentement en était bien un.
ALTER TABLE person_distinct_ids ADD COLUMN joined BOOLEAN NOT NULL DEFAULT false;

-- Personnes à effacer : ce qui restait d'elles, tant que la tâche `people_purge` n'a pas fini. Leur fiche et leurs
-- identifiants sont partis avec la demande. Un effacement fini garde son rapport, sans rien qui la désigne.
CREATE TABLE person_erasures (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id    BIGINT      NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    person_id     BIGINT      NOT NULL,
    -- Numéros sous lesquels ses événements ont été écrits, en entier…
    actors        BIGINT[]    NOT NULL,
    -- … ou pour une visite seulement : deux listes de même longueur.
    visit_actors  BIGINT[]    NOT NULL DEFAULT '{}',
    visit_ids     BIGINT[]    NOT NULL DEFAULT '{}',
    -- Auteurs que nommaient ses identifiants (`persons::author`) : ce qu'ils ont fait avant la demande ne s'écrit plus.
    authors       BIGINT[]    NOT NULL DEFAULT '{}',
    asked_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Prochaine tranche ; NULL une fois l'effacement fini.
    due_at        TIMESTAMPTZ DEFAULT now(),
    -- Instant où tout ce qui était écrit à la demande a été effacé ; un second passage suit, pour ce qui arrivait encore.
    erased_at     TIMESTAMPTZ,
    events        BIGINT      NOT NULL DEFAULT 0,
    sessions      BIGINT      NOT NULL DEFAULT 0,
    recordings    BIGINT      NOT NULL DEFAULT 0,
    CHECK (cardinality(visit_actors) = cardinality(visit_ids))
);
CREATE INDEX person_erasures_due_idx ON person_erasures (due_at) WHERE due_at IS NOT NULL;
CREATE INDEX person_erasures_project_idx ON person_erasures (project_id, asked_at DESC, id DESC);

-- Numéros d'un effacement qui n'a pas fini : ceux de ses auteurs, dont rien d'antérieur ne s'écrit plus, et ceux de ses
-- événements, sous lesquels personne d'autre ne s'ouvre. Chaque lot reçu les cherche : par index, qu'il y ait dix
-- effacements en cours ou dix mille.
CREATE TABLE person_erasure_numbers (
    project_id    BIGINT      NOT NULL,
    number        BIGINT      NOT NULL,
    erasure_id    BIGINT      NOT NULL REFERENCES person_erasures(id) ON DELETE CASCADE,
    asked_at      TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (project_id, number, erasure_id)
);
CREATE INDEX person_erasure_numbers_erasure_idx ON person_erasure_numbers (erasure_id);

-- La fiche d'une personne compte ses enregistrements, et son effacement les cherche.
CREATE INDEX recordings_actor_idx ON recordings (project_id, actor_id);

-- Portée d'un jeton qui ne sait qu'effacer : celui d'une application qui ferme un compte.
ALTER TABLE api_tokens DROP CONSTRAINT api_tokens_scope_check,
    ADD CONSTRAINT api_tokens_scope_check CHECK (scope IN ('read', 'read_personal', 'ingest', 'erase', 'admin'));

-- Vrai si une fiche peut passer de `held` à `next` : cent propriétés et huit Kio au plus, ou pas plus qu'avant.
CREATE FUNCTION person_fits(held JSONB, next JSONB) RETURNS BOOLEAN
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT octet_length(next::text) <= GREATEST(8192, octet_length(held::text))
       AND (SELECT count(*) FROM jsonb_object_keys(next)) <= GREATEST(100, (SELECT count(*) FROM jsonb_object_keys(held)))
$$;

-- Propriétés d'une personne après un changement : `once` seulement où il n'y a rien, puis `gone` (une liste de noms) retiré,
-- puis `given` posé. Quand le tout ne tient pas dans la fiche, elle prend ce qui tient : d'abord ce qu'elle avait déjà, puis
-- le reste, par ordre de nom. La taille se tient au fil des noms : `jsonb` s'écrit `{"a": 1, "b": 2}`.
CREATE FUNCTION person_properties(held JSONB, once JSONB, gone JSONB, given JSONB) RETURNS JSONB
LANGUAGE plpgsql IMMUTABLE PARALLEL SAFE AS $$
DECLARE
    removed TEXT[] := ARRAY(SELECT jsonb_array_elements_text(COALESCE(gone, '[]')));
    kept    JSONB := held - removed;
    folded  JSONB := ((COALESCE(once, '{}') || held) - removed) || COALESCE(given, '{}');
    room    INT;
    places  INT;
    size    INT;
    names   INT;
    one     RECORD;
BEGIN
    IF person_fits(held, folded) THEN
        RETURN folded;
    END IF;
    SELECT GREATEST(8192, octet_length(held::text)), GREATEST(100, count(*)) INTO room, places FROM jsonb_object_keys(held);
    SELECT COALESCE(sum(octet_length(to_jsonb(key)::text) + octet_length(value::text) + 4), 0), count(*) INTO size, names
      FROM jsonb_each(kept);
    FOR one IN
        SELECT key, value, (NOT kept ? key)::int AS fresh,
               octet_length(value::text) - COALESCE(octet_length((kept -> key)::text),
                                                    -octet_length(to_jsonb(key)::text) - 4) AS more
          FROM jsonb_each(folded) WHERE kept -> key IS DISTINCT FROM value
         ORDER BY NOT kept ? key, key COLLATE "C"
    LOOP
        IF size + one.more <= room AND names + one.fresh <= places THEN
            kept := kept || jsonb_build_object(one.key, one.value);
            size := size + one.more;
            names := names + one.fresh;
        END IF;
    END LOOP;
    RETURN kept;
END
$$;
