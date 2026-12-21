-- 0014 « statistiques » : ANALYZE automatique plus fréquent des partitions d'`events` et de
-- `sessions` (étape 5a-4c).
--
-- Les lectures visent surtout la tête de la série (aujourd'hui, hier). Aucun index ne commence par
-- `ts` ni par `anchor_at` : PostgreSQL ne peut pas lire leur maximum réel, et il estime à une ligne
-- toute période postérieure au dernier ANALYZE. Le seuil par défaut, 10 % des lignes de la table,
-- laissait la tête hors des statistiques jusqu'à trois jours en fin de mois : la jointure des
-- événements et des visites du jour devenait une boucle imbriquée quadratique (20 s pour 20 000
-- événements et 3 000 visites dans une base de 3 M d'événements, 0,9 s une fois les statistiques à
-- jour). Désormais, l'ANALYZE automatique passe après 1 000 lignes modifiées plus 0,2 % des lignes
-- de la partition : en fin de mois, au moins 1,4 h d'événements (0,2 % de 30 jours), environ 2 h à
-- 1 M d'événements par mois et 4 h à 0,3 M.
--
-- Les partitions créées ensuite reçoivent ces paramètres à leur création, et une table détachée à
-- son rattachement (`Table::params`, dans src/store/pg/partitions.rs, qui vérifie que les deux
-- textes concordent). Celles qui existent les reçoivent ici, détachement en attente compris.
--
-- Migration légère : `ALTER TABLE … SET` d'un paramètre de l'autovacuum ne prend que SHARE UPDATE
-- EXCLUSIVE sur chaque partition, qui laisse passer lectures et écritures. Un autovacuum en cours
-- sur une partition s'interrompt de lui-même devant ce verrou, sauf celui qui prévient le
-- bouclage des identifiants de transaction : la migration échoue alors après ses essais, et se
-- relance une fois ce VACUUM fini.

DO $$
DECLARE
    part text;
BEGIN
    FOR part IN
        SELECT format('%I.%I', n.nspname, c.relname)
          FROM pg_inherits i
          JOIN pg_class c ON c.oid = i.inhrelid
          JOIN pg_namespace n ON n.oid = c.relnamespace
         WHERE i.inhparent IN ('public.events'::regclass, 'public.sessions'::regclass)
         ORDER BY 1
    LOOP
        EXECUTE format('ALTER TABLE %s SET (autovacuum_analyze_threshold = 1000, autovacuum_analyze_scale_factor = 0.002)', part);
    END LOOP;
END
$$;
