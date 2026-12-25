# Personnes

Une personne est un visiteur que votre site sait reconnaître d'une visite à l'autre : un utilisateur connecté, que votre site nomme par `identify`, ou un visiteur qui a donné son accord, par `consent`. Les autres restent anonymes : leur empreinte change chaque nuit, et ils n'ont pas de fiche. Un site mesuré [sans bandeau](sans-bandeau.md) ne reconnaît personne : tout ce qui suit y est fermé, sauf l'effacement de ce qu'il gardait avant.

La section **Utilisateurs** liste les personnes, de la plus récemment vue à la plus ancienne, et ouvre la fiche de chacune : ses propriétés, ses identifiants, ses visites, le fil de ses pages vues et de ses actions, ses enregistrements. Un utilisateur se cherche par son identifiant ; un visiteur sans nom, par le numéro que l'écran lui donne. Des [cohortes](cohortes.md) les réunissent d'après ce qu'elles font ou ce que porte leur fiche, et des [groupes](groupes.md) disent de quelle entreprise ou de quel club elles sont.

## Depuis votre site

```js
synalyse('identify', '42', { offre: 'pro' }); // l'utilisateur connecté, et ses propriétés
synalyse('set', { offre: 'entreprise' });     // pose ou remplace des propriétés
synalyse('setOnce', { source: 'salon' });     // pose celles que la fiche n'a pas encore
synalyse('unset', 'offre');                   // en retire une, ou plusieurs : ['offre', 'ville']
synalyse('consent', true);                    // l'accord d'un visiteur ; false le retire
```

`set`, `setOnce` et `unset` ne comptent ni page vue ni action, et ne font rien pour un visiteur anonyme. Celles données à `identify` partent une fois : avec la page vue si elle n'est pas encore partie, aussitôt sinon. Tout ce que la page demande dans un même instant part ensemble : le dernier changement d'une propriété l'emporte. Au-delà de vingt actions ou de 48 Ko, le tout part en plusieurs envois, qui peuvent arriver dans le désordre. Un objet qui a une méthode `toJSON` est lu par elle. Une valeur qui ne s'écrit pas en JSON est ignorée, sans les autres ; une action dont le nom commence par `$` aussi. Un texte est coupé à 1 024 caractères ; une action dont les propriétés dépassent encore 2 Kio, titre de la page compris, arrive sans elles.

Une propriété est un texte (1 024 caractères au plus), un nombre ou oui/non, sous un nom de 60 caractères au plus. Un envoi en porte trente au plus, et une fiche cent, en huit Kio. Au-delà, la fiche prend ce qui tient : d'abord les nouvelles valeurs de ce qu'elle avait déjà, puis les autres, par ordre de nom. Une adresse IP n'est jamais gardée.

La clé d'un site est publique : n'importe qui peut envoyer un identifiant et des propriétés à sa place. Ne décidez rien d'important d'après une propriété reçue ainsi, et ne donnez pas pour identifiant une adresse e-mail quand un numéro suffit.

L'[import](api.md) d'événements datés les reçoit dans `traits`. Dans les propriétés d'un événement, importé ou envoyé par le traceur, `$set`, `$set_once` et `$unset` font de même.

## Une connexion réunit

Un visiteur a donné son accord, puis se connecte : `identify` le dit à Synalyse, et sa fiche rejoint celle de l'utilisateur, avec ses visites passées. Sa visite en cours continue : elle ne compte ni deux visites, ni deux visiteurs.

Cette réunion ne se fait que dans ce sens. Deux utilisateurs qui se connectent l'un après l'autre dans le même navigateur gardent chacun leur fiche, et un envoi public ne peut jamais réunir deux utilisateurs identifiés.

## Corriger, réunir

- **Modifier** les propriétés, depuis la fiche. Votre site peut les changer à son tour, dès qu'il rappelle `identify` ou `set`.
- **Plus → Réunir avec une autre fiche**, quand la même personne en a deux. La fiche ouverte reste, avec ses propriétés ; elle reçoit les visites, les identifiants et les enregistrements de l'autre, et les propriétés qu'elle n'avait pas. Si elle n'avait pas de nom d'utilisateur et que l'autre en a un, elle le prend. On ne peut plus les séparer ensuite. Si leurs propriétés réunies dépassent ce qu'une fiche peut garder, la réunion est refusée : retirez-en d'abord. Les journées déjà agrégées par la durée de conservation ne changent pas.

Un membre du site le peut ; un lecteur, non. Le journal garde le nom des propriétés changées, jamais leurs valeurs.

## Répondre à une demande d'accès

**Plus → Télécharger tout ce qui est gardé** rend un fichier NDJSON, une ligne par objet : la fiche (`person`), ses visites (`session`), ses enregistrements (`recording`, sans leur contenu), ses pages vues et ses actions (`event`). La dernière ligne, `end`, compte les autres : si elle manque, le fichier est incomplet. Chaque export est inscrit au journal.

## Effacer

**Plus → Effacer cette personne**, pour un administrateur. La fiche, ses propriétés et ses identifiants disparaissent aussitôt. Ses visites, ses actions et ses enregistrements suivent dans les minutes qui viennent (tâche `people_purge`), puis une seconde fois un jour plus tard, pour ce qui était encore en route au moment de la demande. Les chiffres du site baissent d'autant.

Ce qui reste :

- les journées déjà agrégées : elles ne tiennent que des nombres, sans personne ;
- les sauvegardes faites avant, jusqu'à leur propre suppression. Restaurer l'une d'elles fait revenir la personne : [refaites alors l'effacement](sauvegarde.md#restaurer) ;
- au journal, qu'une personne a été effacée, quand et par qui. La liste **Personnes effacées** dit quand, avec le nombre de visites, d'actions et d'enregistrements partis. Ni l'un ni l'autre ne la désigne. Si sa fiche avait été corrigée, réunie ou exportée, ces entrées-là gardent le numéro de la fiche, jusqu'à la fin de la conservation du journal : ce numéro ne dit pas son identifiant, mais qui connaît l'identifiant peut le recalculer.

Une personne effacée qui revient est une inconnue : si votre site l'identifie de nouveau, une fiche neuve s'ouvre, sans rien d'avant. Une page qu'elle avait vue avant la demande et qui arrive en retard, d'un navigateur resté hors ligne, n'est pas gardée ; ni un enregistrement commencé avant la demande ou dans les deux minutes qui la suivent, ni, pendant un jour, un import d'événements d'avant la demande. Pour qu'elle ne soit plus mesurée du tout, c'est le [refus](sans-bandeau.md) qu'il lui faut.

### Depuis votre application

Une application qui ferme un compte peut demander l'effacement elle-même, avec un jeton de portée `erase`, qui ne sait faire que cela :

```bash
curl -X POST https://stats.exemple.fr/api/v1/projects/1/erasures \
  -H 'Authorization: Bearer syn_…' -H 'Content-Type: application/json' -d '{"user": "42"}'
```

Demandez-le quand le compte est fermé et la personne déconnectée : une dernière page affichée ensuite avec son `identify` lui rouvrirait une fiche.

La réponse est `202` : l'effacement est inscrit. `404` : ce site ne connaît pas cet utilisateur. `503` : sa fiche change au même moment, réessayez après le délai de `Retry-After`. `GET` sur la même adresse suit les cinquante derniers.
