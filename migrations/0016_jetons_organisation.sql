-- 0016 « jetons_organisation » : un jeton d'API peut ouvrir tous les projets d'une organisation,
-- présents et à venir, au lieu d'un seul : de quoi suivre tous ses sites depuis un tableau de bord
-- interne, sans un jeton par site ni compte partagé.
--
-- Un jeton vise un projet ou une organisation, jamais les deux ni aucun. Les jetons existants
-- gardent leur projet.
--
-- Migration légère : la contrainte se vérifie sur une table de quelques lignes.

ALTER TABLE api_tokens
    ADD COLUMN org_id BIGINT REFERENCES organizations(id) ON DELETE CASCADE,
    ALTER COLUMN project_id DROP NOT NULL,
    ADD CONSTRAINT api_tokens_target_check CHECK (num_nonnulls(project_id, org_id) = 1);

CREATE INDEX api_tokens_org_idx ON api_tokens (org_id) WHERE org_id IS NOT NULL;
