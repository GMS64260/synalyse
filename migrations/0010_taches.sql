-- 0010 « tâches » : état des tâches de fond, demandes de partitions, sel non journalisé
-- (architecture, sections 3.7, 5.8 et 8.4).

-- Une ligne par tâche, et par projet pour les tâches propres à un projet (project_id 0 sinon).
-- Une étape prend sa ligne par « FOR UPDATE SKIP LOCKED » dans sa propre transaction ; une étape
-- qui ne tient pas dans une transaction (DETACH … CONCURRENTLY) prend un bail : « holder »,
-- « lease_until » et un numéro de génération, sans lequel son avancement n'est pas enregistré.
CREATE TABLE job_state (
    task         TEXT        NOT NULL,
    project_id   BIGINT      NOT NULL DEFAULT 0,
    next_run     TIMESTAMPTZ NOT NULL,
    last_ok      TIMESTAMPTZ,
    last_error   TEXT,
    holder       TEXT,
    lease_until  TIMESTAMPTZ,
    generation   BIGINT      NOT NULL DEFAULT 0,
    PRIMARY KEY (task, project_id)
);
CREATE INDEX job_state_due_idx ON job_state (task, next_run);

-- Mois demandés par un import qui vise une partition absente : la tâche « partitions » les crée
-- et les garde un jour au moins, le temps que l'import revienne.
CREATE TABLE partition_requests (
    month         DATE        PRIMARY KEY CHECK (extract(day FROM month) = 1),
    requested_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Sels de l'empreinte quotidienne : ni journal (WAL), ni réplica, ni sauvegarde physique.
-- Les sels en cours ont pu entrer dans une sauvegarde : on les oublie, de nouveaux sont tirés
-- au premier événement (les visiteurs uniques du jour sont coupés une fois).
TRUNCATE visitor_salts;
ALTER TABLE visitor_salts SET UNLOGGED;
