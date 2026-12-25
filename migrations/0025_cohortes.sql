-- 0025 « cohortes » : des personnes réunies par des règles, ou rangées dans une liste.
--
-- Une cohorte se calcule à l'avance (tâche `cohorts`) : la lire ne coûte alors qu'un index, dans une condition, une
-- répartition ou une liste de personnes.
--
-- Migration légère : trois tables vides.

CREATE TABLE cohorts (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id   BIGINT      NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name         TEXT        NOT NULL CHECK (name <> ''),
    note         TEXT        NOT NULL DEFAULT '',
    -- NULL pour une liste : ses personnes n'y entrent et n'en sortent qu'à la main.
    rules        JSONB,
    -- Change avec les règles : un calcul commencé avant n'efface pas la demande d'un nouveau.
    edition      BIGINT      NOT NULL DEFAULT 0,
    -- Change avec les personnes : une réponse gardée qui la lit ne vaut plus.
    version      BIGINT      NOT NULL DEFAULT 0,
    people       BIGINT      NOT NULL DEFAULT 0,
    computed_at  TIMESTAMPTZ,
    -- Prochain calcul : chacune à son tour, la plus en retard d'abord.
    due_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Quelqu'un attend ce calcul, ou une cohorte qu'elle cite a changé.
    asked        BOOLEAN     NOT NULL DEFAULT true,
    -- Édition dont les personnes se rangent encore, par paquets (`cohort_moves`).
    moving       BIGINT,
    -- Pourquoi le dernier calcul n'a pas abouti ; la cohorte garde alors les personnes du précédent.
    error        TEXT,
    created_by   BIGINT      REFERENCES users(id) ON DELETE SET NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX cohorts_project_idx ON cohorts (project_id);
CREATE INDEX cohorts_due_idx ON cohorts (due_at);

-- Une fiche effacée ou réunie à une autre sort d'elle-même de ses cohortes.
CREATE TABLE cohort_people (
    cohort_id   BIGINT NOT NULL REFERENCES cohorts(id) ON DELETE CASCADE,
    project_id  BIGINT NOT NULL,
    person_id   BIGINT NOT NULL,
    PRIMARY KEY (cohort_id, person_id),
    FOREIGN KEY (project_id, person_id) REFERENCES persons (project_id, id) ON DELETE CASCADE
);
CREATE INDEX cohort_people_person_idx ON cohort_people (project_id, person_id);

-- Qui doit entrer dans une cohorte, ou en sortir. Ranger une personne retient sa fiche, et fait attendre qui la réunit ou
-- l'efface : un calcul écrit donc ici tout ce qu'il change, sans rien retenir, puis le range par paquets.
CREATE TABLE cohort_moves (
    cohort_id   BIGINT  NOT NULL REFERENCES cohorts(id) ON DELETE CASCADE,
    person_id   BIGINT  NOT NULL,
    enters      BOOLEAN NOT NULL,
    PRIMARY KEY (cohort_id, person_id)
);
