# Analyses

Une analyse répond à une question sur un site : combien de commandes par semaine, quelle part des visites arrive au paiement, combien de personnes reviennent. Elle se définit en JSON, se calcule à la demande, et s'enregistre pour être relue. La description exacte des champs et des réponses est dans [`openapi.json`](openapi.json) ; cette page dit ce qu'ils signifient. Plusieurs analyses se lisent ensemble dans un [tableau de bord](tableaux.md), et se montrent à quelqu'un sans compte par un [lien de partage](partage.md).

| Opération | Effet |
|---|---|
| `POST /api/v1/projects/{project_id}/insights/preview` | Calcule une définition sans l'enregistrer |
| `GET`, `POST /api/v1/projects/{project_id}/insights` | Liste, enregistre |
| `GET`, `PATCH`, `DELETE …/insights/{insight_id}` | Lit, modifie (`name`, `query` ou les deux), supprime |
| `GET …/insights/{insight_id}/report` | Calcule une analyse enregistrée |
| `POST …/insights/next?step=B` | Où vont ensuite ceux qui s'arrêtent à une étape d'un [entonnoir](#entonnoirs) |
| `POST …/insights/people` | [Les personnes](#les-personnes-derrière-un-nombre) que compte un nombre d'une analyse |
| `POST …/insights/contrast` | [Ce qui distingue](#entonnoirs) ceux qui vont au bout d'un entonnoir |
| `GET …/insights/catalog/events`, `…/properties`, `…/values` | Noms d'événements, de propriétés et valeurs que le site a envoyés, pour construire une définition |

## Six sortes d'analyse

`kind` dit laquelle :

- **`trends`**, tendances : une à dix séries dans le temps, leur valeur sur la période, et des formules entre elles ;
- **`stickiness`**, assiduité : combien de personnes ont fait un événement pendant un, deux, trois… pas de la période ;
- **`lifecycle`**, cycle de vie : à chaque pas, les personnes nouvelles (`new`), présentes aussi au pas d'avant (`returning`), revenues après une absence (`back`), et parties (`gone`, présentes au pas d'avant et plus à celui-ci). Une seule série ;
- **`funnel`**, entonnoir : combien franchissent une suite d'étapes, et où les autres s'arrêtent ([plus bas](#entonnoirs)) ;
- **`retention`**, rétention : parmi ceux qui viennent une première fois, combien reviennent un, deux, trois… pas plus tard ([plus bas](#rétention)) ;
- **`paths`**, parcours : les pages que l'on voit ou les événements que l'on fait l'un après l'autre ([plus bas](#parcours)).

`GET …/insights?kind=funnel` ne liste qu'une sorte.

L'assiduité, le cycle de vie, la rétention et les actifs glissants (`active_7d`, `active_30d`) ne comptent que des **personnes reconnues**, celles que le site a nommées par `identify`. L'empreinte d'un visiteur anonyme change chaque jour : il y compterait comme un nouveau venu à chaque visite.

Ces analyses, un entonnoir suivi d'une visite à l'autre et les mesures `visitors` et `per_visitor` d'une tendance savent compter des [groupes](groupes.md), des entreprises par exemple, à la place des personnes : `"group": "entreprise"`, sur la série, ou à la racine d'un entonnoir et d'une rétention.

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
| `first_ever` | personnes reconnues qui le font pour la première fois de toujours, au pas de cette première fois |
| `sum`, `avg`, `min`, `max`, `median`, `p75`, `p90`, `p95`, `p99` | calcul sur `property`, une propriété d'événement |

Une première fois de toujours se cherche dans tout ce que le site garde encore, avant la période aussi. Les conditions de la série disent ce qui compte (« une commande de plus de 100 € ») ; celles de l'analyse se vérifient ensuite, sur cette première fois. Pour tout le site, c'est une visite : la première de la personne, connue même quand son détail est effacé, ou la première qui remplit les conditions de la série, si elles ne portent que sur la visite ou la personne (« la première visite venue d'un téléphone »). Les conditions de l'analyse portent alors sur toute cette visite, dans une tendance comme dans un entonnoir ou une rétention.

Un calcul sur une propriété ne lit que les nombres, y compris écrits en texte avec une virgule (`"12,50"`). Les événements dont la valeur est donnée sans être un nombre sont comptés à part dans `unread`.

### Conditions

Une condition lit une propriété de l'événement (`event`), de sa page (`page` : `path`, `host`, `title`), de sa visite (`session` : `channel`, `referrer`, `utm_source`, `utm_medium`, `utm_campaign`, `device`, `browser`, `os`, `lang`, `country`, `region`, `city`, `entry`, `exit`) ou de la personne (`person`). `cohort` dit si la personne est dans une [cohorte](cohortes.md), dont `key` est le numéro : `in` ou `out`. `group` lit une propriété d'un [groupe](groupes.md), sous le nom `type:propriété`. Celles d'une série (`filters`) s'appliquent toutes ; celles de l'analyse (`where`) se rangent en groupes, réunis par `all` ou `any`. Trente au plus en tout.

- `is` et `is_not` comparent à l'identique, à une valeur ou à plusieurs ; la valeur vide désigne « non renseigné ». Les autres comparaisons ne regardent pas la casse.
- Une comparaison négative retient aussi ce qui n'a pas la propriété : « `plan` n'est pas `essai` » garde les événements sans `plan`.
- `gt`, `gte`, `lt`, `lte` et `between` comparent des nombres ; `before` et `after`, des dates `AAAA-MM-JJ`.
- `gt` et les autres lisent un nombre comme on l'écrit : `1200.5`, `1200,5` ou `1 200,5`.
- `matches` prend une expression régulière de 200 caractères au plus, sans référence arrière ni groupe spécial. Trop de répétitions l'une dans l'autre (`((a{99}){99}){9}`), ou de limites à la suite (`(\b|a){17}`), font refuser l'analyse : elles prendraient à la base une mémoire que tous les sites partagent. La limite vaut pour tous les motifs d'une analyse réunis.

### Répartition

`breakdown` trace une courbe par valeur, pour un à trois critères réunis. La **première série** choisit les valeurs montrées (dix par défaut, cinquante au plus), et les autres séries montrent les mêmes ; le reste est réuni dans une ligne où `rest` vaut `true`.

`bins`, de 2 à 20, range les nombres d'une propriété d'événement, de personne ou de groupe en tranches, à peu près autant remplies l'une que l'autre : `{"by": [{"on": "event", "key": "montant"}], "bins": 5}`. Leurs bornes sont des nombres ronds, à un huitième de part près, choisis d'après la première série et la période lue ; la période comparée garde les mêmes. Une tranche se nomme `10|20`, de 10 compris à 20 exclu ; `|10` est tout ce qui est en dessous, `20|` tout ce qui suit. Ce qui n'est pas un nombre est sous la valeur vide. Il y en a moins que demandé quand trop peu de nombres diffèrent, ou que l'un d'eux revient très souvent. Un entonnoir et une rétention se répartissent ainsi aussi.

### Heures de la semaine, étendue et répartition des valeurs

Une tendance donne une valeur par pas. `shape` lui fait montrer autre chose d'une seule série, sans formule ni comparaison :

| `shape` | Ce que donne la réponse | `math` |
|---|---|---|
| `hours` | `week` : une valeur pour chaque heure de chaque jour de la semaine, à l'heure du site | `total`, `visitors`, `sessions` |
| `box` | `boxes` : à chaque pas et sur la période, la plus petite valeur, le quart, la médiane, les trois quarts, la plus grande et la moyenne | un calcul sur `property`, `per_visitor`, `sessions` |
| `histogram` | `histogram` : combien de valeurs dans chaque tranche, toutes de même largeur | les mêmes |

- **Ce qui s'étale** est la propriété de chaque événement ; avec `per_visitor`, le nombre de fois de chaque personne reconnue ; avec `sessions`, celui de chaque visite. Le calcul choisi sur une propriété ne change rien : il est ramené à `avg`. Qui ne l'a jamais fait n'y est pas, plutôt que d'y compter pour zéro.
- **`hours`** compte chaque visite à l'heure où elle commence, avec tout ce qu'elle contient. `lived` dit combien de fois la période a connu chaque heure : cinq lundis et quatre mardis ne se comparent qu'en moyenne, ce que montre `look.figure` à `average`. Une heure que la période n'a pas connue vaut `null`.
- **`box`** est seule à se répartir et à avoir un pas. Avec `per_visitor`, l'étendue de la période compte les fois de toute la période, et non celles d'un pas.
- **`histogram`** met à part, à chaque bout, le centième le plus lointain, et au moins une valeur dès qu'il y en a vingt. Si elles sont loin des autres, une tranche sans borne (`from` ou `to` à `null`) les réunit : une seule commande géante n'écrase pas les autres.

### Affichage

`look` ne change que le dessin, jamais les nombres : `chart` (`line`, `bars`, `area`, `stacked`, `cumulative`, `number`, `totals`, `shares`, `slope`, `map`, `table`), l'unité, les repères, le lissage. `map` dessine une carte du monde : elle demande une répartition par `country`, sans autre critère, et ne montre que la première série ([les lieux](localisation.md)). `slope` relie d'un trait le premier au dernier pas entier de la période. `weekdays` ne dessine ni les samedis ni les dimanches, au pas du jour ; les totaux les comptent toujours.

### Formules

Quatre opérations, des parenthèses, des nombres et les lettres des séries : `(A-B)/A*100`. Une formule se calcule à chaque pas, pour chaque valeur de la répartition, et sur le total de la période. Une division par zéro n'a pas de résultat (`null`) : un taux de conversion n'est pas nul un jour sans visite. Son total est `null` aussi quand ses séries ne connaissent pas les mêmes jours, par exemple une page, dont le détail est effacé, et tout le site, dont les totaux restent.

### Période, pas et comparaison

`period` est un nom (`today`, `yesterday`, `7d`, `14d`, `30d`, `90d`, `month`, `last_month`, `12m`, `year`) ou deux dates, trois ans au plus. À la lecture, `period`, ou `from` et `to`, remplacent la période de la définition, et les filtres des autres rapports (`browser`, `page`…) s'ajoutent à ses conditions.

Sans `interval`, le serveur choisit : l'heure pour un jour, le jour jusqu'à un mois, la semaine jusqu'à six mois, puis le mois. Un entonnoir prend des pas plus larges, un taux demandant du monde : le jour jusqu'à quatorze jours, la semaine jusqu'à quatre-vingt-douze, puis le mois ; jamais l'heure, qui devient le jour. Une rétention garde le sien. `incomplete` donne les pas entamés.

`compare` ajoute la période d'avant (`previous`) ou la même un an plus tôt (`year`). Les pas se répondent un à un : un mois se compare à un mois, des semaines entières à des semaines entières. Une période en cours se compare à la précédente **arrêtée à la même heure** (`until`). Une journée archivée ne se coupe pas : si la comparaison devait s'arrêter au milieu d'une telle journée, son total est `null`.

## Entonnoirs

```json
{
  "kind": "funnel",
  "series": [
    { "id": "A", "page": "/" },
    { "id": "B", "events": ["$pageview"], "label": "Fiche produit",
      "filters": [{ "on": "page", "key": "path", "op": "starts_with", "values": ["/produits/"] }] },
    { "id": "C", "events": ["Commande"] }
  ],
  "across": "visitor", "order": "loose", "window": { "n": 14, "unit": "day" },
  "exclude": [{ "what": { "events": ["Remboursement"] }, "after": "A", "before": "C" }],
  "breakdown": { "by": [{ "on": "session", "key": "device" }] }, "attribution": "first",
  "timing": { "from": "A", "to": "C" },
  "period": "30d", "look": { "chart": "steps" }
}
```

Une étape est une série sans calcul : une page, des événements, un objectif, ou n'importe quelle action, avec ses conditions. De deux à douze étapes. Avec `"math": "first_ever"`, elle ne compte que faite pour la première fois de toujours, par une personne reconnue : « de sa toute première visite à sa première commande ».

- **`across`** dit qui doit aller au bout : une même visite (`visit`, par défaut), ou une même personne d'une visite à l'autre (`visitor`). Seules les personnes reconnues se suivent ainsi ; les anonymes qui ont fait la première étape sont comptés à part, dans `unknown_visitors`.
- **`order`** : dans l'ordre, avec autre chose permis entre deux étapes (`loose`) ; à la suite, chaque étape étant l'action qui suit la précédente (`strict`) ; dans n'importe quel ordre (`any`, huit étapes au plus). Sans ordre, `reached` donne combien ont fait au moins une étape, deux, trois…
- **`window`**, le délai pour aller au bout après la première étape, de 90 jours au plus : quatorze jours pour une personne, toute la visite pour une visite. La suite compte même si elle a lieu après la période, jamais après l'instant du calcul. `running` dit combien ne sont pas au bout mais en ont encore le temps depuis leur dernière entrée, et `settled` donne les étapes sans les entrées dont le délai court : qui est entré il y a un mois et hier compte dans les deux.
- **`exclude`** fait sortir de l'entonnoir, première étape et évolution comprises, qui fait `what` entre deux étapes. `excluded` les compte. Demande l'ordre `loose`.
- **Les conditions de l'analyse** (`where`) choisissent la visite où l'on entre. Une condition de page ou d'événement est remplie dès qu'un événement de cette visite la remplit ; négative, si aucun ne la contredit. Pour ne garder que certains événements, mettez la condition sur l'étape.

**Chacun compte une fois.** Quelqu'un peut commencer plusieurs fois : on retient le chemin qui va le plus loin, puis celui qui finit le premier, puis celui qui part le plus tard. Les durées (`median`, `average`, `durations`) sont celles de ce chemin. L'évolution, elle, range chaque départ au pas où il a lieu : `entered` et `converted` peuvent compter une même personne dans plusieurs pas, une fois dans chacun. Le taux d'un pas est `null` sous cinq entrées.

Deux événements du même instant, fréquents après un import à la seconde, se répartissent entre les étapes au mieux : rien ne dit lequel est venu d'abord.

**Répartition.** `attribution` dit d'où vient la valeur : de la première étape où elle est renseignée (`first`), de la dernière (`last`), d'une étape choisie (`step`, avec `at`), ou de toutes à la fois (`every` : une étape d'une autre valeur ne compte pas). Une propriété qui n'existe qu'à une étape tardive ne se connaît que chez ceux qui l'atteignent : le taux de ses valeurs est alors trop haut. `valued_at` dit combien tiennent leur valeur de chaque étape. Les valeurs montrées sont celles qui comptent le plus d'entrées ; les autres sont réunies, sauf avec `every`, où une même personne peut compter sous plusieurs : `more_values` dit alors que la liste est coupée. Une personne revenue sous une autre valeur entre aussi dans l'évolution de celle-ci : une ligne peut avoir des `entered` et aucune étape franchie.

**Où vont-ils ensuite ?** `insights/next` prend la même définition et la lettre d'une étape, sauf la dernière. Parmi ceux qui s'y arrêtent, il donne les cinq pages les plus vues juste après dans la même visite, `others` pour le reste, et `left`, ceux dont la visite finit sans autre page. Sans ordre, une lettre désigne un nombre d'étapes faites : la première, ceux qui n'en ont fait qu'une. Fermé sur un site mesuré sans bandeau : la réponse dépend de l'étape suivante, et y mettre une page que presque personne n'a vue la trahirait.

**Qu'est-ce qui distingue ceux qui vont au bout ?** `insights/contrast` compare ceux qui finissent à ceux qui s'arrêtent en chemin.

    POST /api/v1/projects/{id}/insights/contrast
    { "query": { "kind": "funnel", "series": [{ "page": "/panier" }, { "events": ["Commande"] }] }, "among": "actions" }

- **`among`** dit ce qu'on compare : les pages vues et les événements faits en chemin (`actions`, par défaut), la visite où l'on entre (`visit` : canal, campagne, appareil, langue, pays, page d'entrée…), les propriétés des personnes reconnues (`person`), ou celles d'un événement fait en chemin (`event`, que nomme le champ `event`).
- **« En chemin »** va de l'entrée à la dernière étape ; pour qui s'arrête avant, à la fin de sa visite ou de son délai (`window`). Avec un délai, ceux qui ne l'ont pas encore eu en entier ne se comparent pas, même déjà au bout : on ne connaîtrait d'eux que les plus rapides. `recent` les compte. Une page que tout le monde voit en partant y paraît donc plus fréquente chez ceux qui s'arrêtent. Ce qui remplit une étape de l'entonnoir ne se compare pas.
- **Chaque ligne** donne combien l'ont, parmi les `done` qui vont au bout et les `lost` qui s'arrêtent. Les cinquante plus grands écarts sont rendus, au plus. Quand deux valeurs d'un trait de la visite ou de la personne se partagent tout le monde, une seule est rendue : l'autre est son reste.
- **Seuls sortent les écarts d'au moins deux points que le hasard ne donnerait pas une fois sur mille** (test exact de Fisher). Quand on compare plus de cinquante choses, le seuil se resserre : moins d'une lecture sur vingt en montre une par erreur. `compared` dit combien l'ont été : les deux mille plus courantes, vues chez dix visites ou personnes au moins. Sous dix d'un côté, rien ne se compare.
- Un écart n'est pas une cause : ceux qui lisent la page des tarifs voulaient peut-être déjà acheter.

La répartition de l'entonnoir n'y compte pas. Fermé sur un site mesuré sans bandeau.

**Les routes `/funnels`** restent servies, avec leurs propres entonnoirs : par visite, dans l'ordre, sans délai. À la version 0.4.0, ceux qui existaient ont été copiés en analyses, sous le même numéro. Depuis, les deux listes vivent chacune de leur côté, et l'interface ne montre que les analyses. Un nom qui finit par « (à revoir) » signale une copie qui ne compte peut-être plus la même chose :

- une étape qui visait des événements par une partie de leur nom est devenue la liste des vingt noms les plus reçus dans les 90 jours précédents ;
- un motif que les analyses n'admettent pas est resté tel quel : l'analyse dit pourquoi, et ne se calcule pas ;
- un motif qui répète un nombre de fois donné (`{2,5}`) est peut-être refusé par les analyses, ou lu autrement ;
- sur un site mesuré sans bandeau, une page reçue sous deux adresses, avec et sans « / » à la fin, n'en garde qu'une, la plus suivie. De même pour `download` et `$download`, `outlink` et `$outlink`.

Sans que le nom le dise, une adresse comparée en partie ne regarde plus les majuscules, comme toutes les conditions d'analyse.

## Rétention

```json
{
  "kind": "retention",
  "series": [
    { "id": "A", "events": ["Commande"] },
    { "id": "B", "events": ["Commande"] }
  ],
  "start": "first_ever", "interval": "month", "steps": 12,
  "breakdown": { "by": [{ "on": "session", "key": "channel" }], "limit": 5 },
  "period": "12m"
}
```

La première série est le **départ**, la seconde le **retour**, chacune avec ses conditions et sans calcul. Sans la seconde, toute nouvelle visite est un retour.

- **`start`** dit quel départ compte : le premier de la période (`first_in_period`, par défaut), le premier de toujours s'il a lieu pendant la période (`first_ever`), ou tous (`recurring` : une personne est dans la cohorte de chaque pas où elle part).
- **`interval`** : le jour, la semaine (par défaut) ou le mois. Il fait partie de la question : lire une autre période ne le change pas. **`steps`**, les pas suivis après le départ : 14 jours, 8 semaines ou 12 mois si rien n'est dit, 31 au plus. Ils se lisent aussi après la période.
- **`cumulative`** compte à chaque pas qui revient à ce pas ou plus tard, jusqu'au dernier montré.
- **`against`** rapporte ceux qui reviennent à toute la cohorte (`start`), ou à ceux qui sont revenus au pas d'avant (`previous`).
- **`average`** : chaque personne pèse autant (`weighted`), ou chaque cohorte (`simple`).
- **Les conditions de l'analyse** (`where`) choisissent la visite du départ, comme dans un entonnoir ; celles du retour se mettent sur sa série. Avec `first_in_period` et `recurring`, elles se vérifient avant de choisir le départ ; avec `first_ever`, après : le premier de toujours reste le même, et ne compte que s'il les remplit.

**La réponse.** `retention.cohorts` donne le début de chaque cohorte, une par pas de la période, prise en pas entiers : la première commence avec le sien, et la dernière va au bout du sien, ou jusqu'à aujourd'hui. Dans `retention.lines`, l'ensemble vient d'abord, puis une ligne par valeur de la répartition, lue au départ, et le reste. `sizes` donne l'effectif de chaque cohorte, et `returned` ceux qui reviennent, pas après pas. La première case est le pas du départ lui-même : ceux qui font le retour après lui, avant le pas suivant.

**Une case est finie quand son pas l'est.** `done` dit combien de cases de chaque cohorte le sont ; les suivantes sont en cours, ou `null` si leur pas n'a pas commencé. La moyenne (`rates`, en pour cent) ne compte que les cases finies : une semaine à peine commencée la ferait baisser. Un cumul attend la fin du dernier pas montré, puisque chaque retour peut encore l'augmenter.

**Qui est suivi.** Les personnes reconnues seulement ; `unknown_visitors` compte les anonymes qui ont fait le départ. Un geste compte au pas où commence sa visite, et un retour a toujours lieu après le départ, à l'instant près. « Toute nouvelle visite » en demande une autre, même quand ses conditions portent sur une page ou un événement : continuer la même n'est pas revenir. Une page vue, un événement ou un objectif, eux, peuvent suivre le départ dans la même visite.

**Le premier de toujours** se cherche dans ce que le site garde encore. Quand le départ est n'importe quelle visite, il est écrit sur la fiche de chacun, et reste juste après l'effacement du détail. Pour un geste précis, qui l'a fait avant `detail_from` passe pour nouveau.

La route `/retention` reste servie, inchangée ; l'interface ne montre que les analyses.

## Parcours

```json
{
  "kind": "paths",
  "through": "all",
  "start": { "page": "/" }, "end": { "event": "Commande" },
  "groups": ["/produit/*"], "exclude": [{ "page": "/cookies" }],
  "depth": 6, "nodes": 8,
  "period": "30d", "look": { "chart": "flow" }
}
```

La plus courte, `{"kind": "paths"}`, montre les pages vues depuis l'arrivée sur le site.

- **`through`** dit ce qui s'enchaîne : les pages (`pages`, par défaut), les événements (`events`), ou les deux (`all`).
- **`start`** ne suit que les visites qui y passent, à partir de la première fois. **`end`**, celles qui y arrivent, jusqu'à la première fois. Ils se voient toujours, même un événement parmi des pages. Avec `end` seul, les étapes se comptent en remontant : on lit ce qui y mène. Avec les deux, l'arrivée se cherche après le départ (recharger la page de départ n'est pas y revenir), et un chemin trop long se raccourcit au milieu (`more`).
- **`groups`** réunit des pages sous un même nom : dans `/produit/*`, `*` remplace n'importe quoi, et un motif ignore la casse. Une page va au premier motif qui la prend ; plusieurs de suite n'y font qu'une étape. `start`, `end` et `exclude` acceptent aussi un motif.
- **`exclude`** passe sous silence : ce qui vient avant et ce qui vient après se suivent alors.
- **`depth`**, les étapes montrées (5 par défaut, 20 au plus) ; **`nodes`**, ce qui est nommé à chacune (6 par défaut, 15 au plus). Le reste est réuni dans `others`.
- **`funnel`** suit ceux d'un entonnoir : `of` est sa définition, `step` la lettre d'une étape, et `side` dit quoi montrer : ce qui y mène (`before`), ce qui la sépare de l'étape d'avant (`between`), ce qui la suit (`after`), ou ce que font ceux qui s'arrêtent là (`stopped`). Il remplace `start`, `end` et `where`. Dans un entonnoir sans ordre, `step` dit la combientième étape est franchie, `A` pour la première ; la réponse nomme celle que c'était.
- **`look`** : un diagramme (`flow`) ou un tableau (`table`), et les passages dessinés, d'au moins `least` visites ou d'au plus `most`.

**La réponse.** `paths.followed` compte les parcours suivis, et `visits` les visites de la période qui remplissent les conditions (`null` autour d'un entonnoir). `levels` donne chaque étape dans l'ordre du temps, avec ce qu'on y trouve (`on` : `page`, `event`, `step` pour une étape d'entonnoir, `others` ou `more`) et combien de visites y sont. `links` donne les passages : `from` et `to` sont des rangs dans deux étapes voisines, `null` quand la visite commence ou finit là, et `average` les secondes de l'une à l'autre.

Un parcours tient dans une visite, sauf entre deux étapes d'un entonnoir qui suit des personnes : il va alors d'une visite à l'autre. Recharger une page ne compte pas pour une étape ; y revenir plus tard, si, comme refaire un événement. Une page revient donc à plusieurs étapes, comptée à chacune. Ce qui a lieu au même instant qu'une étape d'entonnoir passe après elle.

La route `GET …/paths` reste servie, avec les mêmes nombres ; l'interface ne montre que les analyses.

## Les personnes derrière un nombre

    POST /api/v1/projects/{id}/insights/people?limit=50
    { "query": { "kind": "funnel", "series": [{ "page": "/panier" }, { "events": ["Commande"] }], "period": "30d" },
      "point": { "id": "A", "missed": true } }

`query` est une définition d'analyse ; `point` dit lequel de ses nombres on ouvre, avec les mots de la réponse :

| Analyse | `id` | `at` | Autres |
|---|---|---|---|
| Tendances | la série, pas un calcul | un pas de `axis`, ou toute la période | `labels` |
| … heures de la semaine | | le jour, 1 pour lundi, et l'heure : `2T14`, obligatoire | |
| … répartition des valeurs | | une tranche : `10\|20`, obligatoire | |
| Assiduité | la série | le nombre de pas, obligatoire | |
| Cycle de vie | `new`, `returning`, `back`, `gone` | un pas, ou toute la période | |
| Entonnoir | l'étape | le pas de l'entrée, ou toute la période | `labels` ; `missed` : ceux qui s'arrêtent là |
| Rétention | | une cohorte, obligatoire | `labels` ; `step` : les pas depuis le départ ; `missed` : ceux qui ne reviennent pas à ce pas |
| Parcours | | | `step` : la distance au départ, ou à l'arrivée quand elle seule est donnée (seul, ceux qui vont jusque-là) ; `stage` : ce qu'on y trouve, `{"page": …}`, `{"event": …}` ou `{"step": "B"}` pour une étape d'entonnoir ; `next` : ce qui vient aussitôt après ; `missed` : la visite finit là. Ces trois-là demandent `step`, et les deux derniers une étape dont la suite se montre |

- Un champ de `point` sans objet pour l'analyse est refusé (`400`) : ignoré, il ouvrirait un autre nombre.
- `people` va de la personne vue le plus récemment à la plus ancienne, avec ses propriétés, ses visites et ses enregistrements ; `next_cursor` donne la suite, jusqu'à mille à la fois.
- `total` compte les personnes reconnues de toutes les pages. `anonymous` compte les visiteurs que ce nombre réunit aussi et qui ne se consultent pas un à un : les anonymes, dont l'empreinte change chaque jour, et les personnes effacées depuis.
- `detailed_from` est donné quand ce nombre lit des jours d'avant le premier encore détaillé : qui n'est venu qu'alors n'y est pas. D'un nombre inconnu (`null`), la liste est vide.
- La liste se recalcule à chaque lecture et ne reste pas en mémoire. Elle demande le droit de voir les personnes, n'est jamais montrée par un lien de partage, et reste fermée sur un site mesuré sans bandeau.

À l'écran, « Voir les personnes » ouvre cette liste sous une analyse ; un point du graphique, une case de cohorte ou « Voir qui s'arrête là » l'ouvrent déjà réglée.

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

Restent ouverts : les tendances sur tout le site, des événements, une page ou un objectif, comptées en nombre de fois, en visiteurs ou en visites, avec les formules et la comparaison ; les entonnoirs par visite, dans l'ordre, dont chaque étape est une page, un événement ou un objectif ; et les parcours d'une page à l'autre, depuis l'arrivée, à partir d'une page ou jusqu'à une page. Le pas le plus fin est le jour, et la période comparée est lue entière. Une série y compte un seul événement : réuni aux pages vues, un événement rare se devinerait à l'arrondi de leur somme. Une formule additionne ce que chacune montre déjà.

Sont fermés (`403`) : les conditions, les répartitions, les autres calculs, les heures de la semaine, l'étendue et la répartition des valeurs, l'assiduité, le cycle de vie, la rétention, et, dans un entonnoir, le suivi d'une personne, le délai, les autres ordres, les exclusions, les durées entre deux étapes choisies et « Où vont-ils ensuite ? » ; dans un parcours, les événements, les motifs, les exclusions, deux bouts à la fois, le nombre de pages nommées à chaque étape et le suivi d'un entonnoir ; et le catalogue des propriétés et des valeurs. Une telle définition ne se calcule pas et ne s'enregistre pas.

Les nombres sont à la dizaine, et nuls sous cinq visiteurs, sauf ceux que l'audience montre aussi exacts : visites, visiteurs et pages vues de tout le site. Le nombre total d'événements est fait des pages vues, exactes, et des autres tels que leur liste les montre. Voir [Mesurer sans bandeau](sans-bandeau.md).

## Limites

- Dix séries, ou douze étapes, vingt événements par série, cinq formules, cinquante valeurs de répartition.
- Quarante mille points par réponse et trente secondes de calcul ; trois cent mille visites arrêtées pour « Où vont-ils ensuite ? » et pour un parcours autour d'un entonnoir, trois cent mille entrées pour ce qui distingue ceux qui vont au bout, un million de visiteurs pour une liste de personnes, et environ cent mille pages ou événements différents dans un parcours, moins si leurs adresses sont longues. Au-delà, `503` avec le code `too_heavy`. La même demande échouerait encore ; réduisez la période, la répartition ou le nombre de séries.
- Quelques analyses se calculent à la fois, les autres attendent dix secondes au plus avant un `503` avec `Retry-After`.
- Une réponse est gardée une minute, et dix minutes si sa période est close. `refresh=true` la refait ; `computed_at` dit quand elle a été calculée.
