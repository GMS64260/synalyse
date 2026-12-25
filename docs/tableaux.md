# Tableaux de bord

Un tableau de bord réunit des [analyses](analyses.md) enregistrées, des textes et des liens. Il appartient à un site, et peut montrer les analyses de tous les sites de la même organisation : une agence y suit ses clients côte à côte. La description exacte des champs et des réponses est dans [`openapi.json`](openapi.json) ; cette page dit ce qu'ils signifient. Pour le montrer à quelqu'un sans compte : [liens de partage](partage.md).

| Opération | Effet |
|---|---|
| `GET`, `POST /api/v1/projects/{project_id}/dashboards` | Liste, enregistre |
| `GET`, `PATCH`, `DELETE …/dashboards/{dashboard_id}` | Lit, modifie, supprime |
| `POST …/dashboards/{dashboard_id}/tiles/{tile_id}/report` | Calcule l'analyse d'une tuile |

## Un exemple complet

```json
{
  "name": "Ventes",
  "content": {
    "settings": { "period": "30d", "filters": [{ "on": "session", "key": "device", "op": "is", "values": ["2"] }] },
    "tabs": false,
    "groups": [
      { "name": "Ce mois-ci", "tiles": [
        { "id": "visites", "width": 4, "height": "medium", "insight": 12 },
        { "id": "annee", "width": 2, "insight": 12, "own": { "period": "12m", "interval": "month", "alone": true } },
        { "id": "note", "width": 6, "height": "small", "text": "Les **soldes** commencent le 7." },
        { "id": "boutique", "width": 2, "height": "small", "link": { "label": "Ouvrir la boutique", "url": "https://exemple.fr" } }
      ] }
    ]
  }
}
```

- **Groupes** : vingt au plus, repliables, ou montrés un à la fois par onglets (`tabs`). **Tuiles** : cinquante au plus, dans l'ordre où elles se lisent.
- **`width`**, en sixièmes de la page : 2, 3, 4 ou 6. **`height`** : `small`, `medium` ou `large`. Sur un écran étroit, les tuiles s'élargissent d'elles-mêmes.
- Une tuile montre **une analyse** (`insight`), **un texte** (`text`, en Markdown simple : titres, listes, gras, italique, code, liens ; jamais de HTML) ou **un lien** (`link`, en `https://`, `http://` ou `mailto:`).
- Les identifiants de groupe et de tuile qui manquent sont donnés par le serveur.

Un tableau tient dans 48 Kio, et une analyse n'y est jamais recopiée : la modifier la change dans tous les tableaux qui la montrent. Le champ `dashboards` d'une analyse dit combien.

## Réglages communs et réglages d'une tuile

`settings` vaut pour toutes les analyses du tableau, `own` pour une seule tuile. Rien de tout cela ne modifie l'analyse.

- **Période** : celle de la tuile, sinon celle du tableau, sinon celle de l'analyse. Remplacée sans `interval`, elle prend le découpage qui donne une courbe lisible. Une rétention garde toujours le sien, qui fait partie de sa question : `interval` y est sans effet.
- **Conditions** : dix au plus de chaque côté, **toutes exigées, en plus** de celles de l'analyse, même si celle-ci se contente d'une condition parmi plusieurs. Une condition de la tuile remplace celle du tableau qui porte sur la même propriété ; `alone` laisse de côté toutes celles du tableau. Une [cohorte](cohortes.md) est d'un seul site : dans les conditions d'un tableau qui en montre plusieurs, elle ferme les analyses des autres.
- Sur un site [mesuré sans bandeau](sans-bandeau.md), une condition ferme la tuile (`403`) : elle ne montre jamais un nombre qui n'en tiendrait pas compte.

Le calcul d'une tuile accepte `settings`, pour essayer d'autres réglages communs sans rien enregistrer, et `refresh`, pour refaire le calcul.

## Créer, modifier, supprimer

- `POST` accepte aussi `insights` : des analyses à enregistrer en même temps, chacune pour une tuile encore vide, sur ce site ou sur un autre (`project_id`). Tout est enregistré, ou rien.
- `PATCH` demande la `version` lue avec le tableau. S'il a changé entre-temps, la réponse est `409` : relire, puis refaire le changement. Personne n'efface le travail d'un autre sans le voir.
- `DELETE` garde les analyses. Avec `?insights=true`, il supprime aussi celles qu'aucun autre tableau ne montre, là où l'appelant en a le droit ; la réponse les nomme.

## Ce que chacun voit

Lire un tableau demande le droit de lire les analyses de son site ; le modifier, le droit d'enregistrer des objectifs et des analyses. Une tuile obéit aussi aux droits sur **le site de son analyse** :

- **site que l'appelant ne lit pas** : la tuile sort `{"id", "width", "height", "closed": true}`, sans rien de plus. La renvoyer telle quelle dans un `PATCH` la garde intacte ;
- **analyse qui peut nommer quelqu'un** (propriété d'une personne) sans le droit de voir les personnes : `state` vaut `restricted`, sans sa définition ;
- **analyse supprimée** : elle manque dans `insights` ;
- **conditions du tableau qui peuvent nommer quelqu'un** : elles manquent, `restricted` vaut `true`, et le contenu ne se modifie pas.

La liste d'un site rappelle dans `elsewhere` les tableaux d'autres sites qui montrent une de ses analyses, quand l'appelant les lit.

Le journal d'audit garde la création, la suppression, et les modifications qui changent ce que le tableau donne à lire : son nom, ses analyses, ses conditions. Déplacer une tuile n'y laisse rien.

Tant qu'un [lien](partage.md) montre le tableau (`shared`), seul un membre, par sa session, peut le modifier ou le supprimer.
