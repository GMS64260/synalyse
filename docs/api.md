# API de Synalyse

L'API JSON sert l'interface web et les intégrations (tableaux de bord tiers, scripts d'import, automatisations). Elle est décrite au format OpenAPI 3.1, générée depuis le code : la description est la référence, ce document en donne les règles.

## Adresse et version

Toute l'API est servie sous le préfixe versionné `/api/v1/`, par exemple `https://stats.exemple.fr/api/v1/me`.

L'ancien préfixe sans version (`/api/me`, `/api/projects/…`) n'est plus servi : il répond `410 Gone`, code `gone`, et le message donne l'adresse versionnée à employer. Une adresse inconnue sous `/api/v1/` répond `404`, code `not_found`.

Les routes de collecte et d'exploitation ne font pas partie de cette API et ne sont pas versionnées : `/c.js`, `/refus.js` (case de refus à poser sur un site), `/i`, `/r`, `/r.js`, `/r/config`, `/matomo.js`, `/matomo.php`, `/index.php` (compatibilité Matomo), `/healthz`, `/readyz`, `/.well-known/security.txt`. Leur compatibilité suit le traceur et les clients Matomo qu'elles servent.

## Description OpenAPI

- `GET /api/v1/openapi.json`, sans authentification : la description de la version servie (schémas des corps et des réponses, paramètres, erreurs, sécurité de chaque opération).
- `docs/openapi.json` dans le dépôt : la même, versionnée. Un test unitaire échoue si elle diffère de celle que génère le code, et la CI le lance. Après une modification de l'API : `bin/dev openapi` (ou `synalyse openapi > docs/openapi.json`).
- Un test vérifie aussi que toute route du routeur est décrite, et que toute opération décrite est une route, au même gestionnaire (`operationId` = `module_fonction`). Un autre vérifie que la sécurité annoncée correspond à la permission que le gestionnaire demande.
- La suite d'intégration valide chaque réponse JSON qu'elle reçoit contre le schéma décrit (`tests/openapi.mjs`) : une propriété ajoutée sans être décrite la fait échouer.

## Authentification

Deux façons, décrites dans la description comme les schémas de sécurité `session` et `jeton` (`jeton_organisation` pour ce qu'un jeton d'organisation ouvre en plus) :

- **Session de l'interface** : `POST /api/v1/auth/login` avec `{"email", "password"}` pose le cookie `synalyse_session` (HttpOnly, 30 jours). `POST /api/v1/auth/logout` le retire.
- **Jeton d'API** : `Authorization: Bearer syn_…`, créé dans l'interface (réglages du projet, section « Jetons d'API ») ou par `POST /api/v1/projects/{project_id}/tokens`. Sa valeur n'est montrée qu'une fois ; seule son empreinte est gardée. Un jeton vaut pour un seul projet, ou pour tous ceux d'une organisation, et pour une portée :

| Portée | Ouvre |
|---|---|
| `read` | le projet et ses analyses (audience, objectifs, entonnoirs, parcours, rétention) |
| `read_personal` | en plus, les personnes et les enregistrements de session |
| `ingest` | l'import d'événements datés |
| `erase` | l'[effacement d'une personne](personnes.md#effacer), et rien d'autre |
| `admin` | tout le projet : réglages, jetons, objectifs, entonnoirs, données personnelles, suppression d'enregistrements ; mais pas la suppression du projet, réservée à la session d'un propriétaire |

**Jeton d'organisation** : il ouvre tous les projets de l'organisation, présents et à venir, dans sa portée. C'est celui d'un tableau de bord interne qui suit tous vos sites. Il se crée dans l'interface (« Journal », section « Jetons pour tous les sites »), par `POST /api/v1/orgs/{org_id}/tokens`, ou sur le serveur, sans afficher sa valeur :

```bash
synalyse admin token --org 1 --name tableau-de-bord > jeton   # portée read par défaut (--scope)
```

Il liste les projets (`GET /api/v1/orgs/{org_id}/projects`), sauf avec les portées `ingest` et `erase`, et avec la portée `admin` en crée (`POST`, même adresse). `GET /api/v1/orgs/{org_id}/overview?from=…&to=…` rend d'un coup l'audience de chacun : la période, la précédente de même durée, la série par jour, les visiteurs actifs, la fin de la dernière visite, qui trahit une mesure muette, et le mode de mesure du site (`exempt_mode`). Tant que la période n'est pas finie (`partial`), la précédente ne compte que les visites commencées avant le même jour et la même heure : une matinée se compare à une matinée. Une visite commencée avant cette heure compte entière, avec ses pages et sa durée d'après : seuls `sessions` et `visitors` se comparent strictement. Une journée archivée ne se coupe pas non plus ; cela n'arrive que si la période a plus de jours que la conservation des visites détaillées du site. Pour un site mesuré sans bandeau, la précédente est toujours entière : la couper dirait à quelle heure sont venues ses visites. Le jeton n'est pas accepté par les rapports compatibles Matomo, qui demandent le jeton d'un projet.

Un jeton n'ouvre jamais le compte, les réglages de l'organisation (journal d'audit, accès du support, état du service, jetons d'organisation) ni les rôles des membres : ces opérations demandent une session. Les [liens de partage](partage.md) aussi : ni un jeton ni le support n'en créent, et aucun des deux ne modifie ni ne supprime ce qu'un lien montre : un tableau ou une analyse (`shared`), un objectif qu'elle compte, une [cohorte](cohortes.md) qu'elle lit, une note datée. Chaque opération de la description liste les exigences de sécurité qui l'ouvrent : ce sont des alternatives.

**Sans authentification** : ce que montre un lien de partage, sous `/api/v1/shared/{token}`. L'adresse du lien fait foi, avec son mot de passe s'il en a un.

## Erreurs

Toute réponse d'erreur de l'API a la même forme :

```json
{ "error": { "code": "not_found", "message": "Ressource introuvable." } }
```

Le `code` est stable : un client décide d'après lui (ou d'après le statut HTTP), jamais d'après le `message`, rédigé en français pour une personne et susceptible de changer. Les codes :

| Statut | Code | Sens |
|---|---|---|
| 400 | `bad_request` | Requête invalide : paramètre manquant ou hors bornes, valeur refusée, curseur illisible, JSON mal formé. |
| 401 | `unauthorized` | Ni session ni jeton valide ; ou lien de partage dont le mot de passe est à donner. |
| 403 | `forbidden` | La ressource est visible, mais la permission manque (rôle, portée du jeton), ou le site est mesuré sans bandeau et cette analyse y est fermée (voir ci-dessous) : le message dit lequel des deux. |
| 404 | `not_found` | Ressource inconnue, ou hors de portée de l'appelant (une organisation dont il n'est pas membre répond 404, pas 403). |
| 405 | `method_not_allowed` | Méthode non permise sur cette adresse ; l'en-tête `Allow` donne les autres. |
| 408 | `request_timeout` | Corps de requête reçu trop lentement (connexion lente ou interrompue) : renvoyez-le. |
| 409 | `conflict` | Conflit avec l'état actuel (identifiant Matomo déjà associé à un autre projet). |
| 410 | `gone` | Adresse retirée : l'ancien préfixe `/api/` sans version. |
| 413 | `payload_too_large` | Corps de requête trop gros : 64 Kio pour l'API, 8 Mio pour l'import ; ou import dont le corps et les événements construits ne tiendraient jamais dans le budget de mémoire (12 Mio avec le budget par défaut : environ 1 500 événements à vingt propriétés, 300 à deux cents ; coupez-le). Le reste du corps est lu à vide avant la réponse, pour qu'elle arrive au client, jusqu'à 8 Mio (16 Mio pour l'import) ; un corps annoncé au-delà n'est pas lu. |
| 415 | `unsupported_media_type` | Type de contenu non pris en charge : envoyez `Content-Type: application/json`. |
| 422 | `invalid_body` | Corps JSON lisible mais de forme inattendue (champ manquant, mauvais type). |
| 429 | `too_many_requests` | Trop de tentatives (connexion, par adresse électronique ou par adresse IP ; mot de passe d'un lien, par adresse IP) : réessayez plus tard. |
| 500 | `internal` | Erreur interne, journalisée par le serveur avec l'identifiant de la requête (`X-Request-Id`). |
| 503 | `unavailable` | Service momentanément indisponible : partition du mois en cours de création pendant un import, serveur saturé (budget d'octets en vol plein), import déjà en cours, trop de connexions en cours de vérification, plusieurs analyses déjà en calcul. `Retry-After` dit quand réessayer. |
| 503 | `too_heavy` | Analyse trop lourde pour aboutir : plus de trente secondes, ou trop de place sur le disque. Sans `Retry-After` : la même demande échouerait encore, le message dit quoi réduire. |

Un code nouveau n'apparaît qu'avec un statut nouveau ou sur une route nouvelle ; un client qui reçoit un code qu'il ne connaît pas se fie au statut HTTP.

## Site mesuré sans bandeau

Un site créé sans rien préciser est mesuré sans bandeau de consentement : `exempt_mode` vaut `true` dans le projet, dans `GET /api/v1/me` et dans l'aperçu de l'organisation. `PATCH /api/v1/projects/{project_id}` le change. Ce que ce mode garde et pourquoi : [Mesurer sans bandeau](sans-bandeau.md). Dans l'API, quel que soit l'appelant :

- **Fermé (`403`)** : tout filtre sur un rapport, les dimensions `channel`, `utm_…`, `country`, `region` et `city`, `interval=hour`, une étape d'entonnoir autre que `equals`, un objectif `page_prefix`, la rétention, les personnes et les enregistrements ; dans les [analyses](analyses.md), les conditions, les répartitions, les calculs autres que `total`, `visitors` et `sessions`, les heures de la semaine, l'étendue et la répartition des valeurs, l'assiduité, le cycle de vie, les réglages d'un entonnoir autres que ses étapes, ceux d'un parcours autres qu'un départ ou une arrivée et `depth`, `insights/next`, `insights/people`, `insights/contrast`, et le catalogue des propriétés et des valeurs. Un enregistrement déjà pris reste supprimable ; un objectif `page_prefix` créé avant ce mode vaut `0` dans le rapport.
- **Arrondi** : `rounded` vaut `true` dans les répartitions, le temps réel, les objectifs, les entonnoirs, les parcours et les analyses. Leurs nombres sont à la dizaine la plus proche ; leur ordre, leurs taux et leurs abandons se calculent sur ces nombres. Sous cinq visiteurs, un objectif, une étape ou un passage vaut `0`, quel que soit le nombre de visites. Une répartition réunit ses lignes de moins de cinq visiteurs dans `others`, quel que soit `limit` : `labels` en donne le nombre, puis vient celui qui s'additionne, `sessions`, `pageviews` ou `count` selon la dimension. Tous deux sont à la dizaine : `0` ne veut pas dire que rien ne manque. `next_after_drop` et `dropped_sessions` d'un entonnoir sont vides, et `max_nodes` d'un parcours est sans effet.
- **Exact** : les visites, les visiteurs et les pages vues d'une période, au total et par jour (les visiteurs de plusieurs jours sont estimés dès qu'un jour est archivé : `visitors_estimated`). Dans les rapports arrondis, le nombre de visites de la période (`sessions` d'un objectif, `sessions_in_period` d'un entonnoir ou d'un parcours) et le temps médian entre deux étapes, donné à partir de cinq visiteurs.
- **Exact et arrondi à la fois** : `events`, au total et par jour, est la somme de `pageviews`, exact, et des lignes de la répartition `event`, à la dizaine. Ce qu'elle réunit dans `others` n'y est pas : égal à `pageviews`, il ne dit pas qu'il n'y a rien eu d'autre.
- **`null` sous cinq visiteurs** : `bounce_rate` et `avg_session_seconds`. Un client l'affiche comme « non donné », pas comme zéro.
- **À l'heure près** : `last_visit_at`.
- **Refusé à l'écriture (`400`)** : une conservation de plus de 760 jours.
- **Rapports compatibles Matomo** : mêmes règles ; `Referrers.getReferrerType` rend une liste vide. `nb_actions` y vaut `events`.

## Pagination

Les listes qui grandissent sans borne se lisent par pages, avec un curseur opaque :

- paramètres `limit` (taille de page, bornée) et `cursor` (absent pour la première page) ;
- réponse `next_cursor` : la valeur à rendre telle quelle dans `cursor` pour la page suivante, `null` à la dernière.

Le curseur ne s'interprète pas et sa forme peut changer d'une version à l'autre du serveur ; il n'ouvre rien par lui-même (la requête garde ses filtres et son contrôle d'accès). Un curseur abîmé, ou pris à une autre liste, répond `400 bad_request`. La pagination repose sur la clé de tri (instant et identifiant) de la dernière ligne lue, pas sur un décalage : une ligne ajoutée en tête entre deux pages n'en décale aucune autre, et deux lignes du même instant ne se perdent pas à la jointure. Ce n'est pas un instantané pour autant : une ligne dont la clé change entre deux pages (une personne revenue, dont la dernière visite avance) passe en tête et n'est pas relue, et une ligne validée en retard avec un instant déjà dépassé n'apparaît qu'à une nouvelle lecture depuis la première page.

Les totaux qui accompagnent une liste (`total`, `users`, `stored_bytes`) ne sont calculés que sur la première page ; les pages suivantes les donnent à `null`. Seul `insights/people` les redonne à chaque page.

| Liste | Ordre | `limit` |
|---|---|---|
| `GET /api/v1/projects/{project_id}/visitors` | dernière visite, de la plus récente à la plus ancienne | 1 à 200, 50 par défaut |
| `GET /api/v1/projects/{project_id}/visitors/{visitor_id}/events` | instant, du plus récent au plus ancien | 1 à 500, 100 par défaut |
| `GET /api/v1/projects/{project_id}/recordings` | début, du plus récent au plus ancien | 1 à 200, 50 par défaut |
| `GET /api/v1/projects/{project_id}/insights` | dernière modification, de la plus récente à la plus ancienne | 1 à 200, 50 par défaut |
| `POST /api/v1/projects/{project_id}/insights/people` | dernière visite, de la plus récente à la plus ancienne | 1 à 1 000, 50 par défaut |
| `GET /api/v1/projects/{project_id}/dashboards` | dernière modification, de la plus récente à la plus ancienne | 1 à 200, 50 par défaut |
| `GET /api/v1/projects/{project_id}/annotations` | date de la note, de la plus récente à la plus ancienne | 1 à 500, 100 par défaut |
| `GET /api/v1/orgs/{org_id}/audit` | instant, du plus récent au plus ancien | 1 à 200, 50 par défaut |
| `GET /api/v1/orgs/{org_id}/overview` | création du site, du plus récent au plus ancien | 1 à 100, 50 par défaut ; moins si la période est longue (10 000 journées de site par page) |

Les autres listes (projets, jetons, membres, objectifs, entonnoirs, accès du support) restent bornées par nature et ne sont pas paginées. Les rapports (répartitions, parcours) se bornent par leurs propres paramètres (`limit`, `depth`, `max_nodes`), et les analyses par leur définition ([limites](analyses.md#limites)).

## Formats

- Instants : RFC 3339 en UTC (`2026-12-05T10:11:12.123456Z`). Jours : `AAAA-MM-JJ`, dans le fuseau du projet.
- Identifiants des visiteurs et des visites : entiers de 63 bits, transmis en texte (la précision des nombres JavaScript ne suffit pas).
- Corps de requête : JSON, `Content-Type: application/json`, 64 Kio au plus (8 Mio pour l'import), reçu en 10 secondes au plus (60 pour l'import) : au-delà, `408`. Un JSON illisible reçoit `400` (`bad_request`), un JSON de forme inattendue `422` (`invalid_body`) ; le message reprend celui de l'analyseur, coupé à 200 caractères.
- Import (`POST /api/v1/projects/{project_id}/import`) : la permission est vérifiée avant la lecture du corps, puis le corps est lu ; un appel est analysé et écrit à la fois, les autres attendent leur tour jusqu'à 15 secondes, puis reçoivent `503` avec `Retry-After`. Un événement que la base refuse est écarté seul et compté dans `rejected` ; les autres sont écrits. Un appel est écrit par transactions de 1 000 à 5 000 événements, selon la table des verrous de PostgreSQL (`max_locks_per_transaction` : 1 280 avec la valeur par défaut, 5 000 avec `deploy/petit`) : interrompu, ses premières transactions restent écrites, et un nouvel envoi les compte dans `duplicates`. Les propriétés (`p`) ou les traits d'un événement de plus de 64 Kio de JSON sont abandonnés sans être lus, l'événement est gardé : le traceur n'en envoie jamais plus. Rien n'en est retenu, même ce qui aurait tenu après nettoyage : un `$set` est perdu, et un événement de pont Matomo (`outlink`, `download`) garde son nom brut. Les propriétés abandonnées sont comptées (`synalyse_ingest_rejected_total{reason="properties"}`) une fois l'appel écrit. Un appel dont un seul événement est de forme inattendue est refusé entier (`422`), avant toute écriture ; le message donne le rang de l'événement (à partir de 1), et sa ligne et sa colonne dans le texte de cet événement.

## Versions et dépréciation

Dans une version (`v1`), les changements restent compatibles : ajout d'une opération, d'une propriété de réponse, d'un paramètre ou d'un champ de requête facultatif, d'une valeur d'énumération dans une réponse. Un client ignore les propriétés qu'il ne connaît pas.

Un changement incompatible (propriété retirée ou renommée, sens modifié, paramètre devenu obligatoire, route retirée) ne se fait que dans une nouvelle version, servie à côté de l'ancienne sous `/api/v2/`. La politique :

- l'ancienne version reste servie **au moins douze mois** après la publication de la nouvelle ;
- pendant ce délai, ses réponses portent l'en-tête `Deprecation` (RFC 9745, date de la dépréciation, par exemple `Deprecation: @1798761600`), l'en-tête `Sunset` (RFC 8594, date de fin, par exemple `Sunset: Fri, 01 Jan 2028 00:00:00 GMT`) et un lien `Link: <…/docs/api.md>; rel="deprecation"` ;
- une opération retirée seule, dans une version encore servie, suit le même délai et porte les mêmes en-têtes ;
- la dépréciation et sa date de fin sont annoncées dans les notes de version ;
- après la date de fin, l'ancienne version répond `410 gone`.

Aucune opération n'est dépréciée aujourd'hui. L'ancien préfixe sans version, antérieur à toute version publiée, a été retiré sans délai.
