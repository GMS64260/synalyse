# Analyses

Une analyse répond à une question sur un site : combien de commandes par semaine, quelle part des visites arrive au paiement, combien de personnes reviennent. Elle se définit en JSON, se calcule à la demande, et s'enregistre pour être relue. La description exacte des champs et des réponses est dans [`openapi.json`](openapi.json) ; cette page dit ce qu'ils signifient. Plusieurs analyses se lisent ensemble dans un [tableau de bord](tableaux.md), et se montrent à quelqu'un sans compte par un [lien de partage](partage.md).

| Opération | Effet |
|---|---|
| `POST /api/v1/projects/{project_id}/insights/preview` | Calcule une définition sans l'enregistrer |
| `GET`, `POST /api/v1/projects/{project_id}/insights` | Liste, enregistre |
| `GET`, `PATCH`, `DELETE …/insights/{insight_id}` | Lit, modifie (`name`, `query` ou les deux), supprime |
| `GET …/insights/{insight_id}/report` | Calcule une analyse enregistrée |
| `GET …/insights/catalog/events`, `…/properties`, `…/values` | Noms d'événements, de propriétés et valeurs que le site a envoyés, pour construire une définition |

## Trois sortes d'analyse

`kind` dit laquelle :

- **`trends`**, tendances : une à dix séries dans le temps, leur valeur sur la période, et des formules entre elles ;
- **`stickiness`**, assiduité : combien de personnes ont fait un événement pendant un, deux, trois… pas de la période ;
- **`lifecycle`**, cycle de vie : à chaque pas, les personnes nouvelles (`new`), présentes aussi au pas d'avant (`returning`), revenues après une absence (`back`), et parties (`gone`, présentes au pas d'avant et plus à celui-ci). Une seule série.

L'assiduité, le cycle de vie et les actifs glissants (`active_7d`, `active_30d`) ne comptent que des **personnes reconnues**, celles que le site a nommées par `identify`. L'empreinte d'un visiteur anonyme change chaque jour : il y compterait comme un nouveau venu à chaque visite.

## Une définition complète

```json
{
  "kind": "trends",
  "series": [
    { "id": "A", "events": ["Commande", "Abonnement"], "math": "sum",
      "property": { "on": "event", "key": "montant" }, "label": "Ventes",
      "filters": [{ "on": "event", "key": "plan", "op": "is_not", "values": ["essai", ""] }] },
    { "id": "C", "goal": 12, "math": "visitors" },
    { "id": "D", "page": "/contact", "math": "sessions" }
  ],
  "interval": "week",
  "where": { "match": "any", "groups": [
    { "match": "all", "filters": [
      { "on": "session", "key": "device", "op": "is", "values": ["2"] },
      { "on": "page", "key": "path", "op": "starts_with", "values": ["/blog/"] }
    ] },
    { "match": "all", "filters": [{ "on": "person", "key": "plan", "op": "set" }] }
  ] },
  "breakdown": { "by": [{ "on": "session", "key": "utm_campaign" }], "limit": 5 },
  "formulas": [{ "id": "F1", "expr": "C/D*100", "label": "Conversion" }],
  "compare": "previous",
  "period": { "from": "2026-01-01", "to": "2026-03-31" },
  "look": { "chart": "bars", "format": "euro", "decimals": 2, "suffix": "HT",
            "targets": [{ "label": "Objectif", "value": 5000 }], "figure": "average", "smooth": 7, "values": true }
}
```

La plus courte est `{"kind": "trends", "series": [{}]}` : tous les événements du site, sur trente jours.

Un champ inconnu est refusé (`422`), pour qu'une option ne se perde jamais en silence. Une analyse enregistrée par une version plus récente de Synalyse, avec un champ que ce serveur ne connaît pas, répond `409` : elle reste dans la liste et peut se supprimer.

### Séries

Une série compte des événements (`events`, l'un ou l'autre ; `$pageview` est une page vue), une page (`page`, son chemin exact), un objectif (`goal`), ou tout le site si aucun des trois n'est donné. Sa lettre, `A` à `Z`, est donnée par le serveur si elle manque, et ne passe jamais à une autre série.

| `math` | Ce que vaut la série |
|---|---|
| `total` (par défaut) | nombre d'événements |
| `visitors` | visiteurs différents |
| `sessions` | visites où l'événement a eu lieu |
| `per_visitor` | événements par visiteur |
| `active_7d`, `active_30d` | personnes reconnues, actives dans les 7 ou 30 jours qui finissent chaque jour ; à la semaine ou au mois, la valeur du dernier jour |
| `sum`, `avg`, `min`, `max`, `median`, `p75`, `p90`, `p95`, `p99` | calcul sur `property`, une propriété d'événement |

Un calcul sur une propriété ne lit que les nombres, y compris écrits en texte avec une virgule (`"12,50"`). Les événements dont la valeur est donnée sans être un nombre sont comptés à part dans `unread`.

### Conditions

Une condition lit une propriété de l'événement (`event`), de sa page (`page` : `path`, `host`, `title`), de sa visite (`session` : `channel`, `referrer`, `utm_source`, `utm_medium`, `utm_campaign`, `device`, `browser`, `os`, `lang`, `entry`, `exit`) ou de la personne (`person`). Celles d'une série (`filters`) s'appliquent toutes ; celles de l'analyse (`where`) se rangent en groupes, réunis par `all` ou `any`. Trente au plus en tout.

- `is` et `is_not` comparent à l'identique, à une valeur ou à plusieurs ; la valeur vide désigne « non renseigné ». Les autres comparaisons ne regardent pas la casse.
- Une comparaison négative retient aussi ce qui n'a pas la propriété : « `plan` n'est pas `essai` » garde les événements sans `plan`.
- `gt`, `gte`, `lt`, `lte` et `between` comparent des nombres ; `before` et `after`, des dates `AAAA-MM-JJ`.
- `gt` et les autres lisent un nombre comme on l'écrit : `1200.5`, `1200,5` ou `1 200,5`.
- `matches` prend une expression régulière de 200 caractères au plus, sans référence arrière ni groupe spécial. Trop de répétitions l'une dans l'autre (`((a{99}){99}){9}`), ou de limites à la suite (`(\b|a){17}`), font refuser l'analyse : elles prendraient à la base une mémoire que tous les sites partagent. La limite vaut pour tous les motifs d'une analyse réunis.

### Répartition

`breakdown` trace une courbe par valeur, pour un à trois critères réunis. La **première série** choisit les valeurs montrées (dix par défaut, cinquante au plus), et les autres séries montrent les mêmes ; le reste est réuni dans une ligne où `rest` vaut `true`.

### Formules

Quatre opérations, des parenthèses, des nombres et les lettres des séries : `(A-B)/A*100`. Une formule se calcule à chaque pas, pour chaque valeur de la répartition, et sur le total de la période. Une division par zéro n'a pas de résultat (`null`) : un taux de conversion n'est pas nul un jour sans visite. Son total est `null` aussi quand ses séries ne connaissent pas les mêmes jours, par exemple une page, dont le détail est effacé, et tout le site, dont les totaux restent.

### Période, pas et comparaison

`period` est un nom (`today`, `yesterday`, `7d`, `14d`, `30d`, `90d`, `month`, `last_month`, `12m`, `year`) ou deux dates, trois ans au plus. À la lecture, `period`, ou `from` et `to`, remplacent la période de la définition, et les filtres des autres rapports (`browser`, `page`…) s'ajoutent à ses conditions.

Sans `interval`, le serveur choisit : l'heure pour un jour, le jour jusqu'à un mois, la semaine jusqu'à six mois, puis le mois. `incomplete` donne les pas entamés.

`compare` ajoute la période d'avant (`previous`) ou la même un an plus tôt (`year`). Les pas se répondent un à un : un mois se compare à un mois, des semaines entières à des semaines entières. Une période en cours se compare à la précédente **arrêtée à la même heure** (`until`). Une journée archivée ne se coupe pas : si la comparaison devait s'arrêter au milieu d'une telle journée, son total est `null`.

## Ce que disent les nombres

- **Une visite compte au moment où elle commence**, avec tout ce qu'elle contient. Une commande passée à 0 h 05 dans une visite commencée à 23 h 50 est donc rangée la veille, comme dans l'audience et les objectifs : les trois rapports donnent le même nombre.
- **Le total n'est pas la somme des pas** pour des visiteurs ou une moyenne : il est calculé à part, sur toute la période. `adds` dit si les valeurs d'une ligne s'additionnent. Celui d'un cycle de vie compte des personnes différentes : qui est parti trois fois compte pour un.
- **`null` veut dire « on ne sait pas »**, et zéro « rien n'a eu lieu ». Un pas est `null` avant le premier jour mesuré, s'il n'a pas encore commencé, pour une moyenne sans événement, ou quand le détail du jour a été effacé. `gone` l'est aussi au dernier pas, tant que la période ne le couvre pas en entier : qui n'est pas encore venu cette semaine n'est pas parti.
- **Après la durée de conservation**, seuls restent les totaux du site : visites, visiteurs, événements et pages vues, sans condition ni répartition. Les visiteurs de plusieurs jours sont alors additionnés, donc majorés (`estimated`, donné aussi pour la période comparée : l'écart de deux maximums ne dit rien). Une journée archivée n'a plus d'heures : au pas de l'heure, elle ne compte que dans le total. `detail_from` donne le premier jour encore détaillé.

## Notes datées

Une mise en ligne, une campagne, une panne : une note écrite ce jour-là explique plus tard un pic ou un creux. Elle se lit sous les graphiques qui suivent des dates, dans l'audience, les analyses et les tableaux de bord.

    POST /api/v1/projects/{id}/annotations
    { "at": "2026-12-10T14:30", "text": "Panne du paiement, 40 minutes", "insight_id": null }

- `at` est **à l'heure du site** : un jour entier (`2026-12-10`) ou une minute. Changer le fuseau du site ne déplace pas ses notes.
- Sans `insight_id`, elle se montre sur tous les graphiques du site ; avec, sur cette seule analyse, et disparaît avec elle.
- `GET …/annotations?from=…&to=…&insight=…` donne celles d'une période, de la plus récente à la plus ancienne ; `insight` garde les notes que cette analyse montre, les siennes et celles du site. `PUT` remplace une note en entier.
- Une note supprimée l'est vraiment, texte compris. Le journal d'activité ne garde que sa date et son analyse. Elle peut faire 400 caractères ; ce n'est pas l'endroit où nommer un client.

## Droits

Lire et calculer demande le droit de lire les rapports ; enregistrer, modifier et supprimer, celui de gérer les objectifs, les entonnoirs et les analyses, notes comprises (à partir du rôle de membre ; un jeton `read` ne l'a pas).

Une définition qui lit une valeur choisie par le site (propriété d'événement ou de personne, titre de page) peut nommer quelqu'un. L'enregistrer ou la calculer demande donc **le droit de voir les personnes**. Sans lui, l'analyse reste dans la liste, avec `query` à `null` et `restricted` à `true`. Le journal d'activité garde le nom des propriétés utilisées, jamais la valeur d'une condition ni une empreinte qui permettrait de la vérifier. Un jeton ne voit pas qui a créé l'analyse.

## Site mesuré sans bandeau

Restent ouverts : les tendances sur tout le site, des événements, une page ou un objectif, comptées en nombre de fois, en visiteurs ou en visites, avec les formules et la comparaison. Le pas le plus fin est le jour, et la période comparée est lue entière. Une série y compte un seul événement : réuni aux pages vues, un événement rare se devinerait à l'arrondi de leur somme. Une formule additionne ce que chacune montre déjà.

Sont fermés (`403`) : les conditions, les répartitions, les autres calculs, l'assiduité, le cycle de vie, et le catalogue des propriétés et des valeurs. Une telle définition ne se calcule pas et ne s'enregistre pas.

Les nombres sont à la dizaine, et nuls sous cinq visiteurs, sauf ceux que l'audience montre aussi exacts : visites, visiteurs et pages vues de tout le site. Le nombre total d'événements est fait des pages vues, exactes, et des autres tels que leur liste les montre. Voir [Mesurer sans bandeau](sans-bandeau.md).

## Limites

- Dix séries, vingt événements par série, cinq formules, cinquante valeurs de répartition.
- Quarante mille points par réponse et trente secondes de calcul : au-delà, `503` avec le code `too_heavy`. La même demande échouerait encore ; réduisez la période, la répartition ou le nombre de séries.
- Quelques analyses se calculent à la fois, les autres attendent dix secondes au plus avant un `503` avec `Retry-After`.
- Une réponse est gardée une minute, et dix minutes si sa période est close. `refresh=true` la refait ; `computed_at` dit quand elle a été calculée.
