ALTER TABLE projects ADD COLUMN matomo_site_id INTEGER CHECK (matomo_site_id > 0);
CREATE UNIQUE INDEX projects_matomo_site_id_key ON projects (matomo_site_id)
    WHERE matomo_site_id IS NOT NULL AND archived_at IS NULL;
