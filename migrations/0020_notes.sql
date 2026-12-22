-- 0020 « notes » : notes datées, montrées sous les graphiques.
--
-- `at` est à l'heure du site, comme les dates des graphiques : changer le fuseau d'un site ne déplace pas ses notes.
-- `insight_id` : la note ne se montre que sur cette analyse ; NULL, sur tous les graphiques du site. Une note
-- supprimée l'est vraiment : c'est un texte libre, qui peut dire plus qu'il ne faudrait.
--
-- Migration légère : la table est vide.

CREATE TABLE annotations (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id  BIGINT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    insight_id  BIGINT REFERENCES insights(id) ON DELETE CASCADE,
    at          TIMESTAMP NOT NULL,
    whole_day   BOOLEAN NOT NULL,
    text        TEXT NOT NULL,
    created_by  BIGINT REFERENCES users(id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX annotations_project_idx ON annotations (project_id, at DESC, id DESC);
CREATE INDEX annotations_insight_idx ON annotations (insight_id) WHERE insight_id IS NOT NULL;
