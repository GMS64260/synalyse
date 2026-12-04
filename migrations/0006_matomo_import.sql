CREATE TABLE matomo_imported_visits (
    project_id BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    matomo_site_id INTEGER NOT NULL,
    visit_id BIGINT NOT NULL,
    PRIMARY KEY (project_id, matomo_site_id, visit_id)
);
