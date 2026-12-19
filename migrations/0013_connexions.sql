-- 0013 « connexions » : limiteur des essais de connexion partagé par les serveurs, et index du
-- journal d'audit filtré par site.
--
-- `login_attempts` : échecs récents par clé, sur une fenêtre de quinze minutes. La clé est une
-- empreinte SHA-256 de l'adresse électronique, ou de l'adresse IP, salée par le sel du jour :
-- ni l'une ni l'autre n'est stockée en clair, et une clé ne relie pas deux jours. UNLOGGED : un
-- arrêt brutal la vide, ce qui ne fait que rouvrir une fenêtre. Les lignes échues sont retirées
-- par la tâche `salts_purge`.
--
-- `audit_log_org_project_at_idx` : le journal d'un site (`?project=`) se lit page par page avec
-- la borne du curseur dans l'index, au lieu de relire l'historique de toute l'organisation.
--
-- Migration légère : une table neuve, et un index sur le journal d'audit, table en ajout seul ;
-- sa construction retient les écritures du journal le temps qu'elle dure (quelques secondes pour
-- un million de lignes), sous `lock_timeout`.

CREATE UNLOGGED TABLE login_attempts (
    key          BYTEA PRIMARY KEY,
    window_start TIMESTAMPTZ NOT NULL,
    failures     INTEGER NOT NULL,
    -- Le blocage de cette fenêtre a déjà son entrée au journal d'audit.
    logged       BOOLEAN NOT NULL DEFAULT false
);

CREATE INDEX audit_log_org_project_at_idx ON audit_log (org_id, project_id, at);
