# Synalyse

Mesure d'audience et analyse produit auto-hébergées : entonnoirs, parcours, rétention, enregistrements de session et heatmaps. Un binaire Rust et un PostgreSQL, là où les plateformes équivalentes demandent une quarantaine de conteneurs.

> Projet jeune : la mesure d'audience, les entonnoirs, les parcours, la rétention, les fiches d'utilisateurs et les enregistrements de session fonctionnent, le reste de la feuille de route est à venir. Pas encore de version publiée.

## Pourquoi

PostHog répond au besoin, mais son auto-hébergement demande 16 Go de RAM, ClickHouse, Kafka et Redis. Matomo est léger, mais ses fonctions d'analyse produit sont payantes et propriétaires. Synalyse vise l'essentiel du premier avec l'empreinte du second.

## Principes

- **Léger d'abord** : tourne sur un petit serveur avec moins de 300 Mo de RAM, base comprise.
- **Fait pour grandir** : serveur sans état, événements partitionnés, stockage isolé derrière une interface pour accueillir un moteur en colonnes le jour où le volume l'exige.
- **Sans bandeau par défaut** : la mesure d'audience de base ne pose aucun cookie et ne reconnaît pas un visiteur d'un jour à l'autre. Les fonctions qui demandent un consentement (enregistrements, heatmaps, suivi dans le temps) ne s'activent qu'après acceptation.
- **Vos données chez vous** : aucune dépendance à un service tiers, l'adresse IP n'est jamais stockée.
- **Code original** : écrit de zéro, sans reprise de Matomo, de PostHog ni de leurs extensions. Seule bibliothèque tierce embarquée dans les pages : [rrweb](https://github.com/rrweb-io/rrweb) (MIT) pour les enregistrements, dans `vendor/`.

## Feuille de route

| Lot | Contenu | État |
|---|---|---|
| 0 | Socle : schéma, organisations et projets, comptes, ingestion, traceur | Fait |
| 1 | Mesure d'audience et interface web | Fait |
| 1 bis | Collecte et rapports compatibles Matomo, import des visites brutes et objectifs | Implémenté en développement. Pilote et copie de l’historique réel à valider |
| 2 | Entonnoirs et parcours des visiteurs | Fait |
| 3 | Utilisateurs identifiés, fiches, rétention | Fait (cohortes enregistrées à venir) |
| 4 | Enregistrements de session : consentement, masquage, lecteur | Fait |
| 5 | Heatmaps | À venir |
| 6 | Capture automatique des clics, erreurs JavaScript | À venir |
| 7 | Feature flags, tests A/B, sondages | À venir |
| 8 | Entreprise : SSO, journal d'audit, rôles fins, stockage en colonnes | À venir |

## Essayer

Il faut Docker et Node.js 22 ou plus récent. La compilation se fait dans un conteneur.

```bash
bin/dev build                                   # compile le serveur
bin/dev run                                     # démarre Synalyse et son PostgreSQL sur http://127.0.0.1:8292
bin/dev cli admin create --email vous@exemple.fr   # crée votre compte, affiche son mot de passe
bin/dev test                                    # tests d'intégration
```

Sur vos pages, une seule ligne :

```html
<script async src="https://votre-synalyse.exemple/c.js" data-key="CLÉ_DU_SITE"></script>
```

Configuration par variables d'environnement : `SYNALYSE_DATABASE_URL` (obligatoire), `SYNALYSE_DATABASE_OWNER_URL`, `SYNALYSE_ROLES`, `SYNALYSE_LISTEN`, `SYNALYSE_BASE_URL`, `SYNALYSE_TRUSTED_PROXIES`, `SYNALYSE_DATA_DIR` (dossier des enregistrements, à placer sur un volume persistant).

## Base de données et migrations

Synalyse demande PostgreSQL 16 ou plus, sans extension. Il s'y connecte sous deux rôles. Le rôle propriétaire possède le schéma : il applique les migrations et crée les partitions mensuelles. Le rôle application, celui de `SYNALYSE_DATABASE_URL`, lit et écrit les données sans pouvoir modifier le schéma. Donnez l'adresse du propriétaire dans `SYNALYSE_DATABASE_OWNER_URL` à `synalyse migrate` et au seul serveur qui porte le rôle `worker` (voir « Rôles et tâches de fond ») : les serveurs qui ne font que répondre aux requêtes n'en ont pas besoin. Sans elle, un seul rôle fait tout, ce qui convient à un essai. Cette connexion doit être directe, ou passer par un pgBouncer en mode session : la tâche `partitions` tient des verrous et des réglages de session, qu'un pgBouncer en mode transaction répartirait sur plusieurs connexions.

```sql
CREATE ROLE synalyse_owner LOGIN PASSWORD '…';
CREATE ROLE synalyse_app LOGIN PASSWORD '…';
CREATE DATABASE synalyse OWNER synalyse_owner;
```

Seule la commande `synalyse migrate` applique les migrations. Elle donne ensuite au rôle application ses droits sur les tables, lui retire le droit de créer des objets dans le schéma `public` et refuse de continuer si ce rôle peut encore modifier le schéma (superutilisateur, membre du propriétaire). `synalyse serve` et les autres commandes refusent de démarrer sur un schéma en retard et indiquent la commande à lancer. Sur une installation à un seul serveur, `synalyse serve --migrate` applique les migrations au démarrage, sauf celles marquées lourdes, qui copient des données : celles-ci passent par `synalyse migrate`, serveurs arrêtés. Sur une base neuve, sans données à copier, `serve --migrate` installe tout le schéma.

Une installation existante n'a qu'un rôle, propriétaire de toutes les tables. Le plus simple est de le garder comme propriétaire : créez seulement le rôle application, donnez l'ancienne adresse dans `SYNALYSE_DATABASE_OWNER_URL` et celle du rôle application dans `SYNALYSE_DATABASE_URL`. Pour confier le schéma à un nouveau rôle propriétaire, transférez d'abord la propriété des objets, en superutilisateur : `REASSIGN OWNED BY ancien_role TO synalyse_owner;`.

La migration 9 réécrit les tables d'événements, de visites et de visiteurs. Elle est lourde. Pour une base existante :

1. arrêtez tous les serveurs Synalyse, de toute version, et ce qui les relance (service systemd, conteneur redémarré automatiquement). `synalyse migrate` refuse de lancer une migration lourde tant qu'une autre connexion est ouverte sur la base et nomme ces connexions ; `synalyse migrate --force` passe outre quand on sait qu'elles ne viennent pas d'un serveur (une session `psql`, par exemple) ;
2. sauvegardez la base (`pg_dump -Fc --exclude-table-data=visitor_salts`) et vérifiez la place libre. Avant la migration 10, la table des sels est encore journalisée : l'option garde hors de la sauvegarde les sels du jour et de la veille, qui permettraient de retrouver les adresses IP des empreintes (une restauration sans sel ne coûte qu'un recomptage des visiteurs anonymes du jour). Pour la place : la copie garde les anciennes tables et en écrit de nouvelles, environ une fois et demie plus grosses. Prévoyez au moins deux fois la taille actuelle des tables `events`, `sessions` et `visitors`, plus le journal de PostgreSQL. `synalyse migrate` affiche ce volume en commençant. Un disque plein arrête PostgreSQL ;
3. lancez `synalyse migrate` : la copie avance mois par mois et reprend où elle s'était arrêtée après une interruption. Sur la base de développement, 67 000 événements ont migré en 5 secondes : la durée croît avec le nombre d'événements ;
4. lancez `synalyse migrate verify 9` : la commande compare, par projet et par jour, puis événement par événement, les anciennes tables (conservées sous le suffixe `_v1`) et les nouvelles. Elle affiche les écarts, sans identifiant d'utilisateur ni propriété, et sort en erreur s'il en trouve. Les lignes « information » signalent les visites qui changent de jour parce que le fuseau d'un projet a changé depuis leur collecte : le jour se calcule désormais avec le fuseau courant ;
5. lancez `synalyse migrate verify 9 --drop` : après une vérification sans écart, il supprime les anciennes tables. Faites-le avant de redémarrer les serveurs : ces tables gardent des identifiants d'utilisateurs et des propriétés que la conservation et la suppression des données n'atteignent plus. La sauvegarde de l'étape 2 suffit pour revenir en arrière ;
6. redémarrez les serveurs.

Revenir à la version précédente, c'est restaurer la sauvegarde : l'ancien binaire ne reconnaît pas le schéma 9 et ne doit pas être relancé sur une base migrée.

Deux définitions changent avec la migration 9. `nb_actions` (API compatible Matomo) ne compte plus les conversions d'objectifs. Un ancien événement personnalisé dont le nom commence par `$`, préfixe désormais réservé aux événements système, n'est plus compté ni comme action ni comme événement personnalisé ; le rapport de `migrate verify` en donne le nombre.

En développement, `bin/dev reprise` rejoue ce parcours sur une base d'essai au schéma 8 (`tests/reprise/0008.sql`) et compare les réponses de l'API avant et après.

La migration 10 est légère : elle crée l'état des tâches de fond et rend la table des sels non journalisée. Elle efface au passage les sels en cours, qui ont pu entrer dans une sauvegarde : le jour de la migration, un visiteur anonyme peut être compté deux fois.

## Rôles et tâches de fond

`synalyse serve` porte quatre rôles, tous par défaut : `web`, `ingest` et `query` répondent en HTTP, `worker` lance les tâches de fond. Une installation à un seul processus n'a rien à régler. Pour répartir la charge, lancez plusieurs serveurs avec `SYNALYSE_ROLES=web,ingest,query` derrière un répartiteur, sans `SYNALYSE_DATABASE_OWNER_URL`, et un ou deux serveurs avec `SYNALYSE_ROLES=worker` et l'adresse du propriétaire. Un serveur de rôle `worker` seul ne répond qu'à `/healthz`, mais il écoute quand même sur `SYNALYSE_LISTEN` : sur la même machine qu'un serveur HTTP, donnez-lui un autre port. Il refuse de démarrer si la connexion propriétaire ne peut pas créer les partitions. Plusieurs serveurs `worker` peuvent tourner ensemble : l'état des tâches vit dans la table `job_state`, et une tâche n'est jamais lancée deux fois en même temps. Chaque tâche tourne dans sa propre boucle : un long rattrapage de la conservation ne retarde ni la purge du sel ni la création d'un mois. Les enregistrements de session sont effacés par le serveur `worker` : il doit voir le même `SYNALYSE_DATA_DIR` que les serveurs qui les reçoivent, donc tourner sur la même machine qu'eux tant que les enregistrements restent sur disque.

| Tâche | Rythme | Rôle |
|---|---|---|
| `partitions` | chaque heure, et dès qu'un import demande un mois | tient les partitions mensuelles d'`events` et de `sessions`, de « maintenant moins la plus longue conservation des projets » à « maintenant plus deux mois » |
| `salts_purge` | chaque jour à 2 h UTC | efface le sel de l'empreinte de la veille |
| `retention` | chaque heure, projet par projet | archive les journées expirées, purge leur détail, y compris les événements hors visite, puis les personnes inactives |
| `recordings_purge` | chaque heure | efface les enregistrements de session expirés et leurs fichiers |

Toutes ces tâches dépendent du serveur `worker`. Sans lui, la conservation n'est plus tenue, les mois à venir ne sont pas créés (deux mois plus tard, les événements reçus sont perdus) et les enregistrements expirés restent. Sur une installation sans serveur `worker`, planifiez `synalyse jobs run` (cron, minuterie systemd) toutes les heures au moins, avec `SYNALYSE_DATABASE_OWNER_URL` et le même `SYNALYSE_DATA_DIR` que les serveurs. Avant d'effacer des enregistrements, la tâche vérifie qu'elle voit leur dossier : sinon elle s'arrête sans rien supprimer.

`synalyse jobs run` lance à la main les tâches dues, ou celles qu'on nomme. `--now` les lance même si elles ne sont pas dues. `--now 2026-11-01T00:00:00Z` les fait travailler à cette heure-là, sans déplacer leur calendrier (essais). `--project <id>` vise un projet. La tâche `partitions` demande `SYNALYSE_DATABASE_OWNER_URL`. `retention` et `recordings_purge` suppriment pour de bon : un instant futur avancerait leur échéance. Il est donc refusé, sauf avec `--allow-future`, réservé aux essais. Même ainsi, il ne vaut que pour `partitions`, qui ne retire jamais un mois que l'heure réelle garde, et pour `retention` d'un seul projet (`--project`).

Les partitions ne sont créées et supprimées que par la tâche `partitions`, jamais pendant l'écriture des événements. Elle crée une table séparée, puis la rattache, ce qui ne bloque ni les lectures ni les écritures. Elle supprime un mois par un détachement concurrent, puis supprime la table détachée. Un mois n'est supprimé que vide, c'est-à-dire une fois archivé par la conservation. Une table détachée à la main (pour un export, par exemple) n'est supprimée que vide : sinon elle est gardée, et le compte rendu le signale. Chaque opération attend un verrou 5 secondes au plus. Un passage crée d'abord les mois manquants, puis retire les anciens : si une longue requête occupe la table, seule l'opération bloquée échoue, et la tâche la reprend une minute plus tard. Un import qui vise un mois absent, par exemple une reprise d'historique, reçoit `503` avec `Retry-After: 15`. Le mois est alors demandé à la tâche, qui le crée dans les secondes qui suivent. L'appel se rejoue ensuite tel quel. `synalyse matomo import` attend lui-même la création du mois. Un import reçoit aussi `503`, avec `Retry-After: 5`, quand un autre import du même projet s'écrit ou que la conservation archive une journée de ce projet : il n'attend jamais à la place des événements en direct.

L'import par l'API est rejouable à partir de cette version. Chaque événement reçoit un identifiant déterministe, calculé à partir du visiteur, de l'utilisateur, de l'instant, du nom et de l'adresse, ou fourni par le champ `uuid`. Un événement déjà présent n'est pas réécrit : la réponse le compte dans `duplicates`, à côté d'`accepted` et de `rejected`. Une journée déjà archivée reste fermée aux imports. Les événements importés par l'API avant la migration 9 n'ont pas cet identifiant : rejouer un tel import sur des journées encore détaillées les écrirait une seconde fois. `synalyse matomo import`, lui, reconnaît toujours les visites déjà importées.

**Sauvegardes.** Le sel de l'empreinte des visiteurs anonymes vit dans une table non journalisée (`UNLOGGED`). Il n'entre ni dans le journal, ni dans les réplicas, ni dans une sauvegarde physique. Pour une sauvegarde logique, passez `--no-unlogged-table-data` à `pg_dump`. Le sel de la veille est effacé à 2 h UTC par le serveur `worker`, et au plus tard au premier événement que reçoit chaque serveur après 2 h UTC. Après cela, une empreinte ne permet plus de retrouver l'adresse IP. Après un arrêt brutal de PostgreSQL, la table est vidée : un nouveau sel est tiré, et les visiteurs anonymes de ce jour-là sont comptés deux fois au plus.

## Reprendre un site Matomo

Dans les réglages du projet, ouvrez **Compatibilité Matomo**, puis renseignez l’identifiant numérique Matomo et les domaines autorisés. Cette opération demande un droit d’administration du projet. L’API accepte aussi `PATCH /api/projects/<id>` avec `{"matomo_site_id": 3}`. Utilisez `null` pour retirer l’association.

Le pont accepte `GET` et `POST` de formulaire sur `/matomo.php`. Le script `/matomo.js` traite la file `_paq` des traceurs existants. Il mesure les pages, événements, liens sortants, téléchargements et objectifs explicites, sans identifiant persistant. L’URL `index.php?module=CoreAdminHome&action=optOutJS` sert le formulaire d’opposition et reprend le choix Matomo déjà enregistré par le navigateur.

Les intégrations existantes peuvent lire les visites, les pages, les sources, les appareils et les événements avec l’API de rapports compatible. Envoyez un formulaire `POST /index.php` avec `module=API`, `format=JSON` et `token_auth` dans le corps. Le jeton de lecture n’a accès qu’au site Matomo associé à son projet. Si le formulaire de l’intégration exige un jeton alphanumérique, créez-le avec `POST /api/projects/<id>/tokens` et `{"name":"Rapports Matomo","scope":"read","matomo_compatible":true}`.

Pour importer des visites closes, exécutez `bin/export-matomo.sql` sur une copie de la base MariaDB de Matomo. Le fichier attend le préfixe `matomo_` et les variables `@site_id`, `@from` et `@to`. Les dates sont en UTC et portent sur la fin de la visite, avec `@from` incluse et `@to` exclue.

```bash
{
  printf '%s\n' "SET @site_id = 3, @from = '2026-01-01', @to = '2026-02-01';"
  cat bin/export-matomo.sql
} | mariadb --batch --raw --skip-column-names matomo > visites.ndjson

synalyse matomo import 12 < visites.ndjson  # 12 est l’identifiant du projet Synalyse
```

En développement, utilisez `bin/dev cli matomo import 12` à la place. Chaque visite est importée avec ses dates et ses actions dans une transaction. Une relance ignore les visites déjà importées. Les rapports historiques agrégés pour lesquels Matomo a déjà supprimé les visites brutes restent dans Matomo. L’export contient les identifiants historiques de visiteurs et les URL avant nettoyage. Conservez-le au même niveau d’accès que la sauvegarde MariaDB.

Dans **Objectifs**, choisissez une page exacte, un préfixe de chemin, un nom d’événement ou un identifiant d’objectif Matomo. Le rapport montre les déclenchements, les visites converties et le taux de conversion par objectif, pour la période et les filtres sélectionnés.

### Comparer les deux collectes

Associez le même identifiant de site et le même fuseau horaire sur les deux services. Une fois la collecte parallèle active, choisissez des jours complets reçus par les deux services. Renseignez `MATOMO_URL`, `MATOMO_TOKEN`, `SYNALYSE_URL` et `SYNALYSE_TOKEN` dans l’environnement, puis lancez `node bin/compare-matomo.mjs 3 2026-11-01 2026-11-07`. Les bornes sont incluses. Le rapport compare les totaux, la série quotidienne et jusqu’à 200 actions suivies de chaque côté. Les jetons sont envoyés uniquement dans le corps des requêtes de rapports.

## Conservation des données d’audience

Les visites détaillées sont conservées 395 jours par défaut. Un administrateur peut modifier le délai dans **Réglages → Conservation des données d’audience**, entre 1 et 800 jours. La tâche `retention` agrège les journées arrivées à échéance, puis supprime leurs visites et événements bruts dans la même transaction, événements hors visite compris. Elle conserve les totaux et les répartitions par jour, et supprime les profils restés inactifs au-delà du délai. La commande `synalyse audience archive`, équivalente à `synalyse jobs run --now retention`, déclenche un passage immédiat. Un passage traite au plus 7 journées ou 50 000 lignes supprimées par projet (une journée n'est jamais coupée) : le reste attend le passage suivant, une minute plus tard. Le serveur de rôle `worker` effectue aussi ce passage chaque heure. Une journée n'est archivée qu'une fois toutes ses visites terminées. Après un changement de fuseau du projet, une journée déjà archivée peut recevoir un complément : ses totaux s'ajoutent, et le nombre de visiteurs uniques de cette journée devient une estimation haute.

Les archives alimentent les rapports d’audience non filtrés et les rapports compatibles Matomo. Les visiteurs uniques sur plusieurs jours sont estimés dès que des archives doivent être combinées. Le détail horaire, les filtres et les analyses de parcours, d’objectifs et de rétention utilisent les visites détaillées encore disponibles. Un jour archivé ne peut plus recevoir d’import détaillé. Si l’historique à reprendre est plus ancien que la durée choisie, prolongez cette durée avant de lancer l’import complet.

## Utilisateurs et rétention

Par défaut un visiteur est anonyme et n'est pas reconnu le lendemain. Deux appels changent cela :

```js
synalyse('identify', '42', { offre: 'pro' }); // utilisateur connecté de votre application, avec ses propriétés
synalyse('consent', true);                     // visiteur d'un site public qui a donné son accord
```

La visite déjà commencée lui est rattachée. Il apparaît alors dans la section Utilisateurs (ses visites, son fil de pages vues et d'actions) et dans le tableau de rétention, qui montre quelle part des nouveaux visiteurs revient, jour après jour, semaine après semaine ou mois après mois.

## Enregistrements de session

Coupés par défaut, ils s'activent site par site dans l'interface. Un visiteur n'est enregistré qu'après son accord, que votre site transmet :

```js
synalyse('consent', true);        // après acceptation dans votre bandeau
synalyse('identify', 'client-42'); // ou pour un utilisateur connecté de votre application
synalyse('consent', false);       // retrait : l'enregistrement s'arrête
```

L'enregistreur n'est téléchargé que par ces visiteurs. Ce qui est saisi dans un champ ne quitte jamais le navigateur ; `data-synalyse-mask` masque le texte d'une zone et `data-synalyse-block` la retire de l'enregistrement. La durée de conservation, la part des visites enregistrées et le plafond de stockage se règlent par site.

## Licence

AGPL v3 ou ultérieure. Voir [LICENSE](LICENSE). Si vous hébergez une version modifiée comme service, vous devez en publier les modifications.

Synalyse est un produit de [Synalto](https://synalto.eu), sans lien avec Matomo, InnoCraft ni PostHog.
