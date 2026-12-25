# Liens de partage

Un lien de partage montre un [tableau de bord](tableaux.md) ou une [analyse](analyses.md) à quelqu'un qui n'a pas de compte : les chiffres à jour, sans pouvoir rien y changer ni voir le reste. Il se crée depuis le tableau ou l'analyse, par « Partager », et se retrouve avec tous ceux du site dans les réglages, « Liens de partage ».

## Ce que voit le destinataire

- **Le nom, les textes, les liens et les graphiques**, avec la période et le découpage choisis par vous. Pour une analyse, la page n'en montre qu'une.
- **Pas les conditions** : une analyse filtrée dit seulement qu'elle compte « une partie des visites ». Son nom, lui, se lit : nommez-la en conséquence.
- **Pas ce qui peut nommer quelqu'un**, sans un accord ([plus bas](#ce-qui-demande-un-accord)).
- **Pas les petits groupes d'une rétention** : une cohorte de moins de cinq personnes n'y a pas de nombre. Dans une répartition, d'autres valeurs se taisent parfois avec elle, sans quoi une soustraction la donnerait. Dans un parcours, les nombres sont à la dizaine et les temps moyens à la seconde ; une page, un passage ou un parcours de moins de cinq visites ne s'y montre pas. Une étendue de valeurs n'y donne ni la plus petite ni la plus grande, qui sont celles d'une seule personne, et rien si elle en réunit moins de cinq ; celle de la période entière se tait aussi quand les dates montrées laisseraient deviner celle qui ne l'est pas ; les tranches d'une « répartition des valeurs » qui en comptent moins de cinq sont réunies à leurs voisines, et la première et la dernière ne disent alors pas jusqu'où elles vont. Une tendance répartie, elle, montre toutes ses lignes une fois acceptée, même les petites.
- **Pas les notes datées**, sauf si vous cochez « Montrer les notes datées » : leur date et leur texte, jamais leur auteur.

La page suit vos modifications : elle montre le tableau tel qu'il est au moment où on l'ouvre. Laissée ouverte, elle refait ses chiffres toutes les demi-heures ; si le serveur ne répond pas, elle garde les derniers, le dit, et réessaie.

## Le mot de passe

Il est demandé par défaut. Synalyse le tire au hasard et ne l'affiche qu'une fois ; seule son empreinte est gardée. Donnez-le par un autre chemin que l'adresse. Un lien peut en avoir vingt, un par destinataire : en retirer un referme la page à qui s'en est servi, sans déranger les autres.

Une fois le mot de passe donné, le navigateur du destinataire garde un laissez-passer pendant vingt-quatre heures (`localStorage`, clé `synalyse.partage`). Rien d'autre n'y est écrit, et rien du tout pour un lien sans mot de passe. Cinquante essais manqués en un quart d'heure ferment la saisie à une adresse IP ; les comptes, eux, se connectent toujours.

Sans mot de passe, **quiconque a l'adresse voit les chiffres** : la personne à qui on l'a transférée, et tout ce qui la garde en chemin, comme une messagerie ou un historique de navigation.

## Ce qui demande un accord

Une réponse peut contenir ce que le site reçoit : l'adresse d'une page, un titre, une campagne, une région, une ville, une propriété d'événement ou de personne, le nom d'un groupe. Une analyse qui se répartit ainsi, qui calcule sur une propriété, qui porte une condition sur une propriété ou un titre de page (la sienne ou celle du tableau), qui lit une [cohorte](cohortes.md), qui compte ou lit des [groupes](groupes.md), ou dont une série porte sur une page précise, ainsi que tout parcours, reste fermée dans le lien (« Analyse non partagée »), jusqu'à ce qu'un **administrateur de son site** accepte de la montrer, lien par lien.

L'accord vise ce que l'analyse donne à lire. Changer sa période ou son dessin le garde ; passer aux heures de la semaine, à l'étendue ou à la répartition des valeurs, changer ses séries, la règle d'un objectif qu'elle compte, les règles d'une cohorte qu'elle lit, ses conditions, sa répartition ou ses tranches la referme, jusqu'à un nouvel accord. Sans une telle condition, n'en ont pas besoin les répartitions par canal, appareil, navigateur, système, langue, pays, site de provenance ou domaine.

## Un site mesuré sans bandeau

Pour un site [mesuré sans bandeau](sans-bandeau.md) :

- **le mot de passe est obligatoire** : ces chiffres sont réservés aux personnes qui en ont besoin ;
- **le lien compte jusqu'à la veille** : la journée en cours, qui grandit visite après visite, n'y paraît pas. Une période nommée s'y arrête donc à la veille : « Aujourd'hui » y montre hier et, le premier du mois, « Ce mois-ci » montre le mois d'avant. Deux dates dont la première est aujourd'hui y restent vides jusqu'au lendemain ;
- les nombres sont ceux de l'écran : les visites, les visiteurs et les pages vues de tout le site sont exacts, même petits ; tout autre nombre est à la dizaine, et ne se donne pas sous cinq visiteurs ;
- **changer le mode de mesure du site coupe tous les liens qui le montrent**, dans un sens comme dans l'autre : recréez ceux que vous voulez garder.

Si vous ouvrez vos chiffres à un tiers, dites-le dans votre politique de confidentialité ([le texte à adapter](sans-bandeau.md#ce-que-votre-site-doit-faire)).

## Qui fait quoi

| Geste | Rôle, sur **tous** les sites que le lien montre |
|---|---|
| Créer un lien, le régler, donner ou retirer un mot de passe | Membre |
| Accepter une analyse qui peut nommer quelqu'un | Administrateur du site de cette analyse |
| Couper un lien | Membre d'**un seul** des sites montrés |
| Refermer une analyse | Membre du site de cette analyse |

Un jeton d'API et le support ne peuvent ni créer un lien, ni changer ou supprimer ce qu'un lien montre : un tableau, une analyse, un objectif qu'elle compte, une note datée si le lien les donne, le nom ou le fuseau d'un site dont il montre une analyse. Cent liens au plus par site. Le journal d'audit garde chaque geste, sans l'adresse ni le mot de passe.

Un lien coupé ne se rouvre pas, et ses mots de passe sont effacés, avec le nom de ceux à qui ils étaient. Supprimer un tableau ou une analyse coupe ses liens.

## L'afficher dans une autre page

Cochez « Permettre de l'afficher dans une autre page », puis collez le code donné :

```html
<iframe src="https://stats.exemple.fr/partage/…" title="Ventes" width="100%" height="600" loading="lazy"></iframe>
```

- `?theme=light` ou `?theme=dark` à la fin de l'adresse impose les couleurs ; sinon, elles suivent l'appareil du lecteur.
- La page annonce sa hauteur à celle qui l'entoure. Pour que le cadre s'y ajuste :

  ```html
  <script>
    addEventListener('message', (event) => {
      if (event.origin !== 'https://stats.exemple.fr' || event.data?.type !== 'synalyse:height') return
      for (const frame of document.querySelectorAll('iframe')) {
        if (frame.contentWindow === event.source) frame.height = event.data.height
      }
    })
  </script>
  ```

- Un mot de passe se donne dans le cadre. Selon le navigateur, il est redemandé à chaque visite. Sans mot de passe, l'adresse se lit dans le code de la page qui l'entoure.

## Image d'un graphique

Dans le menu d'une tuile ou d'une analyse, « Télécharger l'image (PNG) » enregistre le graphique avec son nom, son site et sa période, toujours en clair et à la même largeur. L'image est faite dans votre navigateur ; elle ne se met pas à jour, et ne dépend d'aucun lien.

## Ce que le serveur fait d'une ouverture

Il garde la date de la dernière ouverture du lien, à l'heure près, et rien sur la personne. Son propre journal ne contient ni l'adresse IP, ni l'adresse du lien. **Celui de votre serveur web, lui, écrit souvent les deux** : réglez-le, ou bornez sa durée.

La page n'est ni gardée par le navigateur, ni référencée par les moteurs de recherche, et ne charge rien d'ailleurs. Les calculs demandés par des liens passent un par un, et leur réponse est gardée jusqu'à une demi-heure : une page très ouverte ne ralentit pas l'interface. Une réponse de plus d'un mébioctet, ou qui demande plus de trente secondes, ne sort pas : la page le dit, ou garde les chiffres d'avant avec leur date. Une page laissée ouverte se relit toutes les demi-heures, réglages compris.

Pour n'ouvrir au public que les liens, votre mandataire laisse passer `/partage/*`, `/api/v1/shared/*` et `/assets/*`.

## Par l'API

La description exacte est dans [`openapi.json`](openapi.json).

| Opération | Effet |
|---|---|
| `GET`, `POST /api/v1/projects/{project_id}/shares` | Les liens qui montrent ce site (`?dashboard=` ou `?insight=` pour un seul objet) ; en crée un |
| `PATCH`, `DELETE …/shares/{share_id}` | Règle, coupe |
| `POST …/shares/{share_id}/passwords`, `DELETE …/passwords/{password_id}` | Donne, retire un mot de passe |
| `PUT`, `DELETE …/shares/{share_id}/approvals/{seal}` | Accepte, referme une analyse. `seal` vient du lien ; `project_id` est le site de l'analyse |
| `GET /api/v1/shared/{token}` | Sans compte : le contenu, ou `{"locked": true}` |
| `POST /api/v1/shared/{token}/unlock` | Sans compte : échange un mot de passe contre un laissez-passer, à renvoyer dans l'en-tête `x-synalyse-pass` |
| `GET /api/v1/shared/{token}/tiles/{tile_id}/report` | Sans compte : la réponse d'une tuile |

Les quatre premières lignes demandent une session. Un lien inconnu, coupé, échu, ou dont le tableau n'existe plus répond la même chose : `404`.
