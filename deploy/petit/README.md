# Palier S : une petite machine

Un serveur Synalyse et son PostgreSQL dans 300 Mio de mémoire en tout, sans swap. Ce dossier convient à un site ou à quelques sites de taille moyenne : quelques centaines de milliers d'événements par mois. L'architecture vise plus (2 à 3 millions par mois) ; ce chiffre attend des mesures sur une base remplie, prévues au lot suivant.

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

Ces pointes viennent de la tâche « petit » de l'intégration continue (voir « Vérifier »), le 19 décembre 2026 : image de release, PostgreSQL 17, plafonds de ce dossier. Sur la machine de développement, le même serveur a donné 124, 45 et 159 Mio : d'un passage à l'autre, la pointe varie de quelques mégaoctets. Les pointes comptent la mémoire anonyme, la mémoire partagée et le swap ; le cache de pages, que le noyau reprend à la demande, n'y est pas. Le cache de PostgreSQL est rempli avant la charge : sa mémoire partagée compte entière, comme sur un serveur qui tourne depuis longtemps. La base, elle, reste petite (environ 70 Mo) : le régime établi d'une base de plusieurs millions d'événements n'est pas encore mesuré. PostgreSQL 19 réserve 5 Mio de mémoire partagée de plus (81 Mio).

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
- un échantillon de 15 000 lignes pour ANALYZE (`default_statistics_target = 50`).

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

S'y ajoutent le programme et ses caches (23 Mio au repos, après la charge), et les résultats des requêtes de statistiques en cours. Au-delà du budget ou de la file, les envois reçoivent 503 avec `Retry-After`, et la page État le signale ; au-delà des connexions, les suivantes attendent. La tâche « petit » remplit toutes ces réserves en même temps (phase « bornes ») et vérifie que rien n'est tué.

Les deux conteneurs ont `memswap_limit` égal à `mem_limit` : sans swap, un dépassement se voit tout de suite. Avec du swap, il se cacherait dans un service ralenti.

`/metrics` n'est pas servi. Pour un collecteur Prometheus sur le réseau du projet, ajoutez `SYNALYSE_METRICS_LISTEN: 0.0.0.0:9292` au service `synalyse`, sans publier ce port sur la machine.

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
