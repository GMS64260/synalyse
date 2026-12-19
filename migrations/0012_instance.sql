-- 0012 « instance » : identité de l'instance, qui lie le dossier de données (SYNALYSE_DATA_DIR)
-- à sa base. Le dossier en garde une copie (fichier `instance`) : le ménage des fichiers
-- d'enregistrement orphelins ne tourne que si les deux concordent. Un serveur branché sur une
-- autre base (essai, reprise, erreur de configuration) n'efface ainsi jamais les fichiers d'une
-- autre. Une sauvegarde emporte la table et le fichier : une restauration concorde.
--
-- Migration légère : une table neuve, aucune table chaude touchée. Le rôle application la lit
-- seulement (`synalyse migrate` retire ses autres droits).

CREATE TABLE instance (
    singleton  BOOLEAN PRIMARY KEY DEFAULT true CHECK (singleton),
    id         UUID NOT NULL DEFAULT gen_random_uuid(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
INSERT INTO instance DEFAULT VALUES;
