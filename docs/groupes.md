# Groupes

Un groupe est ce que vos utilisateurs ont en commun : leur entreprise, leur club, leur équipe, leur logement. Une analyse compte alors des entreprises au lieu de personnes : combien en ont lancé une commande ce mois-ci, combien vont au bout de l'installation même si trois collègues s'y mettent, combien reviennent.

Ils se trouvent dans **Utilisateurs → Groupes**, dès que votre site en envoie. Un site mesuré [sans bandeau](sans-bandeau.md) n'en a pas.

## Depuis votre site

```js
synalyse('identify', '42');                                                  // l'utilisateur connecté
synalyse('group', 'entreprise', 'e-7', { name: 'Boulangerie Durand', offre: 'pro' }); // son entreprise, et ses propriétés
synalyse('group', 'entreprise', null);                                       // il n'agit plus pour elle
```

- **Le premier mot est le type**, à vous de le choisir : « entreprise », « club ». Un site en a **cinq au plus**, créés la première fois qu'il les nomme ; un sixième est ignoré.
- **Le deuxième est la clé** du groupe chez vous : un numéro, un identifiant stable. S'il change, c'est un autre groupe.
- **Les propriétés** suivent les mêmes règles que celles d'une [personne](personnes.md). `name` est le nom affiché ; sans lui, c'est la clé.

Tout ce qui suit l'appel, pages vues et actions, compte pour ce groupe, et pour un seul de chaque type à la fois. Ce qui le précède n'y compte pas. Le navigateur d'un visiteur reconnu retient ses groupes d'une page à l'autre (`localStorage`, clé `synalyse_groups`) ; ils s'oublient quand un autre utilisateur se connecte et quand l'accord est retiré. Pour un visiteur anonyme, rien n'est écrit : appelez `group` sur chaque page.

Deux onglets peuvent être ouverts sur deux entreprises : chacun garde celle que votre page y a dite. Si vos utilisateurs en changent, appelez donc `group` sur chaque page plutôt qu'à la seule connexion.

Une action peut nommer son groupe elle-même, sans changer les autres : `synalyse('event', 'Facture payée', { $groups: { entreprise: 'e-9' } })`.

La clé d'un type fait 60 caractères au plus, ne commence pas par `$` et ne contient pas `:` ; celle d'un groupe, 200. Une adresse IP n'est jamais gardée. **Ne donnez pas pour clé ou pour nom ce qui désigne une personne seule**, comme son adresse e-mail : [effacer cette personne](personnes.md#effacer) n'efface pas la fiche du groupe.

## Dans une analyse

- **Compter des groupes** : « Compter des » remplace les personnes par un type de groupe, dans une tendance (`visitors`, `active_7d`, `active_30d`, `per_visitor`), une assiduité, un cycle de vie, une rétention, et dans un entonnoir suivi d'une visite à l'autre. Une étape peut y être franchie par quelqu'un, la suivante par son collègue.
- **Filtrer et répartir** : les propriétés d'un groupe se choisissent comme celles d'une personne, avec son nom et sa clé.
- **Voir les groupes** sous un nombre donne leur liste.

Une visite sans groupe de ce type n'est pas comptée quand on compte des groupes ; elle a une valeur vide quand on répartit. Les propriétés sont celles d'**aujourd'hui** : changer l'offre d'une entreprise la déplace aussi dans le passé.

Quand un entonnoir ou une rétention compte des entreprises, une condition sur les entreprises porte sur **celle qui est comptée**, même si le visiteur a agi pour une autre dans la même visite. Les autres conditions choisissent la visite où elle entre.

Une [cohorte](cohortes.md) réunit des personnes : ses règles ne lisent pas les groupes. Dans un [lien de partage](partage.md), une analyse qui les lit attend l'accord d'un administrateur.

## La fiche d'un groupe

Ses propriétés, qu'on peut corriger, ses personnes et ses visites des 90 derniers jours, et le fil de ce qui s'y est fait. Pour un groupe très actif, ces nombres se lisent dans ses derniers événements : l'écran dit alors « au moins ».

- **Supprimer une fiche** efface son nom, sa clé et ses propriétés. Les visites de ses personnes restent, et le groupe compte toujours dans vos analyses, sans nom. Si votre site l'envoie encore, sa fiche revient, vide.
- **Nommer un type** change ce que montre l'écran ; votre site continue d'envoyer la même clé.
- **Retirer un type** efface toutes ses fiches et libère sa place. Si votre site l'envoie encore, il revient à zéro : ses anciennes visites n'y comptent plus.

Un groupe dont votre site a donné les propriétés sans que personne n'y vienne a une fiche, sans première visite ; aucune analyse ne le compte encore.

La fiche d'une personne nomme les groupes où elle a agi depuis 90 jours, d'après ses 5 000 derniers événements au plus.

Une fiche que personne n'a fait vivre depuis la durée de conservation du site part d'elle-même.

## Qui fait quoi

| Geste | Rôle |
|---|---|
| Voir les types, compter des groupes | Lecteur |
| Voir les groupes, leur fiche et leurs propriétés | Lecteur ; un jeton doit avoir la portée `read_personal` |
| Nommer un type, changer des propriétés | Membre |
| Supprimer une fiche, retirer un type | Administrateur |

Le journal d'audit garde ces gestes et le nom des propriétés changées, jamais leur valeur.

## Par l'API

| Opération | Effet |
|---|---|
| `GET /api/v1/projects/{project_id}/groups/types` | Les types, et combien de groupes chacun réunit |
| `PATCH`, `DELETE …/groups/types/{type_key}` | Nomme, retire |
| `GET …/groups?type=entreprise` | Les groupes d'un type ; `q` cherche dans leur nom et leur clé |
| `GET`, `PATCH`, `DELETE …/groups/{group_id}` | Lit, change les propriétés (`set`, `unset`), supprime |
| `GET …/groups/{group_id}/events` | Le fil de ce qui s'y est fait |

Dans une [définition](analyses.md), `group` nomme le type à compter, sur une série ou sur tout l'entonnoir ou toute la rétention ; une condition ou une répartition lit `{ "on": "group", "key": "entreprise:offre" }`, où `entreprise:$name` et `entreprise:$key` donnent le nom et la clé. Combien d'entreprises « pro » ont commandé :

```json
{
  "kind": "trends", "period": "90d",
  "series": [{ "events": ["Commande"], "math": "visitors", "group": "entreprise" }],
  "where": { "groups": [{ "filters": [{ "on": "group", "key": "entreprise:offre", "op": "is", "values": ["pro"] }] }] }
}
```

L'[import](api.md) lit `groups` et `group_traits` : `{ "groups": { "entreprise": "e-7" }, "group_traits": { "entreprise": { "offre": "pro" } } }`.
