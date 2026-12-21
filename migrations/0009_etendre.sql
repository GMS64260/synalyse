-- 0009 « étendre » : nouveau schéma des événements, des visites et des personnes
-- (architecture, sections 3 et 10). Rien n'est détruit : les anciennes tables et chacune de
-- leurs partitions sont renommées en *_v1, puis recopiées par l'étape Rust de la migration.
-- Une migration ultérieure (« contracter ») les supprimera.

DO $$
DECLARE
    tables oid[];
    t oid;
    old_name text;
    idx record;
BEGIN
    -- Liste arrêtée avant le premier renommage : tables mères et partitions (pas les index).
    SELECT array_agg(c.oid ORDER BY c.relname) INTO tables
      FROM pg_class c
     WHERE c.relnamespace = 'public'::regnamespace AND c.relkind IN ('r', 'p')
       AND (c.relname IN ('events', 'sessions', 'visitors')
            OR c.oid IN (SELECT i.inhrelid FROM pg_inherits i
                          WHERE i.inhparent IN ('public.events'::regclass, 'public.sessions'::regclass)));
    FOREACH t IN ARRAY COALESCE(tables, '{}') LOOP
        SELECT relname INTO old_name FROM pg_class WHERE oid = t;
        FOR idx IN SELECT ic.relname FROM pg_index x JOIN pg_class ic ON ic.oid = x.indexrelid
                    WHERE x.indrelid = t ORDER BY ic.relname LOOP
            EXECUTE format('ALTER INDEX %I RENAME TO %I', idx.relname, left(idx.relname, 60) || '_v1');
        END LOOP;
        EXECUTE format('ALTER TABLE %I RENAME TO %I', old_name, left(old_name, 60) || '_v1');
    END LOOP;
END $$;

-- Événements. Le nom porte le type (« $pageview », « $outlink »…) ; aucune colonne « kind » ni « day ».
CREATE TABLE events (
    project_id   BIGINT      NOT NULL,
    ts           TIMESTAMPTZ NOT NULL,
    uuid         UUID        NOT NULL,
    name         TEXT        NOT NULL,
    -- Personne résolue à l'ingestion, jamais réécrite.
    actor_id     BIGINT      NOT NULL,
    -- Identifiant tel qu'envoyé, sans le préfixe « u: » ; NULL pour un anonyme.
    distinct_id  TEXT,
    -- Visite ; NULL pour un événement hors visite.
    session_id   BIGINT,
    host         TEXT        NOT NULL DEFAULT '',
    path         TEXT        NOT NULL DEFAULT '',
    group_0 TEXT, group_1 TEXT, group_2 TEXT, group_3 TEXT, group_4 TEXT,
    props        JSONB,
    PRIMARY KEY (project_id, ts, uuid)
) PARTITION BY RANGE (ts);
-- Index (project_id, actor_id, ts) : créé par l'étape Rust après la copie des données
-- (src/maint/etendre.rs), pour être construit d'un bloc. L'index (project_id, session_id, ts) d'alors
-- est retiré par la migration 0015.

-- Visites, rangées par leur instant d'ancrage, fixé à la création : aucune colonne indexée ne
-- change ensuite (mises à jour HOT). Le jour d'une visite est le jour local de « anchor_at ».
CREATE TABLE sessions (
    project_id     BIGINT      NOT NULL,
    anchor_at      TIMESTAMPTZ NOT NULL,
    id             BIGINT      NOT NULL,
    actor_id       BIGINT      NOT NULL,
    identified     BOOLEAN     NOT NULL DEFAULT false,
    started_at     TIMESTAMPTZ NOT NULL,
    last_at        TIMESTAMPTZ NOT NULL,
    pageviews      INTEGER     NOT NULL DEFAULT 0,
    -- Pages vues, liens sortants, téléchargements et événements nommés sans « $ ».
    actions        INTEGER     NOT NULL DEFAULT 0,
    events         INTEGER     NOT NULL DEFAULT 0,
    entry_host     TEXT        NOT NULL DEFAULT '',
    entry_path     TEXT        NOT NULL DEFAULT '',
    entry_at       TIMESTAMPTZ,
    exit_path      TEXT        NOT NULL DEFAULT '',
    exit_at        TIMESTAMPTZ,
    channel        SMALLINT    NOT NULL DEFAULT 0,
    referrer_host  TEXT,
    utm_source     TEXT,
    utm_medium     TEXT,
    utm_campaign   TEXT,
    device         SMALLINT    NOT NULL DEFAULT 0,
    browser        TEXT        NOT NULL DEFAULT '',
    os             TEXT        NOT NULL DEFAULT '',
    lang           TEXT,
    screen_w       INTEGER,
    country        TEXT,
    PRIMARY KEY (project_id, anchor_at, id)
) PARTITION BY RANGE (anchor_at);
-- Index (project_id, actor_id, anchor_at DESC) : créé après la copie, comme ceux d'events.

-- Personnes : les visiteurs reconnus (consentement, utilisateur identifié). Mêmes « id » que « visitors ».
CREATE TABLE persons (
    project_id     BIGINT      NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    id             BIGINT      NOT NULL,
    is_identified  BOOLEAN     NOT NULL DEFAULT false,
    properties     JSONB       NOT NULL DEFAULT '{}',
    version        BIGINT      NOT NULL DEFAULT 0,
    created_at     TIMESTAMPTZ NOT NULL,
    first_seen     TIMESTAMPTZ NOT NULL,
    -- Écrit au plus une fois par heure.
    last_seen      TIMESTAMPTZ NOT NULL,
    -- Jour local de la première visite : la cohorte de rétention.
    first_day      DATE        NOT NULL,
    deleted_at     TIMESTAMPTZ,
    PRIMARY KEY (project_id, id)
);
CREATE INDEX persons_recent_idx ON persons (project_id, last_seen DESC);
CREATE INDEX persons_first_day_idx ON persons (project_id, first_day);

CREATE TABLE person_distinct_ids (
    project_id   BIGINT      NOT NULL,
    distinct_id  TEXT        NOT NULL,
    person_id    BIGINT      NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, distinct_id)
);
CREATE INDEX person_distinct_ids_person_idx ON person_distinct_ids (project_id, person_id);

-- Historique des fusions, jamais vidé : session_id 0 pour toute la personne, sinon cette visite seulement.
CREATE TABLE person_overrides (
    project_id     BIGINT      NOT NULL,
    old_person_id  BIGINT      NOT NULL,
    session_id     BIGINT      NOT NULL DEFAULT 0,
    new_person_id  BIGINT      NOT NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    squashed_at    TIMESTAMPTZ,
    PRIMARY KEY (project_id, old_person_id, session_id)
);
CREATE INDEX person_overrides_new_idx ON person_overrides (project_id, new_person_id);

CREATE TABLE group_types (
    project_id  BIGINT   NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    idx         SMALLINT NOT NULL CHECK (idx BETWEEN 0 AND 4),
    key         TEXT     NOT NULL,
    name        TEXT     NOT NULL DEFAULT '',
    PRIMARY KEY (project_id, idx),
    UNIQUE (project_id, key)
);
CREATE TABLE groups (
    project_id  BIGINT      NOT NULL,
    type_idx    SMALLINT    NOT NULL,
    key         TEXT        NOT NULL,
    properties  JSONB       NOT NULL DEFAULT '{}',
    version     BIGINT      NOT NULL DEFAULT 0,
    created_at  TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (project_id, type_idx, key)
);

-- Comptes avant et après, écrits par l'étape Rust, lus par « synalyse migrate verify ».
CREATE TABLE migration_report (
    version     INTEGER     NOT NULL,
    project_id  BIGINT      NOT NULL,
    item        TEXT        NOT NULL,
    before      BIGINT      NOT NULL,
    after       BIGINT      NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (version, project_id, item)
);

ALTER TABLE recordings RENAME COLUMN visitor_id TO actor_id;

-- Actions d'une journée archivée ; NULL pour une journée archivée avant 0009 (on lit alors « events »).
ALTER TABLE audience_archive_days ADD COLUMN actions BIGINT;
-- Les libellés de la dimension « event » vont être renommés : l'état d'avant reste consultable.
CREATE TABLE audience_archive_breakdowns_v1 AS TABLE audience_archive_breakdowns;
