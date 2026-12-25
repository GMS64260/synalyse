-- 0026 « groupes » : ce à quoi des visiteurs appartiennent (une entreprise, un foyer, une école), jusqu'à cinq types par projet.
--
-- Les colonnes et les deux tables existaient depuis 0009 sans que rien ne les écrive : elles prennent ici leur forme
-- définitive. Un événement garde le numéro de ses groupes, comme celui de sa personne ; la clé donnée par le site n'est que
-- dans la fiche du groupe, qui s'efface.
--
-- Aucune ligne n'est réécrite : une colonne ajoutée sans valeur ne coûte rien. Mais chacun des cinq index lit toute la
-- table des événements pour constater qu'il est vide, et rien ne s'y écrit pendant ce temps.

ALTER TABLE events
    DROP COLUMN group_0, DROP COLUMN group_1, DROP COLUMN group_2, DROP COLUMN group_3, DROP COLUMN group_4;
ALTER TABLE events
    ADD COLUMN group_0 BIGINT, ADD COLUMN group_1 BIGINT, ADD COLUMN group_2 BIGINT, ADD COLUMN group_3 BIGINT,
    ADD COLUMN group_4 BIGINT;
CREATE INDEX events_group_0_idx ON events (project_id, group_0, ts) WHERE group_0 IS NOT NULL;
CREATE INDEX events_group_1_idx ON events (project_id, group_1, ts) WHERE group_1 IS NOT NULL;
CREATE INDEX events_group_2_idx ON events (project_id, group_2, ts) WHERE group_2 IS NOT NULL;
CREATE INDEX events_group_3_idx ON events (project_id, group_3, ts) WHERE group_3 IS NOT NULL;
CREATE INDEX events_group_4_idx ON events (project_id, group_4, ts) WHERE group_4 IS NOT NULL;

DROP TABLE group_types, groups;

-- Une place par type. Un type retiré rend la sienne : la ligne reste, sans clé, et `since` dit quand. Il entre dans le numéro
-- des groupes du type suivant : ceux d'avant ne s'y retrouvent pas.
CREATE TABLE group_types (
    project_id  BIGINT      NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    idx         SMALLINT    NOT NULL CHECK (idx BETWEEN 0 AND 4),
    key         TEXT        CHECK (key <> ''),
    -- Nom affiché ; vide : la clé.
    name        TEXT        NOT NULL DEFAULT '',
    since       TIMESTAMPTZ NOT NULL DEFAULT '-infinity',
    PRIMARY KEY (project_id, idx),
    UNIQUE (project_id, key)
);

CREATE TABLE groups (
    project_id  BIGINT      NOT NULL,
    -- Tiré du projet, de la place du type et de la clé.
    id          BIGINT      NOT NULL,
    type_idx    SMALLINT    NOT NULL CHECK (type_idx BETWEEN 0 AND 4),
    -- Absente d'une fiche supprimée : la ligne garde la première fois du groupe, qui compte encore.
    key         TEXT        CHECK (key <> ''),
    properties  JSONB       NOT NULL DEFAULT '{}',
    version     BIGINT      NOT NULL DEFAULT 0,
    -- Son premier événement ; absent tant que le site n'a fait que parler de lui.
    first_seen  TIMESTAMPTZ,
    last_seen   TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (project_id, id)
);
CREATE INDEX groups_seen_idx ON groups (project_id, type_idx, last_seen DESC, id);
