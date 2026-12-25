# Synalyse

Mesure d'audience et analyse produit auto-hébergées : tendances, entonnoirs, parcours, rétention et enregistrements de session. Un binaire Rust et un PostgreSQL, là où les plateformes équivalentes demandent une quarantaine de conteneurs.

> Projet jeune : la mesure d'audience, les [analyses](docs/analyses.md) (tendances, entonnoirs, parcours, rétention, assiduité, cycle de vie), les [tableaux de bord](docs/tableaux.md) et leur [partage](docs/partage.md), les entonnoirs, les parcours, la rétention, les fiches d'utilisateurs et les enregistrements de session fonctionnent, le reste de la feuille de route est à venir. Les versions publiées et leurs notes sont dans les [releases](https://github.com/GMS64260/synalyse/releases).

## Pourquoi

PostHog répond au besoin, mais son auto-hébergement demande 16 Go de RAM, ClickHouse, Kafka et Redis. Matomo est léger, mais ses fonctions d'analyse produit sont payantes et propriétaires. Synalyse vise l'essentiel du premier avec l'empreinte du second.

## Principes

- **Léger d'abord** : tourne sur un petit serveur avec moins de 300 Mo de RAM, base comprise.
- **Fait pour grandir** : serveur sans état, événements partitionnés, stockage isolé derrière une interface pour accueillir un moteur en colonnes le jour où le volume l'exige.
- **Sans bandeau par défaut** : la mesure d'audience de base ne pose aucun cookie, change chaque nuit l'empreinte d'un visiteur et n'affiche que des listes arrondies à la dizaine. Elle suit les critères de dispense de consentement de la CNIL : voir [Mesurer sans bandeau](docs/sans-bandeau.md), sa fiche d'auto-évaluation comprise. Les fonctions qui demandent un consentement (campagnes, utilisateurs, enregistrements, heatmaps, suivi dans le temps) s'ouvrent site par site.
- **Vos données chez vous** : aucune dépendance à un service tiers, l'adresse IP n'est jamais stockée.
- **Code original** : écrit de zéro, sans reprise de Matomo, de PostHog ni de leurs extensions. Seule bibliothèque tierce embarquée dans les pages : [rrweb](https://github.com/rrweb-io/rrweb) (MIT) pour les enregistrements, dans `vendor/`.

## Feuille de route

| Lot | Contenu | État |
|---|---|---|
| 0 | Socle : schéma, organisations et projets, comptes, ingestion, traceur | Fait |
| 1 | Mesure d'audience et interface web | Fait |
| 1 bis | Collecte et rapports compatibles Matomo, import des visites brutes et objectifs | Fait |
| 2 | Entonnoirs et parcours des visiteurs | Fait |
| 3 | Utilisateurs identifiés, fiches, rétention | Fait, [cohortes](docs/cohortes.md) et [groupes](docs/groupes.md) compris |
| 4 | Enregistrements de session : consentement, masquage, lecteur | Fait |
| 4 bis | Analyses : tendances, heures de la semaine, étendue et répartition des valeurs, formules, répartitions, conditions, comparaison, assiduité, cycle de vie, fichier CSV | Fait |
| 5 | Heatmaps | À venir |
| 6 | Capture automatique des clics, erreurs JavaScript | À venir |
| 7 | Feature flags, tests A/B, sondages | À venir |
| 8 | Entreprise : SSO, stockage en colonnes (journal d'audit, rôles par projet et accès du support : faits) | À venir |

## Essayer

Il faut Docker et Node.js 22 ou plus récent. La compilation se fait dans un conteneur.

```bash
bin/dev build                                   # compile le serveur
bin/dev run                                     # démarre Synalyse et son PostgreSQL sur http://127.0.0.1:8292
bin/dev cli admin create --email vous@exemple.fr   # crée votre compte, affiche son mot de passe
bin/dev test                                    # tests d'intégration
```

Autres commandes de développement : `bin/dev unit` (tests unitaires), `bin/dev reprise` (migration depuis le schéma 8), `bin/dev restauration` (sauvegarde, restauration, mêmes réponses), `bin/dev banc` (débit du rédacteur), `bin/dev petit` (palier S avec le binaire de release, mémoire mesurée), `bin/dev openapi` (réécrit `docs/openapi.json`), `bin/dev deny` (licences et avis de sécurité des dépendances), `bin/dev sbom` (nomenclature CycloneDX).

Pour une petite machine (un serveur et son PostgreSQL dans 300 Mio, sans swap), [`deploy/petit/`](deploy/petit/README.md) donne un `compose.yml`, la configuration de PostgreSQL et les mesures qui la justifient.

Sur vos pages, une seule ligne :

```html
<script async src="https://votre-synalyse.exemple/c.js" data-key="CLÉ_DU_SITE"></script>
```

L'adresse est celle de `SYNALYSE_BASE_URL`. La collecte, elle seule, peut aussi se servir sous un préfixe, par exemple celui de votre propre site : chargé par `https://exemple.fr/mesure/c.js`, le traceur envoie ses mesures à côté, sur `https://exemple.fr/mesure/i`. Votre mandataire transmet alors `c.js`, `refus.js`, `i`, `r`, `r.js` et `r/config` en retirant le préfixe. L'interface et l'API s'ouvrent à la racine d'une adresse.

Configuration par variables d'environnement : `SYNALYSE_DATABASE_URL` (obligatoire), `SYNALYSE_DATABASE_OWNER_URL`, `SYNALYSE_DATABASE_CA_FILE`, `SYNALYSE_ROLES`, `SYNALYSE_LISTEN`, `SYNALYSE_METRICS_LISTEN`, `SYNALYSE_BASE_URL` (adresse publique du service), `SYNALYSE_TRUSTED_PROXIES`, `SYNALYSE_DATA_DIR` (dossier des enregistrements, à placer sur un volume persistant), `SYNALYSE_LOG_FORMAT`, `SYNALYSE_SECURITY_CONTACT` (contact de `/.well-known/security.txt`, voir [SECURITY.md](SECURITY.md)), `SYNALYSE_INGEST_BUDGET_BYTES` et `SYNALYSE_INGEST_QUEUE_BYTES` (mémoire de la collecte, voir « Santé du service »), `SYNALYSE_WORKER_THREADS` (fils de travail, un par cœur par défaut), `SYNALYSE_BLOCKING_THREADS` (fils des opérations bloquantes : Argon2, gzip, fichiers ; 16 par défaut) et `SYNALYSE_DATABASE_POOL_SIZE` (connexions partagées de `serve`, 10 par défaut ; le rédacteur en a 2 à lui, et un serveur de rôle `worker` 2 pour la connexion propriétaire ; celles qui n'ont pas servi depuis cinq minutes sont fermées), `SYNALYSE_MAX_CONNECTIONS` (connexions HTTP servies à la fois, 1 024 par défaut) et `SYNALYSE_PASSWORD_CHECKS` (vérifications de mot de passe à la fois, 19 Mio chacune, 2 par défaut). Les adresses de la base et le mot de passe de `admin create` peuvent venir d'un fichier (voir « Secrets et connexion chiffrée à PostgreSQL »).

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

Sans numéro, `synalyse migrate verify` fait la vérification générale d'une base, par exemple après une restauration : schéma à jour, table des sels non journalisée, partitions du mois en cours et des deux suivants, nombre de lignes des tables principales, fichiers des enregistrements (voir [docs/sauvegarde.md](docs/sauvegarde.md)).

Revenir à la version précédente, c'est restaurer la sauvegarde : l'ancien binaire ne reconnaît pas le schéma 9 et ne doit pas être relancé sur une base migrée.

Deux définitions changent avec la migration 9. `nb_actions` (API compatible Matomo) ne compte plus les conversions d'objectifs, sauf pour un site mesuré sans bandeau, où elles y restent et où le nombre est à la dizaine. Un ancien événement personnalisé dont le nom commence par `$`, préfixe désormais réservé aux événements système, n'est plus compté ni comme action ni comme événement personnalisé ; le rapport de `migrate verify` en donne le nombre.

En développement, `bin/dev reprise` rejoue ce parcours sur une base d'essai au schéma 8 (`tests/reprise/0008.sql`) et compare les réponses de l'API avant et après.

La migration 10 est légère : elle crée l'état des tâches de fond et rend la table des sels non journalisée. Elle efface au passage les sels en cours, qui ont pu entrer dans une sauvegarde : le jour de la migration, un visiteur anonyme peut être compté deux fois.

La migration 11 est légère aussi : rôles par projet, accès du support, journal d'audit, réglages du journal par organisation, battements des serveurs et compteurs de pertes. Elle modifie quelques tables lues à chaque requête (`projects`, `job_state`, `api_tokens`, `organizations`, `users`, dans cet ordre) : chaque essai attend un verrou cinq secondes au plus, et les requêtes qui lisent la table attendue patientent derrière lui pendant ce temps. Après cinq essais espacés de trois secondes, la migration s'arrête sans rien changer ; relancez-la un peu plus tard, en dehors d'un long rattrapage de la conservation. Les jetons `read` créés avant elle ne lisent plus les personnes ni les enregistrements (voir « Accès, journal d'audit et support »). Avec deux rôles, `synalyse migrate` retire au rôle application le droit de modifier ou d'effacer le journal d'audit (`UPDATE`, `DELETE`, `TRUNCATE`) et vérifie ce retrait à chaque passage. Avec un seul rôle, ce retrait est impossible : le journal reste modifiable par le serveur, une alerte le dit sur la page État et au démarrage.

## Rôles et tâches de fond

`synalyse serve` porte quatre rôles, tous par défaut : `web`, `ingest` et `query` répondent en HTTP, `worker` lance les tâches de fond. Une installation à un seul processus n'a rien à régler. Pour répartir la charge, lancez plusieurs serveurs avec `SYNALYSE_ROLES=web,ingest,query` derrière un répartiteur, sans `SYNALYSE_DATABASE_OWNER_URL`, et un ou deux serveurs avec `SYNALYSE_ROLES=worker` et l'adresse du propriétaire. Un serveur de rôle `worker` seul ne répond qu'à `/healthz`, mais il écoute quand même sur `SYNALYSE_LISTEN` : sur la même machine qu'un serveur HTTP, donnez-lui un autre port. Il refuse de démarrer si la connexion propriétaire ne peut pas créer les partitions. Plusieurs serveurs `worker` peuvent tourner ensemble : l'état des tâches vit dans la table `job_state`, et une tâche n'est jamais lancée deux fois en même temps. Chaque tâche tourne dans sa propre boucle : un long rattrapage de la conservation ne retarde ni la purge du sel ni la création d'un mois. Les enregistrements de session sont effacés par le serveur `worker` : il doit voir le même `SYNALYSE_DATA_DIR` que les serveurs qui les reçoivent, donc tourner sur la même machine qu'eux tant que les enregistrements restent sur disque.

| Tâche | Rythme | Rôle |
|---|---|---|
| `partitions` | chaque heure, et dès qu'un import demande un mois | tient les partitions mensuelles d'`events` et de `sessions`, de « maintenant moins la plus longue conservation des projets » à « maintenant plus deux mois » |
| `salts_purge` | chaque jour à 2 h UTC | efface le sel de l'empreinte de la veille |
| `retention` | chaque heure, projet par projet | archive les journées expirées, purge leur détail, y compris les événements hors visite, puis les personnes inactives |
| `recordings_purge` | chaque heure | efface les enregistrements de session expirés et leurs fichiers, et les fichiers sans ligne depuis un jour |
| `people_purge` | dès une demande, puis un jour plus tard | efface les visites, les actions et les enregistrements des personnes effacées ([docs/personnes.md](docs/personnes.md#effacer)) |
| `cohorts` | dès qu'une cohorte change, puis chaque heure | cherche les personnes de chaque [cohorte](docs/cohortes.md), une à la fois |
| `projects_purge` | chaque heure | efface les sites supprimés, par étapes : enregistrements, visites, personnes, archives, puis le site lui-même. Un site de trois millions d'événements demande une heure environ |
| `audit_purge` | toutes les six heures | applique les durées de garde du journal d'audit et de ses adresses IP, organisation par organisation, et inscrit chaque purge au journal. Elle passe par la connexion propriétaire, seule à pouvoir effacer dans le journal |

Toutes ces tâches dépendent du serveur `worker`. Sans lui, la conservation n'est plus tenue, les mois à venir ne sont pas créés (deux mois plus tard, les événements reçus sont perdus), et les enregistrements expirés comme les données des sites supprimés restent. Sur une installation sans serveur `worker`, planifiez `synalyse jobs run` (cron, minuterie systemd) toutes les heures au moins, avec `SYNALYSE_DATABASE_OWNER_URL` et le même `SYNALYSE_DATA_DIR` que les serveurs. Un lancement efface 50 000 lignes environ d'un site supprimé : pour un gros site, relancez-le chaque minute jusqu'à la fin. Avant d'effacer des enregistrements, la tâche vérifie qu'elle voit leur dossier : sinon elle s'arrête sans rien supprimer. Les fichiers sans ligne ne sont effacés que dans un dossier qui porte la marque de la base (fichier `instance`, posé au premier passage si la base connaît au moins la moitié des fichiers) : un serveur branché sur une autre base n'y efface rien et le signale.

`synalyse jobs run` lance à la main les tâches dues, ou celles qu'on nomme. `--now` les lance même si elles ne sont pas dues. `--now 2026-11-01T00:00:00Z` les fait travailler à cette heure-là, sans déplacer leur calendrier (essais). `--project <id>` vise un projet. La tâche `partitions` demande `SYNALYSE_DATABASE_OWNER_URL`. `retention` et `recordings_purge` suppriment pour de bon : un instant futur avancerait leur échéance. Il est donc refusé, sauf avec `--allow-future`, réservé aux essais. Même ainsi, il ne vaut que pour `partitions`, qui ne retire jamais un mois que l'heure réelle garde, et pour `retention` d'un seul projet (`--project`).

Les partitions ne sont créées et supprimées que par la tâche `partitions`, jamais pendant l'écriture des événements. Elle crée une table séparée, puis la rattache, ce qui ne bloque ni les lectures ni les écritures. Elle supprime un mois par un détachement concurrent, puis supprime la table détachée. Un mois n'est supprimé que vide, c'est-à-dire une fois archivé par la conservation. Une table détachée à la main (pour un export, par exemple) n'est supprimée que vide : sinon elle est gardée, et le compte rendu le signale. Chaque opération attend un verrou 5 secondes au plus. Un passage crée d'abord les mois manquants, puis retire les anciens : si une longue requête occupe la table, seule l'opération bloquée échoue, et la tâche la reprend une minute plus tard. Un import qui vise un mois absent, par exemple une reprise d'historique, reçoit `503` avec `Retry-After: 15`. Le mois est alors demandé à la tâche, qui le crée dans les secondes qui suivent. L'appel se rejoue ensuite tel quel. `synalyse matomo import` attend lui-même la création du mois. Un import reçoit aussi `503`, avec `Retry-After: 5`, quand un autre import du même projet s'écrit ou que la conservation archive une journée de ce projet : il n'attend jamais à la place des événements en direct.

L'import par l'API est rejouable à partir de cette version. Chaque événement reçoit un identifiant déterministe, calculé à partir du visiteur, de l'utilisateur, de l'instant, du nom et de l'adresse, ou fourni par le champ `uuid`. Le fuseau du site n'y entre pas. Le mode sans bandeau non plus, sauf pour un événement qui porte `user` : ce mode l'ignore, et le rejouer après un changement de mode le compterait deux fois. Un événement déjà présent n'est pas réécrit : la réponse le compte dans `duplicates`, à côté d'`accepted` et de `rejected`. Une journée déjà archivée reste fermée aux imports ; après un changement de fuseau, un événement qui passe dans la journée voisine, encore ouverte, y serait compté une seconde fois. Les événements importés par l'API avant la migration 9 n'ont pas cet identifiant : rejouer un tel import sur des journées encore détaillées les écrirait une seconde fois. `synalyse matomo import`, lui, reconnaît toujours les visites déjà importées.

**Sauvegardes.** Le sel de l'empreinte des visiteurs anonymes vit dans une table non journalisée (`UNLOGGED`). Il n'entre ni dans le journal, ni dans les réplicas, ni dans une sauvegarde physique ; une copie du disque, elle, emporterait celui du jour. Pour une sauvegarde logique, passez `--no-unlogged-table-data` à `pg_dump`, comme le fait `bin/backup` (voir « Sauvegarde et restauration »). Le sel de la veille est effacé à 2 h UTC par le serveur `worker`, et au plus tard au premier événement que reçoit chaque serveur après 2 h UTC. Après cela, une empreinte ne permet plus de retrouver l'adresse IP. Après un arrêt brutal de PostgreSQL, la table est vidée : un nouveau sel est tiré, et les visiteurs anonymes de ce jour-là sont comptés deux fois au plus.

## Accès, journal d'audit et support

Chaque route de l'API passe par un point d'autorisation unique, qui décide d'après le rôle de l'appelant et la permission demandée ; un test vérifie qu'aucune route n'y échappe. Les rôles d'une organisation sont, du plus puissant au moins puissant, propriétaire, administrateur, membre et lecteur. Un membre ou un lecteur peut recevoir sur un projet un autre rôle que celui de l'organisation (`PUT /api/v1/projects/<id>/members/<utilisateur>` avec `{"role":"viewer"}`, ou `none` pour lui fermer le projet ; `null` rend le rôle de l'organisation). Les propriétaires et administrateurs de l'organisation gardent le leur sur tous ses projets. Un projet fermé ou inconnu répond `404`, un droit manquant sur un projet visible `403`.

Un jeton d'API (section **Jetons d'API** des réglages du projet, ou `POST /api/v1/projects/<id>/tokens`) vaut pour un seul projet et une seule portée : `read` lit les analyses, `read_personal` y ajoute les personnes et les enregistrements de session, `ingest` importe des événements, `admin` règle le projet et ses jetons. Les jetons `read` créés avant la migration 11 n'ouvrent plus les personnes ni les enregistrements : créez un jeton `read_personal` pour une intégration qui en a besoin, puis révoquez l'ancien. La liste des jetons montre qui a créé chacun. Un jeton n'a pas de terme et survit à la rétrogradation de son auteur : à la baisse d'un rôle, revoyez les jetons qu'il a créés.

Un jeton d'organisation ouvre, dans sa portée, tous les projets de l'organisation, présents et à venir : c'est celui d'un tableau de bord interne qui suit tous vos sites. Un propriétaire ou un administrateur le crée dans l'interface (section **Journal**, « Jetons pour tous les sites ») ; sur le serveur, `synalyse admin token --org <numéro> --name <nom>` n'écrit que sa valeur, à diriger vers le fichier de secret de l'outil. De l'organisation elle-même, il ne voit que le nom et les projets (rien avec la portée `ingest`) et, avec la portée `admin`, il en ajoute : ni les réglages, ni le journal, ni les autres jetons d'organisation ne lui sont ouverts.

Le journal d'audit de l'organisation se lit dans l'interface (section **Journal**, réservée à ses propriétaires et administrateurs) ou par `GET /api/v1/orgs/<id>/audit` (pages de 50 entrées, `cursor` avec la valeur `next_cursor` de la page précédente pour la suivante, `action=auth.` pour filtrer). Il note l'auteur, l'action, sa cible, l'avant et l'après d'une modification (jamais un secret ni un jeton), l'identifiant de la requête et l'heure : connexions réussies, refusées ou bloquées, déconnexions, jetons créés ou révoqués, sites, objectifs, entonnoirs et enregistrements créés, modifiés ou supprimés, rôles, réglages, accès du support et chacune de ses consultations. Chaque entrée s'écrit dans la transaction de la modification qu'elle décrit. Avec deux rôles de base, le rôle application ne peut ni la modifier ni l'effacer ; avec un seul, il le peut (voir « Base de données et migrations »). Une connexion refusée n'a pas d'auteur : l'entrée nomme le compte visé, sans le présenter comme l'auteur. Huit échecs en quinze minutes sur une même adresse électronique, ou trente refus sur des comptes inconnus depuis une même adresse IP, bloquent les essais suivants sur tous les serveurs (table `login_attempts`, où l'une et l'autre ne figurent que sous une empreinte salée du jour). L'adresse IP de l'utilisateur n'est notée que pour les connexions, les refus et les déconnexions : complète, tronquée au réseau (/24, /48) ou pas du tout, gardée de 1 à 183 jours (183 par défaut). Le journal se garde de 365 à 3 650 jours (365 par défaut). Ces gardes se règlent par organisation (`PATCH /api/v1/orgs/<id>`) ; la purge les borne de nouveau de son côté. Passer à « aucune adresse » efface aussi, au passage suivant de la purge, les adresses déjà notées. Celle d'un visiteur de vos sites n'est jamais enregistrée.

Les entrées sans organisation ne se lisent qu'en base : connexions refusées d'un compte inconnu, comptes du support, commandes d'administration. Elles se gardent 365 jours, leurs adresses 183. Pour les lire, par le rôle propriétaire :

```sql
SELECT at, action, actor_type, actor_label, target_type, target_id, host(ip) AS ip, after
  FROM audit_log WHERE org_id IS NULL ORDER BY at DESC LIMIT 100;
```

Un compte du support (`synalyse admin create --support`, ou `synalyse admin support --email … [--off]` pour un compte existant) n'a aucun droit sur une organisation dont il n'est pas membre. Un administrateur de l'organisation ouvre un accès dans **Journal → Accès du support** : un site ou tous, pour une durée d'une heure à trente jours, en lecture seule par défaut, avec ou sans les personnes et les enregistrements. Il peut le fermer avant son terme. L'accès vaut pour tous les comptes du support de l'instance, pas pour une personne : réservez ces comptes à l'équipe de l'exploitant. Faire d'un compte existant un compte du support lui ouvre tous les accès en cours, en plus de ses rôles ; aucune organisation ne voit ce changement, inscrit au seul journal de l'instance. La case « modifications » permet de créer et modifier les objectifs et les entonnoirs, jamais les réglages d'un site. Le support ne touche jamais aux jetons, aux rôles, au journal ni à l'accès lui-même, et chaque page qu'il consulte est inscrite au journal de l'organisation, avec le numéro de l'accès. Une même page d'analyses rechargée n'est inscrite qu'une fois par dix minutes ; les personnes, les enregistrements, les modifications et les refus le sont à chaque fois, comme les essais d'un compte du support sur une organisation qui ne lui a ouvert aucun accès.

## API

L'API JSON de l'interface et des intégrations est servie sous `/api/v1/` ; l'ancien préfixe `/api/` sans version répond `410 Gone`. Sa description OpenAPI 3.1, générée depuis le code, est servie sans authentification à `GET /api/v1/openapi.json` et versionnée dans [docs/openapi.json](docs/openapi.json). Les règles (authentification par session ou jeton et portées, forme des erreurs et codes stables, pagination par curseur, compatibilité et dépréciation) sont dans [docs/api.md](docs/api.md). Les jetons d'API se créent dans la section **Jetons d'API** des réglages du projet, qui renvoie à cette description.

## Santé du service

- **Identifiant de requête** : chaque réponse porte `x-request-id`, repris de la requête s'il vient d'un mandataire de confiance (`SYNALYSE_TRUSTED_PROXIES`) et bien formé, tiré sinon. Il figure dans les journaux du serveur et dans le journal d'audit. nginx et Caddy transmettent par défaut l'en-tête du client, qui choisirait alors l'identifiant de ses requêtes : faites-le écrire par le mandataire, `proxy_set_header X-Request-Id $request_id;` pour nginx, `header_up X-Request-Id {http.request.uuid}` dans le bloc `reverse_proxy` de Caddy.
- **Journaux** : `SYNALYSE_LOG_FORMAT=json` écrit une ligne JSON par événement, avec l'identifiant de la requête en cours. Ni adresse IP de visiteur ni donnée personnelle n'y entrent.
- **Sondes** : `synalyse healthcheck` demande `/readyz` au serveur de `SYNALYSE_LISTEN` sur la même machine et sort en erreur sans `200` : c'est la sonde de santé de l'image (`HEALTHCHECK`), qui n'a pas curl. `/healthz` répond `200` quand le processus vit et que la base répond à un `SELECT 1`. `/readyz` répond `200` quand la base répond, que le schéma est à jour et que la partition du mois en cours existe, `503` sinon ; la partition du mois suivant absente n'est qu'un avertissement, la tâche `partitions` a jusqu'à la fin du mois pour la créer. Son résultat est gardé deux secondes et calculé une fois à la fois : une rafale de sondes ne coûte qu'une lecture de la base. Sur l'écoute publique, `/readyz` ne rend que `{"ready": …}`, et une sonde qui arrive pendant un calcul reçoit le dernier résultat sans attendre ; le détail des problèmes et des avertissements est sur l'écoute interne.
- **Mémoire de la collecte** : chaque envoi (`/i`, `/matomo.php`, `/index.php`, `/r`, import de l'API) réserve son corps dans un budget commun **au fil de la lecture** : un envoi lent ne tient que ce qu'il a déjà envoyé. 24 Mio par défaut, et au moins (`SYNALYSE_INGEST_BUDGET_BYTES`), dont 8 Mio pour décompresser un morceau d'enregistrement à la fois ; les morceaux d'enregistrement et l'import en laissent toujours 4 Mio aux envois des traceurs. `/r` vérifie la clé du site et l'activation des enregistrements avant de rien réserver. Budget plein, l'envoi reçoit `503` avec `Retry-After: 5`, après la lecture à vide du reste de son corps, pour que la réponse arrive ; c.js et Matomo ne rejouent pas, ces refus sont comptés (`saturated`) et lèvent une alerte. Un corps au-delà du plafond de sa route (64 Kio pour les envois publics et l'API, 2 Mio pour un morceau d'enregistrement, 8 Mio pour l'import) reçoit `413` après avoir été lu à vide, sauf s'il annonce plus de 8 Mio (16 Mio pour l'import) : rien n'en est lu. Un corps trop lent reçoit `408`. Les en-têtes d'une requête doivent arriver en dix secondes, attente entre deux requêtes d'une connexion comprise, et tenir en 32 Kio (nginx n'en transmet pas plus par défaut) ; `SYNALYSE_MAX_CONNECTIONS` connexions sont servies à la fois (1 024 par défaut), les suivantes attendent. Chacune tient jusqu'à 96 Kio hors du budget : ses en-têtes, et le corps d'une requête de l'API, lu avant l'authentification. Une réponse que le client cesse de lire ferme sa connexion après 30 secondes sans progrès. Un refus de JSON ne recopie pas plus de 200 caractères du message de l'analyseur. Les événements attendent leur écriture dans une file bornée en octets, 16 Mio par défaut (`SYNALYSE_INGEST_QUEUE_BYTES`) : pleine, l'envoi est perdu, compté (`queue_full`) et reçoit `503`. Un événement y compte pour la mémoire qu'il tient vraiment, allocations comprises : une propriété courte coûte près de 180 octets, pas la longueur de son texte. Un import réserve de même, au fil de sa construction, son corps et ses événements ensemble. Un événement que la base refuserait malgré la normalisation est isolé et écarté seul, compté (`data_error`) : le reste de son lot est écrit.
- **Mandataire** : derrière nginx ou Caddy, réglez `SYNALYSE_TRUSTED_PROXIES` au nombre de mandataires, et faites écrire l'adresse du visiteur par le mandataire : `proxy_set_header X-Forwarded-For $remote_addr;` pour nginx (`$proxy_add_x_forwarded_for` garderait l'en-tête envoyé par le client, qui choisirait alors son adresse) ; Caddy remplace déjà l'en-tête d'un client qu'il ne tient pas pour mandataire. Une requête qui arrive sans cet en-tête alors qu'un mandataire est déclaré est signalée une fois dans le journal. Oublié, toutes les requêtes portent l'adresse du mandataire : les visiteurs anonymes d'un même navigateur se confondent, et le limiteur de connexions est commun à tout le monde (cinquante échecs bloquent l'interface pour tous pendant un quart d'heure). Le serveur le signale une fois dans son journal quand une requête relayée arrive sans ce réglage.
- **Métriques** : `SYNALYSE_METRICS_LISTEN=127.0.0.1:9292` sert `/metrics` au format Prometheus sur une écoute interne, à part de l'écoute publique (avec `/readyz` et `/healthz`), avec les mêmes bornes et 16 connexions à la fois. Aucune étiquette par projet ni par visiteur : file d'écriture et budget d'admission en octets, octets en transit, événements écrits, perdus (`synalyse_ingest_lost_total`, par cause) et refusés (`synalyse_ingest_rejected_total`, par motif), transactions du rédacteur et leur durée par file (`synalyse_ingest_writes_total`, `synalyse_ingest_write_seconds_total` : le débit d'écriture propre au rédacteur), nouveaux essais après une erreur passagère, réponses HTTP par classe, état des tâches de fond, sites en retard de conservation, partitions, taille de la base, dernière sauvegarde, place sur le disque des données et alertes.
- **Page État et `synalyse status`** : la section **État** de l'interface, réservée aux administrateurs, et la commande `synalyse status` (`--json` pour une machine) montrent les serveurs et leur dernier signal, la file d'écriture, les pertes des dernières 24 heures et des 7 derniers jours et les refus (comptés en base, serveurs arrêtés compris), l'âge du dernier succès et de la dernière erreur de chaque tâche, les sites en retard ou en erreur de conservation (tous sur demande : `?retention=all`), les partitions, la dernière sauvegarde, la place libre du dossier de données de chaque serveur et la taille de la base, avec les alertes qui en découlent. Sur une instance qui porte plusieurs organisations, la page d'une organisation est réduite : ses seuls sites, des serveurs anonymes, ni refus, ni chemins, ni taille de la base, ni détail des erreurs de l'instance ; `synalyse status` reste la vue complète de l'exploitant. La commande sort en erreur si une alerte de niveau erreur est levée. Chaque serveur journalise aussi l'apparition et la fin d'une alerte.
- **Dernière sauvegarde** : `bin/backup` écrit l'heure de chaque sauvegarde réussie dans `last-backup`, à la racine de `SYNALYSE_DATA_DIR`. Avec un autre outil, écrivez-la vous-même après chaque sauvegarde réussie (`date -u +%FT%TZ > $SYNALYSE_DATA_DIR/last-backup`, ou simplement `touch`). Une alerte se lève quand elle date de plus de 48 heures.

## Secrets et connexion chiffrée à PostgreSQL

Aucune variable obligatoire n'a besoin de porter un secret en clair. `SYNALYSE_DATABASE_URL`, `SYNALYSE_DATABASE_OWNER_URL` et `SYNALYSE_ADMIN_PASSWORD` peuvent être remplacées par `SYNALYSE_DATABASE_URL_FILE`, `SYNALYSE_DATABASE_OWNER_URL_FILE` et `SYNALYSE_ADMIN_PASSWORD_FILE`, qui nomment un fichier (secret Docker ou systemd, par exemple) ; un saut de ligne final est ignoré. Donner une variable et son pendant `_FILE` à la fois est refusé, et les messages d'erreur ne montrent jamais le contenu.

La connexion à PostgreSQL se chiffre avec rustls, selon le `sslmode` de l'adresse, comme pour libpq :

| `sslmode` | Comportement |
|---|---|
| `disable` | jamais de TLS |
| `prefer` (défaut) | TLS si le serveur le propose, certificat non vérifié |
| `require` | TLS obligatoire, certificat non vérifié : chiffrement seul, jamais de repli en clair |
| `verify-full` | TLS obligatoire, certificat vérifié contre l'autorité de `SYNALYSE_DATABASE_CA_FILE` (ou `sslrootcert=` dans l'adresse) et nom du serveur vérifié |

`verify-ca` est refusé : `verify-full` vérifie aussi le nom du serveur. Hors d'un réseau privé, utilisez `verify-full`. `sslrootcert=system` est refusé aussi : nommez le fichier des autorités du système (`/etc/ssl/certs/ca-certificates.crt` sur Debian). La liaison de canal (`channel_binding`) n'est pas prise en charge.

Un socket Unix (`host=/run/postgresql`) ne passe jamais par TLS, comme avec libpq : la connexion locale est en clair, et `require` ou `verify-full` n'y changent rien (un avertissement le dit au démarrage). Une adresse donnée par `hostaddr` seul, sans `host`, n'a pas de nom à vérifier : `prefer` s'y connecte en clair, `require` et `verify-full` sont refusés ; ajoutez `host=` avec le nom du certificat.

## Sauvegarde et restauration

`bin/backup <dossier>` sauvegarde la base (`pg_dump`, sans le sel du jour des visiteurs) puis le dossier de données, avec leurs empreintes, et note l'heure dans `last-backup`. `bin/restore <sauvegarde>` les restaure dans une base neuve et un dossier vide ; `synalyse migrate` puis `synalyse migrate verify` terminent la remise en service. Les deux scripts, en sh POSIX, lisent la connexion comme le serveur (`*_FILE` compris) et ne mettent jamais le mot de passe sur une ligne de commande. Lancez-les sous le compte du serveur (uid 10001 dans l'image) ou root. Au palier S, avec une sauvegarde quotidienne, la perte maximale est de 24 heures et la remise en service visée sous une heure pour une base de quelques gigaoctets ; sur la base de développement (200 000 événements, 300 Mo d'enregistrements), la sauvegarde prend 3 secondes et la restauration 5. Procédure, fréquence, ce qui n'est pas sauvegardé et mesures : [docs/sauvegarde.md](docs/sauvegarde.md). La CI rejoue la chaîne à chaque modification (tâche « restauration »).

## Sécurité et chaîne de fabrication

Une vulnérabilité se signale en privé, par le bouton **Report a vulnerability** de l'onglet Security du dépôt : voir [SECURITY.md](SECURITY.md), qui donne aussi les versions suivies et les délais visés. Une instance publie `/.well-known/security.txt` quand son exploitant donne un contact dans `SYNALYSE_SECURITY_CONTACT`.

La CI vérifie les dépendances avec `cargo deny` ([deny.toml](deny.toml) : licences compatibles avec l'AGPL, avis RustSec, crates.io pour seule source), à chaque changement et chaque lundi, et publie à chaque exécution leur nomenclature CycloneDX en artefact. Ses actions sont épinglées par empreinte de commit, les images par empreinte ; Dependabot propose les mises à jour chaque semaine. Une étiquette `vX.Y.Z` posée sur un commit de `main` dont la CI est passée publie l'image sur ghcr.io, après approbation dans l'environnement GitHub `publication`, avec une attestation de provenance et sa nomenclature attestée, vérifiables par `gh attestation verify oci://ghcr.io/<dépôt>:<version> --repo <dépôt>`. L'image est attestée, pas signée par une clé de Synalto. Sa nomenclature ne couvre que les crates Rust, pas les paquets Debian de l'image de base.

## Mesurer sans bandeau

Un nouveau site est mesuré sans bandeau de consentement : pages, sites de provenance, appareils, actions et objectifs, sans identifiant, sans campagne et sans croisement. Le réglage se change dans l'interface (**Mesure sans bandeau**) ou par `PATCH /api/v1/projects/<id>` avec `{"exempt_mode": false}` ; les campagnes, les filtres, les utilisateurs, la rétention et les enregistrements s'ouvrent alors, et le consentement des visiteurs devient nécessaire.

[Mesurer sans bandeau](docs/sans-bandeau.md) dit ce que votre site doit faire (informer, permettre le refus), ce qui est gardé et montré, et reprend un à un les critères de l'outil d'auto-évaluation de la CNIL. Synalyse n'a été ni évalué ni validé par la CNIL.

Le refus tient en une ligne sur votre page de confidentialité, `<script src="https://votre-synalyse.exemple/refus.js"></script>`, qui affiche une case. Quel que soit le mode du site, un visiteur qui l'a cochée n'est plus compté, ni celui dont le navigateur envoie « Ne pas me pister » (DNT) ou Global Privacy Control.

Pour mesurer le site d'un client, [un modèle de contrat de sous-traitance](docs/sous-traitance.md) est prêt à remplir.

## Pays, région et ville

Une base de localisation, que vous installez sur votre serveur, donne le lieu des visites d'un site mesuré avec bandeau : une carte du monde, des filtres et des répartitions par pays, région ou ville. L'adresse IP n'est ni gardée ni envoyée à personne. [Pays, région et ville des visites](docs/localisation.md) dit laquelle prendre, comment l'installer en une ligne et ce que valent ces lieux.

## Reprendre un site Matomo

Dans les réglages du projet, ouvrez **Compatibilité Matomo**, puis renseignez l’identifiant numérique Matomo et les domaines autorisés. Cette opération demande un droit d’administration du projet. L’API accepte aussi `PATCH /api/v1/projects/<id>` avec `{"matomo_site_id": 3}`. Utilisez `null` pour retirer l’association.

Le pont accepte `GET` et `POST` de formulaire sur `/matomo.php`. Le script `/matomo.js` traite la file `_paq` des traceurs existants. Il mesure les pages, événements, liens sortants, téléchargements et objectifs explicites, sans identifiant persistant. L’URL `index.php?module=CoreAdminHome&action=optOutJS` affiche la case de refus de Synalyse à la place de celle de Matomo. Un refus déjà donné reste valable si son cookie est sur le domaine du site (`mtm_consent_removed`, `matomo_ignore`) ; un refus que Matomo gardait sur sa propre adresse est à redonner. Les commandes `optUserOut`, `forgetUserOptOut`, `isUserOptedOut`, `requireConsent`, `hasRememberedConsent`, `setConsentGiven`, `rememberConsentGiven` et `forgetConsentGiven` gardent leur effet, à une différence près. Des bandeaux redisent à chaque page que le visiteur a donné son accord (`setConsentGiven`, `rememberConsentGiven`) : cela lève le refus que le site a noté lui-même par `forgetConsentGiven`, jamais celui du visiteur, donné par la case ou par `optUserOut`. Celui-là se retire par la case ou par `forgetUserOptOut`.

Les intégrations existantes peuvent lire les visites, les pages, les sources, les appareils et les événements avec l’API de rapports compatible. Pour un site mesuré sans bandeau, les listes y sont arrondies à la dizaine, celle des sources est vide, et le jeton ne se donne pas à un service extérieur : ce serait rapprocher les visites d'autres données. Envoyez un formulaire `POST /index.php` avec `module=API`, `format=JSON` et `token_auth` dans le corps. Le jeton de lecture n’a accès qu’au site Matomo associé à son projet. Si le formulaire de l’intégration exige un jeton alphanumérique, créez-le dans la section **Jetons d'API** des réglages du projet (case « compatible Matomo »), ou avec `POST /api/v1/projects/<id>/tokens` et `{"name":"Rapports Matomo","scope":"read","matomo_compatible":true}`.

Pour importer des visites closes, exécutez `bin/export-matomo.sql` sur une copie de la base MariaDB de Matomo. Le fichier attend le préfixe `matomo_` et les variables `@site_id`, `@from` et `@to`. Les dates sont en UTC et portent sur la fin de la visite, avec `@from` incluse et `@to` exclue.

```bash
{
  printf '%s\n' "SET @site_id = 3, @from = '2026-01-01', @to = '2026-02-01';"
  cat bin/export-matomo.sql
} | mariadb --batch --raw --skip-column-names matomo > visites.ndjson

synalyse matomo import 12 < visites.ndjson  # 12 est l’identifiant du projet Synalyse
```

En développement, utilisez `bin/dev cli matomo import 12` à la place. Chaque visite est importée avec ses dates et ses actions dans une transaction. Une relance ignore les visites déjà importées. Un site mesuré sans bandeau ne reprend ni les campagnes, ni les pays, ni les titres, ni les propriétés des actions : la commande le rappelle avant d’écrire, et pour les garder il faut quitter ce mode d’abord. Les rapports historiques agrégés pour lesquels Matomo a déjà supprimé les visites brutes restent dans Matomo. L’export contient les identifiants historiques de visiteurs et les URL avant nettoyage. Conservez-le au même niveau d’accès que la sauvegarde MariaDB.

Dans **Objectifs**, choisissez une page exacte, un préfixe de chemin, un nom d’événement ou un identifiant d’objectif Matomo. Le rapport montre les déclenchements, les visites converties et le taux de conversion par objectif, pour la période et les filtres sélectionnés.

### Comparer les deux collectes

Associez le même identifiant de site et le même fuseau horaire sur les deux services. Une fois la collecte parallèle active, choisissez des jours complets reçus par les deux services. Renseignez `MATOMO_URL`, `MATOMO_TOKEN`, `SYNALYSE_URL` et `SYNALYSE_TOKEN` dans l’environnement (un jeton de lecture compatible Matomo pour Synalyse), puis lancez :

```bash
node bin/compare-matomo.mjs 3 2026-11-01 2026-11-21 --sans 2026-11-11
```

Les bornes sont incluses. Le rapport compare les visites, les visiteurs uniques (somme des uniques de chaque jour), les pages vues et les actions, en total et par jour, puis les visites par source, les dix premières pages de chaque côté par chemin sans paramètres, et les événements suivis. `--sans` écarte des jours de tous les totaux, séparés par des virgules. `--json` écrit à la place les totaux seuls, sans chemin de page ni nom d’événement : de quoi les archiver. Si le site est mesuré sans bandeau dans Synalyse, seuls les totaux se comparent : ses listes sont arrondies à la dizaine et ses sources ne sont pas données. Ses actions sont à la dizaine et comprennent les conversions d'objectifs, que Matomo compte à part. Les jetons sont envoyés uniquement dans le corps des requêtes de rapports.

## Exclure ses propres visites

Dans les réglages du projet, **Adresses exclues** liste les adresses IP et les réseaux dont les envois ne comptent pas : postes de l’équipe, contrôles de disponibilité. L’API accepte `PATCH /api/v1/projects/<id>` avec `{"excluded_ips": ["203.0.113.7", "2001:db8:1:2::/64"]}` ; la liste envoyée remplace la précédente, 50 entrées au plus. En IPv6, donnez le réseau de la box (`/64`), car la fin de l’adresse change souvent.

Un envoi exclu reçoit la même réponse qu’un envoi compté, sur `/i` comme sur `/matomo.php`, et aucun enregistrement de session n’est pris. L’adresse d’un visiteur est comparée en mémoire, sans être gardée ni journalisée. La liste n’est montrée qu’à qui administre le projet ; le journal d’audit note seulement le nombre d’adresses. L’import d’événements datés n’est pas concerné.

## Conservation des données d’audience

Les visites détaillées sont conservées 395 jours par défaut. Un administrateur peut modifier le délai dans **Réglages → Conservation des données d’audience**, entre 1 et 800 jours (760 au plus pour un site mesuré sans bandeau). La tâche `retention` agrège les journées arrivées à échéance, puis supprime leurs visites et événements bruts dans la même transaction, événements hors visite compris. Elle conserve les totaux et les répartitions par jour, et supprime les profils restés inactifs au-delà du délai. Pour un site mesuré sans bandeau, un jour de moins de cinq visiteurs ne garde que ses totaux, et ni canal ni campagne ne s'archivent. La commande `synalyse audience archive`, équivalente à `synalyse jobs run --now retention`, déclenche un passage immédiat. Un passage traite au plus 7 journées ou 50 000 lignes supprimées par projet (une journée n'est jamais coupée) : le reste attend le passage suivant, une minute plus tard. Le serveur de rôle `worker` effectue aussi ce passage chaque heure. Une journée n'est archivée qu'une fois toutes ses visites terminées. Après un changement de fuseau du projet, une journée déjà archivée peut recevoir un complément : ses totaux s'ajoutent, et le nombre de visiteurs uniques de cette journée devient une estimation haute.

Les archives alimentent les rapports d’audience non filtrés et les rapports compatibles Matomo. Les visiteurs uniques sur plusieurs jours sont estimés dès que des archives doivent être combinées. Le détail horaire, les filtres et les analyses de parcours, d’objectifs et de rétention utilisent les visites détaillées encore disponibles. Un jour archivé ne peut plus recevoir d’import détaillé. Si l’historique à reprendre est plus ancien que la durée choisie, prolongez cette durée avant de lancer l’import complet.

**Supprimer un site** : **Réglages → Supprimer ce site**, ou `DELETE /api/v1/projects/<id>`, pour un propriétaire de l’organisation seulement, jamais avec un jeton. Synalyse cesse aussitôt de le mesurer, puis la tâche `projects_purge` efface toutes ses données, sans retour possible. Les sauvegardes déjà faites les gardent jusqu’à leur propre suppression. Le journal d’audit garde la demande et la fin de l’effacement ; si l’organisation n’a plus de site, il se lit par `GET /api/v1/orgs/<id>/audit`.

## Utilisateurs et rétention

Par défaut un visiteur est anonyme : son empreinte change chaque nuit à minuit, heure universelle, ou à la fin de la visite en cours, et il n'est plus reconnu ensuite. Une fois la **mesure sans bandeau** arrêtée dans les réglages du site, deux appels changent cela :

```js
synalyse('identify', '42', { offre: 'pro' }); // utilisateur connecté de votre application, avec ses propriétés
synalyse('consent', true);                     // visiteur d'un site public qui a donné son accord
```

La visite déjà commencée lui est rattachée, et un visiteur qui avait donné son accord garde son passé en se connectant. Il apparaît alors dans la section Utilisateurs (ses visites, son fil de pages vues et d'actions), où sa fiche se corrige, se réunit à une autre, s'exporte et s'efface : voir [Personnes](docs/personnes.md). Des [cohortes](docs/cohortes.md) réunissent ces visiteurs d'après ce qu'ils font, pour les suivre dans une analyse, et des [groupes](docs/groupes.md) comptent leurs entreprises au lieu d'eux. Il compte aussi dans le tableau de rétention, qui montre quelle part des nouveaux visiteurs revient, jour après jour, semaine après semaine ou mois après mois.

## Enregistrements de session

Coupés par défaut, ils s'activent site par site dans l'interface, une fois la **mesure sans bandeau** arrêtée. Un visiteur n'est enregistré qu'après son accord, que votre site transmet :

```js
synalyse('consent', true);        // après acceptation dans votre bandeau
synalyse('identify', 'client-42'); // ou pour un utilisateur connecté de votre application
synalyse('consent', false);       // retrait : l'enregistrement s'arrête
```

L'enregistreur n'est téléchargé que par ces visiteurs. Ce qui est saisi dans un champ ne quitte jamais le navigateur ; `data-synalyse-mask` masque le texte d'une zone et `data-synalyse-block` la retire de l'enregistrement. La durée de conservation, la part des visites enregistrées et le plafond de stockage se règlent par site.

## Licence

AGPL v3 ou ultérieure. Voir [LICENSE](LICENSE). Si vous hébergez une version modifiée comme service, vous devez en publier les modifications.

Synalyse est un produit de [Synalto](https://synalto.eu), sans lien avec Matomo, InnoCraft ni PostHog.
