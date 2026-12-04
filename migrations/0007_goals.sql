CREATE TABLE goals (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('page', 'page_prefix', 'event', 'matomo')),
    value TEXT NOT NULL,
    deleted_at TIMESTAMPTZ
);
CREATE INDEX goals_project_idx ON goals (project_id, id) WHERE deleted_at IS NULL;
