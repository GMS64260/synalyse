# Pays, région et ville des visites

Synalyse peut dire d'où viennent les visites : le pays, la région et la ville. Il lui faut une **base de localisation**, un fichier qui associe les adresses IP à des lieux. Aucune n'est fournie : vous en choisissez une et vous l'installez sur votre serveur. Sans elle, tout le reste marche, et les lieux restent inconnus.

Un site mesuré [sans bandeau](sans-bandeau.md) n'est jamais localisé, base installée ou non : ni pays, ni région, ni ville n'y sont gardés ou montrés.

## Installer une base

La commande lit la base sur son entrée standard, telle quelle ou compressée par gzip. Avec DB-IP Lite, gratuite et sans compte :

```bash
curl -fsSL "https://download.db-ip.com/free/dbip-city-lite-$(date +%Y-%m).mmdb.gz" | SYNALYSE_DATA_DIR=/var/lib/synalyse synalyse geoip install
```

`SYNALYSE_DATA_DIR` est le dossier de données du serveur, celui de sa configuration : sans cette variable, la commande écrirait dans `./data`, où il ne la trouverait pas. Elle dit où elle a posé la base.

Avec Docker Compose, où la variable est déjà réglée, le serveur reçoit la base par `exec -T` :

```bash
curl -fsSL "https://download.db-ip.com/free/dbip-city-lite-$(date +%Y-%m).mmdb.gz" | docker compose exec -T synalyse synalyse geoip install
```

La base est contrôlée avant de remplacer la précédente : un téléchargement raté ou coupé ne change rien, et le message dit pourquoi. Le serveur s'en sert quelques secondes plus tard, sans redémarrer. Les visites reçues à partir de ce moment ont leur lieu ; les anciennes n'en auront pas, puisque leur adresse n'est gardée nulle part.

| Commande | Effet |
|---|---|
| `synalyse geoip install` | Installe ou remplace la base lue sur l'entrée standard |
| `synalyse geoip status` | Dit quelle base est installée, et de quand elle date |
| `synalyse geoip lookup <adresse>` | Dit le lieu d'une adresse, sans rien enregistrer |
| `synalyse geoip remove` | Retire la base ; les lieux déjà connus restent |

Ces commandes ne lisent que `SYNALYSE_DATA_DIR`, où la base prend le nom `geoip.mmdb`. **N'écrivez jamais vous-même sur ce fichier** (`cp`, `curl -o`, `gunzip >`) : le serveur le lit en continu, et le tronquer l'arrête net. `synalyse geoip install` en pose un neuf à sa place. Elle n'entre pas dans les sauvegardes de `bin/backup` : réinstallez-la après une restauration sur une machine neuve. **Si plusieurs serveurs reçoivent des visites** sans partager ce dossier, installez-la sur chacun, et sur ceux qui servent l'interface : c'est leur base qu'elle nomme sous les lieux.

### Quelle base

Convient toute base au format MMDB qui range ses lieux comme celles de MaxMind : le code du pays sous `country.iso_code`, et, si elle les donne, la région et la ville sous `subdivisions` et `city`.

| Base | Ce qu'elle donne | Taille | Licence |
|---|---|---|---|
| [DB-IP City Lite](https://db-ip.com/db/download/ip-to-city-lite) | pays, région, ville | 125 Mo | CC BY 4.0 : nommer DB-IP, avec un lien |
| [DB-IP Country Lite](https://db-ip.com/db/download/ip-to-country-lite) | pays | 8 Mo | la même |
| [GeoLite2 City ou Country](https://dev.maxmind.com/geoip/geolite2-free-geolocation-data) | pays, région, ville, ou pays seul | variable | celle de MaxMind : compte gratuit, nommer MaxMind, tenir la base à jour |

MaxMind livre une archive `tar.gz`, dont il faut extraire la base :

```bash
tar -xzOf GeoLite2-City.tar.gz --wildcards '*.mmdb' | SYNALYSE_DATA_DIR=/var/lib/synalyse synalyse geoip install
```

Synalyse nomme lui-même DB-IP ou MaxMind sous les lieux qu'il montre, liens de partage et images compris, d'après la base installée au moment où on les lit. Si vous la retirez, si vous en changez, ou si vous republiez ces chiffres ailleurs, nommez vous-même celle d'où viennent les anciens lieux.

Le serveur lit la base à la demande, sans la charger en mémoire : seules les parties utilisées passent par le cache du système.

### La tenir à jour

Les adresses changent de mains. DB-IP publie une base par mois : une tâche planifiée la remplace, ici le 3 de chaque mois à 4 h 20 (dans un fichier `crontab`, `%` s'écrit `\%`) :

```
20 4 3 * * curl -fsSL "https://download.db-ip.com/free/dbip-city-lite-$(date +\%Y-\%m).mmdb.gz" | SYNALYSE_DATA_DIR=/var/lib/synalyse /usr/local/bin/synalyse geoip install
```

Avec Docker Compose, la fin de la ligne devient `| docker compose -f /chemin/compose.yml exec -T synalyse synalyse geoip install`.

La page **État** et `synalyse status` disent la date de la base de chaque serveur. Une alerte se lève quand elle a plus de quatre mois.

## Où lire les lieux

- **Audience** : le panneau « Lieux » montre une carte du monde et la liste des pays, des régions ou des villes. Un clic filtre toute la page.
- **[Analyses](analyses.md)** : `country`, `region` et `city` servent de condition et de répartition, comme les autres propriétés de la visite. Une tendance répartie par pays peut se montrer sur une carte (`look.chart` : `map`).
- **Utilisateurs** : la fiche d'une personne dit le lieu de chacune de ses visites.
- **[API](api.md)** : `country`, `region` et `city` sont des dimensions et des filtres des rapports d'audience.

Un pays est un code à deux lettres (`FR`). Une région et une ville portent celui de leur pays, `Pau, FR` : deux villes du même nom dans deux pays ne se confondent pas. Dans un même pays, si : Valence dans la Drôme et Valence en Tarn-et-Garonne font une seule ligne, que la répartition par région départage. Pour les plus grandes villes, l'arrondissement ou le quartier que donne la base est laissé de côté.

## Ce que valent ces lieux

Le lieu est celui du réseau, pas de la personne. **Le pays est de loin le plus fiable ; la région et la ville le sont beaucoup moins** : un téléphone sur le réseau mobile apparaît souvent dans la ville où son opérateur se raccorde à Internet, un salarié à distance peut apparaître au siège de son entreprise, et qui passe par un VPN apparaît là où celui-ci sort. Lisez-les comme une tendance, jamais comme une adresse.

Les noms sont ceux de la base. DB-IP Lite en donne parfois plusieurs à une même région, selon le réseau : Synalyse les réunit pour la France, l'Allemagne et l'Autriche ; ailleurs, une région peut se partager entre deux lignes. Ils sont en français quand la base les donne ainsi, en anglais sinon.

## Vie privée

- La recherche se fait sur votre serveur, en mémoire, à l'arrivée de la visite. **L'adresse IP n'est envoyée à personne et n'est écrite nulle part**, ni en base ni dans un journal.
- Seuls le pays, la région et la ville sont gardés, avec la visite, et s'effacent avec elle. Quand le détail d'un jour est archivé, il en reste un compte par lieu. Les jours archivés avant que Synalyse connaisse les lieux comptent comme venus d'un lieu inconnu.
- Dites-le à vos visiteurs : la phrase de votre politique de confidentialité qui énumère ce que vous mesurez doit nommer le lieu approximatif, déduit de l'adresse IP.
- Un [lien de partage](partage.md) montre les pays librement. Une analyse répartie par région ou par ville y demande l'accord d'un administrateur : sur un site peu visité, une petite ville peut désigner quelqu'un.

## Importer des lieux

L'[import](api.md) d'événements accepte `country` (code à deux lettres), `region` et `city`. Le lieu d'une visite est celui du premier événement qui la commence. La [reprise d'un historique de Matomo](../README.md) apporte les pays.
