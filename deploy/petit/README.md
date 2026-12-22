# Palier S : une petite machine

Un serveur Synalyse et son PostgreSQL dans 300 Mio de mémoire en tout, sans swap. Ce dossier convient à un site ou à quelques sites de taille moyenne : **jusqu'à environ 1 million d'événements par mois et par projet**. À ce volume, les écrans de 30 jours qui lisent le détail des événements prennent de 2,6 à 3,9 s (pages, événements, parcours), et l'entonnoir 6 s. Ce mois ne tient déjà plus en mémoire : chaque écran le relit sur le disque, et sa durée croît d'environ 4 à 7 s par million d'événements. La mémoire, elle, tient encore à 3 millions par mois. Mesures : « À volume », plus bas.

| Conteneur | Plafond | Pointe mesurée | Dont |
|---|---|---|---|
| PostgreSQL 17 | 176 Mio | 132 Mio | 72 Mio de mémoire partagée, 60 Mio des processus |
| Synalyse | 124 Mio | 50 Mio | 23 Mio au repos |
| **Ensemble** | **300 Mio** | **170 Mio** | au même instant |

| Phase | PostgreSQL | Synalyse |
|---|---|---|
| Démarrage, cache de PostgreSQL rempli | 83 Mio | 2 Mio |
| Suite d'intégration | 101 Mio | 29 Mio |
| Tests en série, phase « bornes » comprise | 110 Mio | 50 Mio |
| Banc de référence | 114 Mio | 41 Mio |
| Tâches de fond, VACUUM | 108 Mio | 40 Mio |
| ANALYZE | 132 Mio | 38 Mio |
| Sauvegarde | 109 Mio | 38 Mio |

Ces pointes viennent de la tâche « petit » de l'intégration continue (voir « Vérifier »), le 19 décembre 2026 : image de release, PostgreSQL 17, plafonds de ce dossier. Sur la machine de développement, le même serveur a donné 124, 45 et 159 Mio : d'un passage à l'autre, la pointe varie de quelques mégaoctets. Les pointes comptent la mémoire anonyme, la mémoire partagée et le swap ; le cache de pages, que le noyau reprend à la demande, n'y est pas. Le cache de PostgreSQL est rempli avant la charge : sa mémoire partagée compte entière, comme sur un serveur qui tourne depuis longtemps. La base de ces mesures reste petite (environ 70 Mo) ; dans une base de 3 millions d'événements, les pointes restent sous les seuils (« À volume »). PostgreSQL 19 réserve 5 Mio de mémoire partagée de plus (81 Mio).

## Installer

Prérequis : Docker avec le greffon Compose, et un mandataire https (nginx ou Caddy) sur la même machine.

1. Copier ce dossier sur la machine, avec `bin/backup`, `bin/restore` et `bin/synalyse-db.sh` du dépôt dans un dossier `outils` à côté (`SYNALYSE_OUTILS=./outils`), ou cloner le dépôt et travailler dans `deploy/petit`. Puis écrire les secrets, une fois :

   ```sh
   ./secrets.sh
   ```

   Le script tire trois mots de passe (superutilisateur de PostgreSQL, rôle propriétaire, rôle application) et écrit les adresses de la base qu'en tire Synalyse, dans `./secrets`. Ce dossier est fermé aux autres comptes de la machine. Ses fichiers restent lisibles dans les conteneurs : hors Swarm, Docker Compose monte les secrets tels quels, et les conteneurs ne tournent pas sous votre compte.

2. Vérifier l'image d'une version publiée, puis l'épingler par son empreinte :

   ```sh
   gh attestation verify oci://ghcr.io/<dépôt>:<version> --repo <dépôt>
   docker buildx imagetools inspect ghcr.io/<dépôt>:<version>   # ligne Digest
   ```

   L'attestation prouve que l'image a été construite par la CI du dépôt, à partir du commit étiqueté. Épinglée (`ghcr.io/<dépôt>:<version>@sha256:…`), elle ne peut plus changer sous le même nom.

3. Démarrer, avec cette image et l'adresse publique du service :

   ```sh
   SYNALYSE_IMAGE=ghcr.io/<dépôt>:<version>@sha256:<empreinte> SYNALYSE_BASE_URL=https://stats.exemple.fr docker compose up -d
   ```

   Ces variables peuvent aussi aller dans un fichier `.env` à côté de `compose.yml`. Au premier démarrage, PostgreSQL crée la base et les deux rôles (`initdb/10-roles.sh`). Le service `migrate` applique ensuite les migrations, puis le serveur démarre.

4. Créer le premier compte :

   ```sh
   docker compose exec synalyse synalyse admin create --email vous@exemple.fr --org "Mon organisation"
   ```

5. Publier `http://127.0.0.1:8292` en https par le mandataire. `SYNALYSE_TRUSTED_PROXIES` vaut 1 par défaut, pour un mandataire sur la machine. Le mandataire doit écrire lui-même l'adresse du visiteur : avec nginx, `proxy_set_header X-Forwarded-For $remote_addr;` (pas `$proxy_add_x_forwarded_for`, qui garderait l'en-tête envoyé par le client : il choisirait alors son adresse, et avec elle son empreinte de visiteur et son compteur d'essais de connexion). Caddy remplace déjà l'en-tête d'un client qu'il ne tient pas pour mandataire.

Autres variables : `SYNALYSE_PORT` (8292), `SYNALYSE_SECURITY_CONTACT`. Le reste de la configuration est décrit dans le README du dépôt.

## Ce qui est réglé, et pourquoi

**PostgreSQL** (`postgresql.conf`, qui remplace celui du dossier de données) :
- 64 Mio de cache des pages ;
- 4 Mio de mémoire par tri ou hachage, sans parallélisme ni JIT ;
- un seul processus de nettoyage ;
- 30 connexions ;
- 256 verrous par transaction ;
- un échantillon de 15 000 lignes pour ANALYZE (`default_statistics_target = 50`) ;
- le journal d'écriture compressé en lz4 (`wal_compression`), 256 Mio au plus entre deux points de reprise.

Le rédacteur de Synalyse prend un verrou consultatif par visiteur et par personne d'un lot, dans une table commune à tout le serveur : jusqu'à 2 000 pour un lot reçu en direct, 10 000 pour une tranche d'import de 5 000 événements. Avec 30 connexions, une transaction peut en prendre 5 600 avec la valeur par défaut, et 20 300 avec 256, pour 3,7 Mio de mémoire partagée de plus. Le serveur règle ses tranches d'import sur ce réglage : 1 280 événements avec la valeur par défaut, 5 000 ici. Une tranche coûte environ 45 ms fixes, quelle que soit sa taille : des tranches de 5 000 importent deux fois plus vite que des tranches de 1 000.

ANALYZE, autovacuum compris, garde en mémoire un échantillon de 300 lignes par point de cette cible. Avec la valeur par défaut (100), 30 000 lignes d'événements aux propriétés larges : jusqu'à 60 Mio, et +30 Mio mesurés en pointe. Avec 50, la moitié : c'est encore la phase la plus haute de PostgreSQL.

Toute la mémoire partagée de PostgreSQL est prise au démarrage : c'est le plancher du conteneur (`SHOW shared_memory_size` : 76 Mio avec PostgreSQL 17). Chaque connexion active y ajoute quelques mégaoctets, et chaque tri ou hachage d'une requête jusqu'à 4 Mio. Rien ne limite encore, côté Synalyse, le nombre de requêtes lourdes simultanées : c'est prévu avec les insights (lot 5c).

Le conteneur ne garde que les droits dont le point d'entrée de l'image a besoin (corriger les droits du dossier de données, changer de compte), sans élévation possible (`no-new-privileges`).

**Synalyse** :
- 2 fils de travail (`SYNALYSE_WORKER_THREADS`) ;
- 4 fils pour les opérations bloquantes (`SYNALYSE_BLOCKING_THREADS`) : Argon2, gzip, fichiers des enregistrements ;
- un pool de 5 connexions à la base (`SYNALYSE_DATABASE_POOL_SIZE`) ;
- 128 connexions HTTP servies à la fois (`SYNALYSE_MAX_CONNECTIONS`) ;
- une vérification de mot de passe à la fois (`SYNALYSE_PASSWORD_CHECKS`).

Le serveur ouvre en plus 2 connexions à la base réservées au rédacteur et 2 pour la connexion propriétaire (tâches de fond), soit 9 au plus. Les connexions inutilisées depuis cinq minutes sont fermées, les plus récentes servant d'abord. Synalyse règle lui-même l'allocateur de glibc : il rend la mémoire libérée au système, au lieu de la garder dans les tas de chaque fil.

Ce que le serveur peut tenir en mémoire est borné, poste par poste :

| Poste | Borne |
|---|---|
| Corps reçus (budget d'admission), dont un appel d'import et ses événements construits (12 Mio au plus) | 16 Mio |
| Décompression des enregistrements | 8 Mio |
| File d'écriture | 16 Mio |
| Connexions : en-têtes (32 Kio) et corps d'une requête de l'API (64 Kio), lus avant l'authentification | 128 × 96 Kio = 12 Mio |
| Vérification d'un mot de passe (Argon2) | 19 Mio |
| **Total des réserves** | **71 Mio** |

S'y ajoutent le programme et ses caches (23 Mio au repos, après la charge), et les résultats des requêtes de statistiques en cours (cinq à la fois ; l'aperçu de tous les sites se limite à 10 000 journées de site par page, environ 1 Mio ; un entonnoir garde 15 Mio au plus, celui dont les réglages en demanderaient davantage étant refusé d'avance). Au-delà du budget ou de la file, les envois reçoivent 503 avec `Retry-After`, et la page État le signale ; au-delà des connexions, les suivantes attendent. La tâche « petit » remplit toutes ces réserves en même temps (phase « bornes ») et vérifie que rien n'est tué.

PostgreSQL arrêté ou qui redémarre, la mesure continue : les visites des sites déjà connus du serveur attendent dans la file d'écriture et s'écrivent à son retour. Seules sont perdues, et comptées, celles qui n'y tiennent plus, ou celles qui y attendent encore quand Synalyse s'arrête à son tour.

Les deux conteneurs ont `memswap_limit` égal à `mem_limit` : sans swap, un dépassement se voit tout de suite. Avec du swap, il se cacherait dans un service ralenti.

`/metrics` n'est pas servi. Pour un collecteur Prometheus sur le réseau du projet, ajoutez `SYNALYSE_METRICS_LISTEN: 0.0.0.0:9292` au service `synalyse`, sans publier ce port sur la machine.

## À volume

Mesures de l'étape 5a-4c sur cette pile (image de release, plafonds de ce dossier), dans une base remplie par `tests/volume/remplir.sh`. Le corpus est moitié traceur `c.js`, moitié événements larges, comme en envoie une application instrumentée partout (0,3 à 1,8 Kio de propriétés chacun, clics et départs de page compris, événements serveur), sur 30 jours : 1 million d'événements (200 000 visites), puis 3 millions (600 000 visites). Pour rejouer :

```sh
SYNALYSE_PETIT_VOLUME=1000000 SYNALYSE_PETIT_VOLUME_JOURS=30 bin/dev petit   # relevés : target/petit/volume-*.md
```

**Place** : 800 octets par événement (tas 700, clé primaire 50, index par personne 53) et 360 par visite, soit environ 0,9 Go par million d'événements, visites comprises. Aucune propriété de ce corpus n'est compressée : PostgreSQL ne compresse une ligne qu'au-delà d'environ 2 Kio, quel que soit `toast_tuple_target`, et les plus lourdes (`$autocapture`) font 1,3 Kio. Seules les lignes aux propriétés proches du plafond de Synalyse (2 Kio de texte) le seraient.

**Lectures**, en secondes (médiane de trois ; le cache de PostgreSQL ne garde pas la base) :

| Écran, sur 30 jours | 200 000 | 1 million | 3 millions |
|---|---|---|---|
| Résumé | 0,1 | 0,7 | 2,7 |
| Répartition par source, canal, appareil, page d'entrée | 0,1 | 0,4 | 1,3 à 1,9 |
| Répartition par page | 0,6 | 3,8 | 13,5 |
| Répartition par événement | 0,4 | 2,6 | 10 |
| Résumé filtré par page | 0,4 | 3,6 | 13 |
| Entonnoir | 0,6 | 6,1 | 21 |
| Parcours | 0,5 | 3,9 | 14,5 |
| Rétention (90 jours par semaine) | 0,03 | 0,2 | 0,8 |
| Matomo `VisitsSummary.get` (last30) | 0,06 | 0,3 | 1,5 |

Les écrans qui lisent le détail des événements parcourent toute la période, depuis le disque au-delà de quelques centaines de milliers d'événements : leur durée croît avec le volume du mois. L'entonnoir passe 5 s vers 900 000 événements par mois, les parcours et les pages vers 1,2 à 1,3 million : d'où le repère d'environ un million d'événements par mois et par projet.

**Écriture dans une base remplie** (banc de référence : traceur à 2 000 événements par seconde, imports et enregistrements en même temps, explorations de 30 jours en boucle) : aucune perte, à 1 comme à 3 millions. Dans la base d'un million, avec ce dossier tel quel, le journal d'écriture compte 1 400 octets par événement. Dans celle de 3 millions, lz4 le divise par deux : 3 700 octets par événement au lieu de 7 100 (mesure faite avant le retrait de l'index par visite).

**Tranches d'import** : un import s'écrit par tranches de 5 000 événements au plus ; chaque instruction de leur transaction a 5 s au plus (délai du rédacteur). Sous la charge du banc, une transaction de 1 000 événements à 1,5 Kio de propriétés prend 0,2 s dans la base d'un million. Dans celle de 3 millions, elle prend de 0,5 à 1,2 s selon les réglages essayés : une tranche pleine de ces événements y approcherait le délai. Une tranche qui le dépasse est rejouée une fois, puis coupée en deux si elle le dépasse encore ; si une moitié le dépasse à son tour, l'import reçoit 503 et `Retry-After`, et rejoue (ses événements déjà écrits comptent comme doublons). En direct, le rédacteur ne coupe pas : un lot qui dépasse deux fois le délai est perdu, et compté. Sans propriétés et sans autre charge, une tranche de 5 000 s'écrit en 1,4 s dans la base de 3 millions.

**Statistiques** : PostgreSQL analyse chaque partition après 1 000 lignes modifiées plus 0,2 % de ses lignes (migration 0014), au lieu de 10 % par défaut. Sans cela, « aujourd'hui » pouvait rester hors des statistiques jusqu'à trois jours en fin de mois, et la jointure des événements et des visites du jour devenait quadratique : 20 s pour 20 000 événements, contre 0,7 à 0,9 s une fois la partition analysée.

Reste la minute qui précède le passage de l'autovacuum : des événements écrits pour le jour, ou dans un projet neuf, puis lus aussitôt, que PostgreSQL croit absents. Le banc de référence en donne le cas : son premier tour de lectures suit de quelques secondes ses 50 000 événements. La boucle imbriquée choisie alors relit tout le jour pour chaque visite, faute d'index par visite (migration 0015) : 25 s par tour dans la base presque vide de la tâche ordinaire, 77 s dans celle d'un million. Les rapports qui joignent les événements et les visites lisent donc dans une transaction qui écarte les boucles imbriquées : 0,1 s par tour dans la petite base, 0,1 à 0,2 s dans celle d'un million (77 à 321 s avant). Le banc strict échoue sur un tour de plus de 5 s.

**Partitions** : la création d'un mois prend 0,3 s pendant une requête de 60 s ; le retrait attend la fin de la requête (5 s d'attente au plus, nouvel essai au passage suivant). Le traceur reste à 4 ms au 99e centile.

**Conservation ramenée de 395 à 7 jours** : dans la base d'un million, 780 000 événements et 150 000 visites retirés en 12 passages, à 31 000 lignes par seconde, soit environ 13 minutes au rythme du serveur (une minute entre deux passages). Dans une base de 3,5 millions, 2,35 millions d'événements et 450 000 visites en 23 passages, à 18 000 lignes par seconde (passage le plus long : 12 s), soit environ 26 minutes. Le traceur reste à 4 ms au 99e centile.

**Mémoire** : pointes de 134 Mio pour PostgreSQL et de 62 Mio pour Synalyse dans la base d'un million, de 136 et 67 Mio dans celle de 3 millions, sous les seuils de la tâche « petit ».

En intégration continue, la tâche « petit » repasse aussi à 300 000 événements (artefact `volume-palier-s`), pour que l'outillage reste vivant.

## Sauvegarder

Le service `sauvegarde` lance `bin/backup` du dépôt dans l'image de PostgreSQL (qui a `pg_dump`, `pg_restore`, `tar` et `sha256sum`) :

```sh
docker compose run --rm sauvegarde
```

Chaque sauvegarde est un dossier daté de `./sauvegardes` (`SYNALYSE_SAUVEGARDES` pour un autre), lisible de root seul : la base, sans le sel du jour des visiteurs (le script refuse une copie qui le contiendrait), le dossier des enregistrements de session, et leurs empreintes. L'heure de la dernière sauvegarde s'affiche dans la page État et dans `synalyse status`, qui avertissent quand elle date de plus de 48 heures. À lancer chaque jour, par exemple depuis cron.

Une sauvegarde contient des données personnelles : chiffrez-la avant de la copier hors de la machine, et faites-la tourner. Ce qui est effacé de la base (conservation, suppression d'une personne) reste dans les sauvegardes jusqu'à ce qu'elles le soient à leur tour. Restauration (`bin/restore`, dans une base neuve), fréquence et ce qui n'est pas sauvegardé : `docs/sauvegarde.md` du dépôt.

## Vérifier

```sh
docker compose ps                        # santé des deux services
docker compose exec synalyse synalyse status
```

La tâche « petit » (`tests/petit/petit.sh`) lance ce dossier tel quel, avec l'image construite, à chaque modification du dépôt. Elle vérifie les plafonds posés par Docker, remplit le cache de PostgreSQL, puis joue la suite d'intégration, les tests en série, la phase « bornes », le banc en charge de référence (traceur, imports, enregistrements et lectures en même temps, sans aucune perte admise), les tâches de fond et une sauvegarde par le service ci-dessus. Elle échoue si un conteneur dépasse son seuil (100 Mio pour Synalyse, 150 Mio pour PostgreSQL, une marge sous chaque plafond), si un processus est tué faute de mémoire ou si un conteneur redémarre. Sur une machine de développement : `bin/dev petit`.
