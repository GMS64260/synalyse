-- 0011 « accès » : rôles par projet, accès du support, journal d'audit, battements des serveurs
-- (architecture, sections 4.3, 5.8, 8.1 et décision 7).
--
-- Migration légère, appliquée serveurs en marche sous lock_timeout (`synalyse migrate`) : les
-- tables chaudes sont modifiées d'abord, toujours dans le même ordre. Celles qu'une étape de la
-- conservation tient longtemps (`projects`, `job_state`) viennent en tête : pendant l'attente de
-- leur verrou, la migration ne tient encore rien, et `users`, lue à chaque requête authentifiée,
-- n'est prise qu'à la fin, pour un instant.

-- Mode exempté de consentement (architecture § 4.3) : réservé, sans effet dans cette version.
ALTER TABLE projects ADD COLUMN exempt_mode BOOLEAN NOT NULL DEFAULT false;

-- Heure de la dernière erreur d'une tâche, gardée après un succès : la page « État » en montre
-- l'âge. Création de la ligne : une conservation qui n'a jamais réussi n'est en retard que
-- 48 heures après.
ALTER TABLE job_state
    ADD COLUMN last_error_at TIMESTAMPTZ,
    ADD COLUMN created_at TIMESTAMPTZ NOT NULL DEFAULT now();
UPDATE job_state SET last_error_at = now() WHERE last_error IS NOT NULL;

-- Portée « read_personal » : la lecture des analyses, plus les personnes et les enregistrements.
-- Une portée « read » ne lit plus que les analyses.
ALTER TABLE api_tokens DROP CONSTRAINT api_tokens_scope_check,
    ADD CONSTRAINT api_tokens_scope_check CHECK (scope IN ('read', 'read_personal', 'ingest', 'admin'));

-- Adresse IP des utilisateurs de l'interface dans le journal (décision 7, option C) : complète,
-- tronquée (/24, /48) ou absente, gardée six mois au plus (183 jours par défaut). Le journal se
-- garde un an au moins : le rôle application, qui peut modifier ce réglage, ne peut donc pas
-- faire effacer par la purge les entrées de l'année écoulée.
ALTER TABLE organizations
    ADD COLUMN audit_ip TEXT NOT NULL DEFAULT 'full' CHECK (audit_ip IN ('full', 'truncated', 'none')),
    ADD COLUMN audit_ip_days INTEGER NOT NULL DEFAULT 183 CHECK (audit_ip_days BETWEEN 1 AND 183),
    ADD COLUMN audit_retention_days INTEGER NOT NULL DEFAULT 365 CHECK (audit_retention_days BETWEEN 365 AND 3650);

-- Comptes du personnel de support : aucun droit propre, seulement les accès ouverts par une
-- organisation.
ALTER TABLE users ADD COLUMN support_staff BOOLEAN NOT NULL DEFAULT false;

-- Rôle propre à un projet ; sans ligne, le rôle dans l'organisation s'applique. Les propriétaires
-- et administrateurs de l'organisation gardent le leur sur tous ses projets ; « none » ferme le
-- projet à un membre.
CREATE TABLE project_memberships (
    project_id  BIGINT      NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    user_id     BIGINT      NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role        TEXT        NOT NULL CHECK (role IN ('admin', 'member', 'viewer', 'none')),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, user_id)
);
CREATE INDEX project_memberships_user_idx ON project_memberships (user_id);

-- Accès du support ouvert par un administrateur de l'organisation : borné dans le temps, en
-- lecture seule par défaut, sur un projet ou sur tous (project_id NULL).
CREATE TABLE support_grants (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    org_id         BIGINT      NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    project_id     BIGINT      REFERENCES projects(id) ON DELETE CASCADE,
    write          BOOLEAN     NOT NULL DEFAULT false,
    personal_data  BOOLEAN     NOT NULL DEFAULT false,
    reason         TEXT        NOT NULL DEFAULT '',
    opened_by      BIGINT      REFERENCES users(id) ON DELETE SET NULL,
    opened_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at     TIMESTAMPTZ NOT NULL,
    closed_at      TIMESTAMPTZ,
    closed_by      BIGINT      REFERENCES users(id) ON DELETE SET NULL,
    CHECK (expires_at > opened_at)
);
CREATE INDEX support_grants_org_idx ON support_grants (org_id, expires_at);

-- Journal d'audit : ajout seul pour le rôle application (ni UPDATE, ni DELETE, ni TRUNCATE,
-- retirés par `synalyse migrate`). Pas de clé étrangère : une entrée survit à ce qu'elle décrit.
-- Jamais de secret ni de valeur de jeton dans before/after ; jamais l'adresse d'un visiteur.
CREATE TABLE audit_log (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    org_id       BIGINT,
    project_id   BIGINT,
    actor_type   TEXT        NOT NULL CHECK (actor_type IN ('user', 'token', 'support', 'system', 'anonymous')),
    actor_id     BIGINT,
    actor_label  TEXT        NOT NULL DEFAULT '',
    action       TEXT        NOT NULL,
    target_type  TEXT        NOT NULL DEFAULT '',
    target_id    TEXT        NOT NULL DEFAULT '',
    before       JSONB,
    after        JSONB,
    request_id   TEXT,
    ip           INET
);
-- Page du journal et purge organisation par organisation ; les adresses IP, rares (connexions
-- seulement), ont leur index partiel pour leur effacement et leur troncature.
CREATE INDEX audit_log_org_at_idx ON audit_log (org_id, at);
CREATE INDEX audit_log_ip_idx ON audit_log (org_id, at) WHERE ip IS NOT NULL;

-- Battement de chaque serveur (§ 5.8), toutes les 15 secondes : rôles, version, compteurs de
-- l'ingestion. Lu par la page « État » et « synalyse status ».
CREATE TABLE server_heartbeats (
    name        TEXT        PRIMARY KEY,
    roles       TEXT        NOT NULL,
    version     TEXT        NOT NULL,
    started_at  TIMESTAMPTZ NOT NULL,
    seen_at     TIMESTAMPTZ NOT NULL,
    stats       JSONB       NOT NULL DEFAULT '{}'
);

-- Pertes et refus de l'ingestion, par heure : les compteurs d'un serveur survivent à son arrêt,
-- et la page « État » montre ceux des sept derniers jours. Aucune donnée de visiteur ni de projet.
CREATE TABLE ingest_counters (
    hour    TIMESTAMPTZ NOT NULL,
    kind    TEXT        NOT NULL CHECK (kind IN ('lost', 'rejected')),
    reason  TEXT        NOT NULL,
    n       BIGINT      NOT NULL,
    PRIMARY KEY (hour, kind, reason)
);
