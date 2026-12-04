ALTER TABLE projects ADD COLUMN audience_retention_days INTEGER NOT NULL DEFAULT 395
    CHECK (audience_retention_days BETWEEN 1 AND 800);

CREATE TABLE audience_archive_days (
    project_id BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    day DATE NOT NULL,
    sessions BIGINT NOT NULL,
    visitors BIGINT NOT NULL,
    pageviews BIGINT NOT NULL,
    events BIGINT NOT NULL,
    bounces BIGINT NOT NULL,
    seconds DOUBLE PRECISION NOT NULL,
    PRIMARY KEY (project_id, day)
);

CREATE TABLE audience_archive_breakdowns (
    project_id BIGINT NOT NULL,
    day DATE NOT NULL,
    dimension TEXT NOT NULL,
    label TEXT NOT NULL,
    visitors BIGINT NOT NULL,
    sessions BIGINT NOT NULL,
    pageviews BIGINT NOT NULL,
    bounces BIGINT NOT NULL,
    hits BIGINT NOT NULL,
    FOREIGN KEY (project_id, day) REFERENCES audience_archive_days(project_id, day) ON DELETE CASCADE
);
CREATE INDEX audience_archive_breakdowns_lookup_idx ON audience_archive_breakdowns (project_id, dimension, day);
