-- 0017 « sels » : réécrit la table des sels. Effacés par DELETE jusqu'ici, ceux des jours passés
-- restaient dans son fichier : l'administrateur de la base pouvait les y relire et, avec eux,
-- retrouver l'adresse IP d'une visite. Les sels qui servent encore sont gardés.
--
-- Désormais, `ingest::salts::purge` vide la table par TRUNCATE. Le rôle application en reçoit le
-- droit juste après les migrations : c'est aussi pour cela que celle-ci est numérotée.
--
-- Migration légère : la table tient quelques lignes.

CLUSTER visitor_salts USING visitor_salts_pkey;
