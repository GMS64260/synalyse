# Sauvegarde et restauration

Une instance de Synalyse garde ses données à deux endroits : la base PostgreSQL et le dossier `SYNALYSE_DATA_DIR`, qui tient les enregistrements de session (`recordings/<projet>/<enregistrement>.rec`). Une sauvegarde doit prendre les deux, dans cet ordre. Deux scripts du dépôt le font : `bin/backup` et `bin/restore`. Ils s'appuient sur `bin/synalyse-db.sh` : gardez les trois fichiers ensemble.

## Ce qu'une sauvegarde contient, et ce qu'elle ne contient pas

`bin/backup <destination>` écrit un dossier `synalyse-AAAAMMJJTHHMMSSZ` (l'heure UTC du début) :

| Fichier | Contenu |
|---|---|
| `base.dump` | `pg_dump --format=custom --no-unlogged-table-data` : schéma, partitions et données de toutes les tables, sauf celles des tables non journalisées |
| `donnees.tar` | le dossier `SYNALYSE_DATA_DIR`, sauf `last-backup` et la base de localisation |
| `SHA256SUMS` | empreintes des deux fichiers, vérifiées par `bin/restore` |
| `sauvegarde.txt` | heure du début, version de `pg_dump`, durées |

Ne sont **pas** sauvegardés :

- **le sel du jour de l'empreinte des visiteurs anonymes** (table `visitor_salts`, non journalisée). Avec lui, on pourrait retrouver l'adresse IP d'un visiteur à partir de son empreinte : il ne quitte jamais le serveur, et `bin/backup` refuse une copie qui le contiendrait. Il y en a un par jour pour toute l'instance. Après une restauration, un nouveau sel est tiré à la première visite reçue. Un visiteur anonyme déjà venu le jour même reçoit alors une nouvelle empreinte : il compte deux fois parmi les visiteurs uniques de ce jour, jamais plus. Les jours suivants ne changent pas, le sel changeant chaque jour de toute façon ;
- **la configuration et les secrets** : variables d'environnement, fichiers `*_FILE`, certificats. Gardez-les avec la configuration du déploiement, à part des sauvegardes de données ;
- **les rôles PostgreSQL et leurs mots de passe** : `pg_dump` ne copie qu'une base. Sur un serveur PostgreSQL neuf, recréez les deux rôles (voir « Base de données et migrations » dans le README) ;
- **la base de localisation** (`geoip.mmdb`), qui se télécharge à nouveau : voir [Pays, région et ville des visites](localisation.md) ;
- **ce qui arrive après le début de la copie de la base** : la sauvegarde est l'état de la base à cet instant. Les événements reçus ensuite ne sont que dans la sauvegarde suivante.

La copie de la base est cohérente : `pg_dump` lit toutes les tables dans un même instantané. Le dossier de données est copié ensuite : chaque enregistrement que la base connaît a son fichier, au moins aussi long que ce que la base en dit. Un enregistrement supprimé entre les deux copies laisse une ligne sans fichier, que `synalyse migrate verify` signale après une restauration. Un enregistrement commencé entre les deux laisse un fichier sans ligne : `migrate verify` le signale aussi, et la tâche `recordings_purge` l'efface un jour après sa dernière écriture, comme tout fichier orphelin. Ce ménage ne touche qu'un dossier qui appartient à la base : le dossier porte un fichier `instance`, copie de l'identité de la base (table `instance`), que la sauvegarde emporte. Un serveur branché par erreur sur une autre base, ou une base restaurée pointée sur un autre dossier, n'efface donc aucun fichier.

Les serveurs peuvent tourner pendant la sauvegarde. `pg_dump` ne bloque ni les lectures ni les écritures. Le dossier de données est d'abord figé par des liens durs (`.sauvegarde-en-cours`, retiré à la fin) : un enregistrement effacé par la purge pendant la copie reste dans l'archive, sans interrompre `tar`. La copie retarde seulement deux choses :

- le retrait d'un mois expiré (détachement et suppression de sa partition) : la tâche `partitions` attend son verrou cinq secondes, puis réessaie une minute plus tard ;
- une migration qui doit verrouiller une table copiée : chaque étape attend son verrou cinq secondes, cinq fois, puis `synalyse migrate` s'arrête sans rien changer (environ 40 secondes). Relancez-la après la sauvegarde.

L'instantané de `pg_dump` empêche aussi le nettoyage des lignes mortes pendant toute la copie : sur une grosse base, sauvegardez aux heures creuses.

Une sauvegarde contient des données personnelles : identifiants d'utilisateurs, propriétés, enregistrements de session, journal d'audit avec des adresses IP d'utilisateurs de l'interface. Le script la crée lisible de son seul propriétaire (`umask 077`). Gardez-la au même niveau d'accès que la base, chiffrez-la avant de la copier hors du serveur, et faites-la tourner : une donnée effacée par la conservation, la suppression d'un site, d'une personne ou d'un enregistrement reste dans les sauvegardes jusqu'à ce qu'elles soient supprimées. La garde des sauvegardes s'ajoute donc aux durées de conservation annoncées. Inversement, restaurer une sauvegarde fait revenir ce qui a été effacé depuis : après une restauration, refaites les suppressions demandées entre-temps. Un site supprimé depuis la sauvegarde rouvre, avec sa clé et ses jetons. Le journal restauré ne connaît pas ces suppressions : relevez-les dans celui de l'ancienne base s'il se lit encore (`project.delete`, `recording.delete`), ou tenez-en la liste ailleurs. Il ne dit pas quelle personne a été effacée : pour elles, suivez l'étape 5 de [Restaurer](#restaurer). Une sauvegarde qui échoue est effacée par le script : elle ne traîne pas hors de toute purge.

## Sauvegarder

Il faut `pg_dump` et `pg_restore` de la version majeure du serveur PostgreSQL ou plus récente, `tar`, `cp` et `sha256sum`. Le script tourne **sous le compte du serveur ou sous root** : les enregistrements sont lisibles du seul compte du serveur (0600), et le script écrit dans `SYNALYSE_DATA_DIR` (l'instantané, puis `last-backup`). Sous un autre compte, il s'arrête dès le départ avec ce message. La destination ne peut pas être dans `SYNALYSE_DATA_DIR`. La connexion est lue comme le serveur la lit : `SYNALYSE_DATABASE_OWNER_URL`, sinon `SYNALYSE_DATABASE_URL`, chacune directement ou par `NOM_FILE`, et `SYNALYSE_DATABASE_CA_FILE` pour `sslmode=verify-full`. Le mot de passe ne passe jamais sur une ligne de commande : le script l'écrit dans un fichier de mots de passe temporaire (`PGPASSFILE`, mode 600), effacé à la sortie.

```bash
SYNALYSE_DATABASE_OWNER_URL_FILE=/etc/synalyse/owner-url \
SYNALYSE_DATA_DIR=/var/lib/synalyse \
  bin/backup /srv/sauvegardes
# Sauvegarde : /srv/sauvegardes/synalyse-20261205T031500Z (base 12279976 octets en 2 s, données 314836480 octets en 1 s)
```

L'image Docker de Synalyse ne contient que le serveur, qui y tourne sous l'uid 10001. Avec Docker, lancez les scripts dans l'image PostgreSQL de la même version majeure que la base, qui a `pg_dump`, `tar` et `sha256sum`, sous ce même uid (ou sous root, sans `--user`) ; le dossier de destination doit lui être accessible en écriture :

```bash
docker run --rm --network <réseau de la base> --user 10001:10001 \
  -e SYNALYSE_DATABASE_OWNER_URL_FILE=/run/secrets/owner-url -v /etc/synalyse/owner-url:/run/secrets/owner-url:ro \
  -e SYNALYSE_DATA_DIR=/data -v synalyse_data:/data \
  -v /opt/synalyse/bin:/opt/synalyse:ro -v /srv/sauvegardes:/sauvegardes \
  postgres:17-alpine /opt/synalyse/backup /sauvegardes
```

Avec la pile du palier S (`deploy/petit`), le service `sauvegarde` fait la même chose, sous root : `docker compose run --rm sauvegarde` (voir son README). La tâche « petit » de la CI le lance à chaque modification.

Le dossier prend son nom définitif une fois complet ; une sauvegarde qui échoue est effacée. Deux sauvegardes ne tournent jamais en même temps sur un même dossier de données : `.sauvegarde-en-cours` sert de verrou. Si une sauvegarde est tuée sans pouvoir le retirer (`kill -9`, coupure), les suivantes refusent de partir et le disent : supprimez-le, ainsi que le dossier `.synalyse-….partiel` qu'elle a laissé dans la destination. En cas de succès seulement, le script écrit l'heure du début dans `$SYNALYSE_DATA_DIR/last-backup`. La page **État**, `synalyse status` et la métrique `synalyse_last_backup_timestamp_seconds` la lisent : une alerte se lève quand la dernière sauvegarde date de plus de 48 heures.

### Fréquence et garde

- au moins une fois par jour, par exemple à 3 h 15 UTC, après l'effacement du sel de la veille (2 h UTC) ;
- plus souvent si perdre une journée d'événements est inacceptable : la copie ne bloque rien, et l'intervalle entre deux sauvegardes est la perte maximale (voir « Objectifs de reprise ») ;
- gardez par exemple 7 sauvegardes quotidiennes et 4 hebdomadaires, dont au moins une copie hors du serveur (la ligne de `cron` ci-dessous, plus simple, garde 7 jours) ;
- restaurez régulièrement une sauvegarde sur une base d'essai (voir ci-dessous) : une sauvegarde jamais restaurée n'est pas vérifiée.

```cron
15 3 * * *  cd /opt/synalyse && SYNALYSE_DATABASE_OWNER_URL_FILE=/etc/synalyse/owner-url SYNALYSE_DATA_DIR=/var/lib/synalyse bin/backup /srv/sauvegardes && find /srv/sauvegardes -maxdepth 1 -name 'synalyse-*' -mtime +7 -exec rm -rf {} +
```

## Restaurer

On restaure toujours dans une base neuve et un dossier de données vide : la base en service reste intacte tant que la restauration n'est pas vérifiée.

1. Créez la base, au nom du rôle propriétaire (et les rôles d'abord, sur un serveur PostgreSQL neuf) :

   ```sql
   CREATE DATABASE synalyse_restauree OWNER synalyse_owner;
   ```

2. Restaurez la base et le dossier de données :

   ```bash
   SYNALYSE_DATABASE_OWNER_URL_FILE=/etc/synalyse/owner-url-restauree \
   SYNALYSE_DATA_DIR=/var/lib/synalyse-restauree \
     bin/restore /srv/sauvegardes/synalyse-20261205T031500Z
   ```

   Le script vérifie les empreintes, refuse une base qui a déjà des tables ou un dossier qui a déjà des fichiers, restaure la base en une seule transaction (`pg_restore --single-transaction` : en cas d'erreur, rien n'est écrit), objets au nom du rôle qui se connecte, sans les droits d'origine, recalcule les statistiques (`ANALYZE`), puis extrait le dossier de données avec ses propriétaires numériques. Il demande `pg_restore` et `psql` de la version majeure de la sauvegarde ou plus récente. Lancez-le, comme la sauvegarde, sous le compte du serveur ou sous root : sous un autre compte, le serveur ne pourrait plus lire les enregistrements restaurés. Si l'extraction du dossier échoue, la base est déjà restaurée : videz le dossier, recréez une base neuve et recommencez.

3. Avec le binaire de la même version que la sauvegarde, ou plus récent, et la configuration pointée sur la base restaurée :

   ```bash
   synalyse migrate          # droits du rôle application, partitions à venir, migrations plus récentes
   synalyse migrate verify   # schéma, sel UNLOGGED, partitions, nombre de lignes, fichiers des enregistrements
   ```

   `synalyse migrate verify` sort en erreur sur un schéma en retard, une table des sels journalisée ou une partition manquante pour le mois en cours ou les deux suivants. Un enregistrement sans fichier n'est qu'un avertissement : vérifiez que `SYNALYSE_DATA_DIR` est bien le dossier restauré. Un fichier sans ligne aussi : la purge des enregistrements s'en charge. Un dossier marqué pour une autre base est signalé : ce n'est pas le dossier restauré, et la purge n'y efface rien. Les lignes sont comptées exactement, ce qui lit toutes les tables : sur une grosse base, comptez quelques minutes.

   ```
   Schéma à jour.
   Sel du jour : table UNLOGGED, 0 sel(s) ; une base restaurée n'en a aucun ; celui du jour, commun à toute l'instance, se recrée à la première visite.
   Partitions présentes de 2026-12 à 2027-02.
   Lignes : organisations 114, comptes 164, projets 1254, jetons 537, personnes 532, visites 54682, événements 200552, enregistrements 310, entrées du journal 1321.
   Fichiers des enregistrements dans /var/lib/synalyse-restauree : 310 présent(s), 0 manquant(s).
   Base vérifiée.
   ```

4. Démarrez les serveurs sur la base et le dossier restaurés. Les serveurs de l'instance d'origine apparaissent sur la page **État** sans signal récent jusqu'à leur effacement automatique, au bout de 24 heures.

5. Refaites les [effacements de personnes](personnes.md#effacer) demandés depuis la sauvegarde : elle contient encore ces personnes, et ne sait rien de ces demandes. Tenez-en donc la liste hors de Synalyse, avec vos autres demandes d'accès et d'effacement.

6. Faites aussitôt une sauvegarde de l'instance restaurée : `last-backup` n'est pas restauré, et la page **État** le signale jusqu'à la première sauvegarde.

Une sauvegarde se restaure avec le binaire de sa version ou d'une version plus récente, qui applique ses migrations à l'étape 3. Un binaire plus ancien refuse un schéma plus récent.

## Objectifs de reprise (palier S)

Au palier S (un binaire et un PostgreSQL sur une machine), sans archivage continu du journal de PostgreSQL :

- **perte maximale de données (RPO)** : l'intervalle entre deux sauvegardes, soit 24 heures avec une sauvegarde quotidienne, une heure avec une sauvegarde horaire. Le traceur ne renvoie pas les événements perdus. Pour descendre sous l'heure, il faut un archivage continu du journal de PostgreSQL (pgBackRest, Barman), hors du champ de ces scripts ;
- **durée de remise en service (RTO)** : visée sous une heure pour une base de quelques gigaoctets, sous deux heures au haut du palier S, procédure comprise. Le temps machine croît avec la base : quelques secondes pour la base de développement mesurée ci-dessous ; pour 30 à 47 Go (le haut du palier S), de l'ordre de 10 à 15 minutes de copie et de 15 à 25 minutes de restauration, index reconstruits et `ANALYZE` compris (estimation prolongée des mesures ci-dessous, à vérifier sur votre instance). La restauration ne se parallélise pas : elle tient en une transaction. Le reste est humain : constater la panne, préparer la machine, rapatrier la sauvegarde.

Mesures sur la base de développement (PostgreSQL 17 et le dossier de données sur le même disque, une machine virtuelle partagée), 5 décembre 2026 :

| Données | Valeur |
|---|---|
| Base | 111 Mo sur disque : 1 254 projets, 54 682 visites, 200 552 événements, 1 321 entrées du journal |
| Dossier de données | 301 Mo, 310 enregistrements |
| `bin/backup` | base 12,3 Mo en 2 s, dossier 315 Mo en 1 s |
| `bin/restore` | base en 3 s, dossier en 0 à 2 s |
| `synalyse migrate` puis `migrate verify` | moins de 2 s |

La durée de `pg_restore` croît avec le nombre d'événements, à cause des index reconstruits ; celle de la copie du dossier, avec le volume des enregistrements. Mesurez sur votre instance : `bin/backup` et `bin/restore` affichent leurs durées, et `sauvegarde.txt` les garde.

## Vérification automatique

En développement, `bin/dev backup [dossier]` sauvegarde la base et le dossier de données de dev (dans `target/sauvegardes` par défaut), `bin/dev restore <dossier>` restaure une sauvegarde dans une base et un volume neufs (`synalyse_restauration`), puis lance `migrate` et `migrate verify`.

La tâche « restauration » de la CI, et `bin/dev restauration` en développement, rejouent toute la chaîne : la base remplie par la suite d'intégration et son dossier de données sont sauvegardés par `bin/backup`, restaurés par `bin/restore` dans une base et un dossier neufs, migrés et vérifiés ; le serveur sur la base restaurée doit rendre les mêmes réponses qu'avant la sauvegarde (`tests/restauration/reponses.mjs`, sans écart admis), puis la suite d'intégration complète y passe.
