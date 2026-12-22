-- 0019 « tableaux » : tableaux de bord.
--
-- `content` garde les réglages, les groupes et les tuiles tels que l'API les reçoit (docs/tableaux.md). Une tuile y
-- cite une analyse par son identifiant ; `dashboard_insights` le répète, pour dire quels tableaux montrent une
-- analyse sans relire tous les contenus. `version` avance à chaque modification : deux personnes qui modifient le
-- même tableau ne s'effacent pas l'une l'autre.
--
-- Migration légère : les tables sont vides.

CREATE TABLE dashboards (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id  BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    content     JSONB NOT NULL,
    version     BIGINT NOT NULL DEFAULT 1,
    created_by  BIGINT REFERENCES users(id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    deleted_at  TIMESTAMPTZ
);
CREATE INDEX dashboards_project_idx ON dashboards (project_id, updated_at DESC, id DESC) WHERE deleted_at IS NULL;

CREATE TABLE dashboard_insights (
    dashboard_id  BIGINT NOT NULL REFERENCES dashboards(id) ON DELETE CASCADE,
    insight_id    BIGINT NOT NULL REFERENCES insights(id) ON DELETE CASCADE,
    PRIMARY KEY (dashboard_id, insight_id)
);
CREATE INDEX dashboard_insights_insight_idx ON dashboard_insights (insight_id);
