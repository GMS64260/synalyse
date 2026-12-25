# Cohortes

Une cohorte réunit des [personnes](personnes.md) de votre site : celles qui viennent chaque semaine, celles qui ont commandé deux fois, celles qu'on n'a plus vues depuis un mois, ou les invités d'un salon. Elle sert ensuite partout où une analyse accepte une condition ou une répartition. Un visiteur anonyme n'en fait jamais partie, et un site mesuré [sans bandeau](sans-bandeau.md) n'en a pas.

Elles se trouvent dans **Utilisateurs → Cohortes**. Les voir demande le droit de voir les personnes ; les changer, celui d'enregistrer des analyses.

## Deux façons de réunir

- **Par des règles.** Vous dites ce que ces personnes font ou ce que porte leur fiche. Synalyse les cherche aussitôt, puis chaque heure : elles entrent et sortent d'elles-mêmes.
- **À la main.** Une liste garde les personnes que vous y mettez : par leur identifiant, d'un fichier texte ou CSV dont la première colonne est lue, depuis leur fiche, ou depuis une analyse (**Voir les personnes → Garder en liste…**).

**Figer en liste**, dans le menu d'une cohorte, en garde les personnes d'aujourd'hui.

Le fichier peut venir d'un tableur : une ligne par personne, la première colonne pour son identifiant. Celles qui n'ont pas de fiche sur le site sont comptées, pas ajoutées. Au-delà de cinq mille personnes d'un coup, une nouvelle liste se remplit en quelques secondes, et l'écran le dit ; d'ici là, elle ne se change pas.

## Les règles

« Fait » veut dire : un événement, une page, un objectif ou une visite, avec ses conditions s'il en faut (une commande de plus de 50 €, une page vue sur téléphone).

| Règle | `kind` | Réunit celles qui… |
|---|---|---|
| ont fait | `did` | l'ont fait, au moins, au plus ou exactement un nombre de fois |
| ont fait pour la toute première fois | `first` | ne l'avaient jamais fait avant |
| ont fait, puis fait autre chose | `then` | ont fait l'un, puis l'autre dans le délai |
| font régulièrement | `regular` | l'ont fait pendant 3 des 4 dernières semaines, par exemple |
| ont arrêté de faire | `stopped` | l'ont fait, et plus depuis tant de jours |
| ont recommencé à faire | `resumed` | l'ont refait ces derniers jours, après une longue absence |
| ont une propriété | `person` | ont cette valeur sur leur fiche |
| sont dans une cohorte | `cohort` | sont dans une autre cohorte du site |

Chaque règle se retourne avec `not` (« n'ont pas fait »), sauf `person`, dont la comparaison a déjà son contraire. Les règles se groupent : toutes, ou au moins une, dans chaque groupe et entre les groupes. Vingt règles au plus ; trois cohortes au plus se citent l'une l'autre.

- **Les jours** sont ceux du fuseau du site, aujourd'hui compris. Une semaine vaut sept jours, un mois trente.
- **« Au plus » compte aussi celles qui ne l'ont jamais fait.** Pour les écarter, ajoutez une règle « ont fait, au moins une fois ».
- **Le passé qu'on ne garde plus ne compte pas.** Une règle lit les visites et les événements que la durée de conservation du site garde encore : une « toute première fois » est la première de ce qui reste. Seule la première visite d'une personne reste connue ensuite : sa fiche la porte.

L'écran montre, à mesure que vous écrivez les règles, combien de personnes elles réunissent et les dernières venues.

## Dans une analyse

Une cohorte se choisit parmi les propriétés d'une [analyse](analyses.md), comme un appareil ou une ville : en condition (« dans la cohorte Fidèles », « hors de… »), ou en répartition (celles qui en sont, et toutes les autres visites). Un tableau de bord l'accepte dans ses conditions ; s'il montre plusieurs sites, les analyses des autres disent que la cohorte n'y existe pas.

L'analyse prend les personnes **qui en sont au moment du calcul**, et suit tout ce qu'elles ont fait pendant la période, même avant d'y entrer.

Dans un [lien de partage](partage.md), une analyse qui lit une cohorte attend l'accord d'un administrateur, à redonner si les règles changent. Tant qu'un lien la montre, seule une personne qui gère les liens du site change cette cohorte, celles qu'elle cite et les objectifs qu'elles comptent.

## Changer, supprimer

- Changer les règles recalcule la cohorte ; d'ici là, elle garde ses personnes. Si un calcul n'aboutit pas, elle les garde aussi, et dit pourquoi. Une analyse qui lit une cohorte dont aucun calcul n'a encore abouti le dit, plutôt que de compter zéro.
- Une cohorte que cite une autre ne se supprime pas. Une analyse qui en lisait une supprimée demande d'en choisir une autre.
- Supprimer une cohorte ne change rien à ses personnes. [Effacer une personne](personnes.md#effacer) la retire de toutes ses cohortes ; réunie à une autre, elle lui laisse sa place.

## Par l'API

| Opération | Effet |
|---|---|
| `GET`, `POST /api/v1/projects/{project_id}/cohorts` | Liste, crée |
| `GET`, `PATCH`, `DELETE …/cohorts/{cohort_id}` | Lit, modifie, supprime |
| `POST …/cohorts/preview` | Combien de personnes ces règles réunissent, sans rien enregistrer |
| `POST …/cohorts/{cohort_id}/refresh` | Recalcule sans attendre l'heure |
| `POST …/cohorts/{cohort_id}/people` | Ajoute à une liste ou en retire : `add`, `add_users`, `remove`, dix mille au plus et un Mio par demande |
| `GET …/visitors?cohort={cohort_id}` | Ses personnes |

```bash
curl -X POST https://stats.exemple.fr/api/v1/projects/1/cohorts \
  -H 'Authorization: Bearer syn_…' -H 'Content-Type: application/json' -d '{
  "name": "Clients qui reviennent",
  "rules": { "match": "all", "groups": [{ "match": "all", "rules": [
    { "kind": "did", "what": { "events": ["Commande"] }, "times": { "op": "at_least", "n": 2 }, "when": { "days": 90 } },
    { "kind": "person", "filter": { "on": "person", "key": "offre", "op": "is", "values": ["pro"] } }
  ] }] }
}'
```

Sans `rules`, c'est une liste : vide, ou prise d'une autre cohorte (`"from": {"cohort": 4}`) ou d'un nombre d'une analyse (`"from": {"insight": …}`). En condition d'une analyse, une cohorte s'écrit `{"on": "cohort", "key": "4", "op": "is", "values": ["in"]}`, ou `"out"` pour les autres. `pending` dit qu'un calcul est attendu, ou qu'une liste se remplit encore : cela aboutit d'ordinaire en quelques secondes, et `503` répond d'ici là à qui la change ou la copie. Deux cents cohortes au plus par site. La description exacte des champs est dans [`openapi.json`](openapi.json).
