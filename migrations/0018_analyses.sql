-- 0018 « analyses » : analyses enregistrées (tendances, assiduité, cycle de vie).
--
-- `query` garde la définition telle que l'API la reçoit (docs/analyses.md) ; `kind` la répète, pour
-- dresser une liste sans la lire. Les identifiants commencent à un million : les entonnoirs de `funnels`
-- pourront rejoindre cette table en gardant les leurs.
--
-- Migration légère : la table est vide.

CREATE TABLE insights (
    id          BIGINT GENERATED ALWAYS AS IDENTITY (START WITH 1000000) PRIMARY KEY,
    project_id  BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    kind        TEXT NOT NULL,
    query       JSONB NOT NULL,
    created_by  BIGINT REFERENCES users(id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    deleted_at  TIMESTAMPTZ
);
CREATE INDEX insights_project_idx ON insights (project_id, updated_at DESC, id DESC) WHERE deleted_at IS NULL;
