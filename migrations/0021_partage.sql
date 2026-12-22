-- 0021 « partage » : liens qui ouvrent un tableau de bord ou une analyse sans compte.
--
-- `token` fait l'adresse du lien ; il reste lisible, pour la redonner à qui gère le lien. Un mot de passe, lui, n'est
-- gardé que par son empreinte : le serveur le tire au hasard, assez long pour qu'aucune liste ne le contienne.
-- `locked` dit à part que le lien en demande un : retirer le dernier mot de passe n'ouvre rien. `approved` garde
-- l'empreinte des analyses sensibles qu'un administrateur a laissées sortir ; modifiées, elles se referment. `until`
-- est le dernier jour du lien, à l'heure du site.
--
-- Migration légère : les tables sont vides.

CREATE TABLE shares (
    id              BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id      BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    dashboard_id    BIGINT REFERENCES dashboards(id) ON DELETE CASCADE,
    insight_id      BIGINT REFERENCES insights(id) ON DELETE CASCADE,
    token           TEXT NOT NULL UNIQUE,
    locked          BOOLEAN NOT NULL,
    embed           BOOLEAN NOT NULL,
    notes           BOOLEAN NOT NULL,
    approved        TEXT[] NOT NULL DEFAULT '{}',
    until           DATE,
    created_by      BIGINT REFERENCES users(id) ON DELETE SET NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_viewed_at  TIMESTAMPTZ,
    revoked_at      TIMESTAMPTZ,
    CHECK ((dashboard_id IS NULL) <> (insight_id IS NULL))
);
CREATE INDEX shares_project_idx ON shares (project_id) WHERE revoked_at IS NULL;
CREATE INDEX shares_dashboard_idx ON shares (dashboard_id) WHERE revoked_at IS NULL;
CREATE INDEX shares_insight_idx ON shares (insight_id) WHERE revoked_at IS NULL;

CREATE TABLE share_passwords (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    share_id    BIGINT NOT NULL REFERENCES shares(id) ON DELETE CASCADE,
    note        TEXT NOT NULL,
    hash        BYTEA NOT NULL,
    created_by  BIGINT REFERENCES users(id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX share_passwords_share_idx ON share_passwords (share_id);

-- Laissez-passer remis contre un mot de passe : il tombe avec lui.
CREATE TABLE share_passes (
    token_hash   BYTEA PRIMARY KEY,
    password_id  BIGINT NOT NULL REFERENCES share_passwords(id) ON DELETE CASCADE,
    expires_at   TIMESTAMPTZ NOT NULL
);
CREATE INDEX share_passes_password_idx ON share_passes (password_id);
CREATE INDEX share_passes_expiry_idx ON share_passes (expires_at);
