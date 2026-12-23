# Mesurer sans bandeau de consentement

La loi demande le consentement du visiteur avant de lire ou d'écrire des informations dans son appareil. La mesure d'audience peut en être dispensée si elle se limite à compter les visites, de façon anonyme, pour le seul éditeur du site. La CNIL a publié en juillet 2025 un [outil d'auto-évaluation](https://www.cnil.fr/sites/default/files/2025-07/outil_d_auto-evaluation_mesure_d_audience.pdf) qui en liste les critères, et tient une [page de référence](https://www.cnil.fr/fr/cookies-et-autres-traceurs/regles/cookies-solutions-pour-les-outils-de-mesure-daudience).

Le mode **« Mesurer sans bandeau de consentement »** de Synalyse suit ces critères. Il est actif pour tout nouveau site et se règle site par site.

**Synalyse n'a été ni évalué ni validé par la CNIL.** Ce document est notre auto-évaluation. Elle ne préjuge pas de l'avis de la CNIL, et ne vaut que si votre site fait aussi sa part, décrite ci-dessous. Elle porte sur la dispense de consentement, pas sur l'ensemble de vos obligations.

## Ce que votre site doit faire

1. **Garder le mode actif** : Réglages du site → « Mesure sans bandeau : oui ». Par l'API : `exempt_mode` à `true` dans `GET /api/v1/projects/{project_id}`.
2. **Informer les visiteurs**, dans la politique de confidentialité. Un texte à adapter :

   > **Mesure d'audience.** Nous comptons les visites de ce site avec Synalyse, installé sur notre serveur. Nous enregistrons la date et l'heure, la page, le nom du site d'où vous venez, le type d'appareil, le navigateur, le système, la langue, et quelques actions, comme l'envoi d'un formulaire, sans leur contenu. Votre adresse IP et votre navigateur servent à calculer une empreinte : un numéro, gardé avec ces informations, qui relie vos pages d'une même journée. L'adresse, elle, est aussitôt oubliée : elle n'est ni enregistrée ni transmise. L'empreinte change chaque nuit à minuit, heure universelle (1 h ou 2 h du matin en France métropolitaine), ou à la fin de la visite en cours : ensuite, nous ne pouvons plus vous reconnaître. Elle n'est pas non plus la même sur un autre site. Le détail des visites, avec l'empreinte, est gardé 395 jours (et jusqu'à N jours de plus dans nos sauvegardes) ; ensuite, il ne reste que des comptes par jour : combien de visites en tout, et par page, provenance, appareil, navigateur, système, langue et action. Ces chiffres nous servent à améliorer le site (intérêt légitime) et ne sont transmis à personne. Vous pouvez refuser cette mesure ici :

   Remplacez 395 par votre durée de conservation et N par celle de vos sauvegardes. Donnez l'heure de vos visiteurs s'ils ne sont pas en France.
3. **Permettre le refus**, sur la même page. Collez cette ligne à l'endroit où la case doit apparaître :

   ```html
   <script src="https://votre-synalyse.exemple/refus.js"></script>
   ```

   Elle affiche une phrase et une case « M'opposer à la mesure d'audience », en anglais si la page est en anglais (`<html lang="en">`) ; `refus.js?showIntro=0` retire la phrase. Pour un bouton à vous, sur une page qui charge `c.js` : `synalyse('optout')`, puis `synalyse('optout', false)` pour revenir sur le refus.

   Le refus est gardé un an dans le navigateur du visiteur, par un cookie valable pour le domaine et ses sous-domaines. Safari limite à sept jours un cookie écrit par un script, même si le visiteur revient entre-temps ([WebKit](https://webkit.org/blog/8613/intelligent-tracking-prevention-2-1/)). Pour un refus plus durable, faites poser par votre serveur un cookie `mtm_consent_removed`, lisible par les scripts : `c.js` le respecte aussi.

   Ce cookie a le nom de celui de Matomo. Un site repris de Matomo garde son formulaire (`optOutJS`), que Synalyse sert, et les refus enregistrés sur son propre domaine. Ceux que Matomo gardait sur sa propre adresse, avec l'ancien formulaire en cadre (`iframe`), sont à redonner.

   Un navigateur qui envoie « Ne pas me pister » (DNT) ou Global Privacy Control n'est jamais compté : il n'a rien à faire.
4. **N'appeler ni `synalyse('identify', …)` ni `synalyse('consent', true)`.** Le serveur ignore ces identifiants, mais les deux appels en écrivent un dans le navigateur, ce qui demande un consentement.
5. **Ne nommer personne** dans une adresse de page ni dans le nom d'une action. Une page `/clients/jeanne-martin` entrerait telle quelle dans la base : ne posez pas `c.js` sur ces pages. Sur une application à page unique, `c.js` suit aussi les changements d'adresse : ajoutez `data-manual` à la balise, et appelez `synalyse('page')` sur les seules pages à compter. Sur les autres, n'appelez pas non plus `synalyse('event', …)` : une action porte l'adresse de sa page. Chargez alors `c.js` sans `async`, avant le script de l'application : arrivé après un appel, il compterait la page où le visiteur se trouve à ce moment-là. Juste avant `c.js`, placez cette ligne, pour que vos appels restent sans effet, au lieu d'échouer, chez un visiteur dont le navigateur le bloque : `<script>window.synalyse = window.synalyse || function () { (synalyse.q = synalyse.q || []).push(arguments) }</script>`.
6. **S'en tenir à la mesure du site** : améliorer ses pages, son ergonomie, dimensionner le serveur. Rapprocher ces chiffres d'un fichier de clients ou d'une campagne publicitaire sort de la dispense.
7. **Ouvrir les chiffres aux seules personnes qui en ont besoin**, surtout si le site reçoit quelques visites par jour ([les limites de l'anonymat](#ce-que-les-chiffres-disent-dune-personne)). Un [lien de partage](partage.md) demande toujours un mot de passe et compte jusqu'à la veille. Si vous en donnez un à quelqu'un d'extérieur, « ne sont transmis à personne » devient, dans le texte du point 2, « ne sont transmis qu'à [qui], sous forme de statistiques ».
8. **Régler les journaux du serveur web** placé devant Synalyse : les adresses IP qu'il écrit ne dépendent pas de Synalyse.
9. **Si vous mesurez le site d'un client**, vous êtes son sous-traitant : signez avec lui un contrat conforme à l'article 28 du RGPD ([modèle à remplir](sous-traitance.md)) et donnez-lui un point de contact. Dans le texte du point 2, « notre serveur » devient « le serveur de [votre nom], qui le gère pour nous », et « ne sont transmis à personne » devient « ne sont transmis à personne d'autre ».

## Ce qui est gardé d'une visite

| Gardé | Jamais gardé dans ce mode |
|---|---|
| Date et heure | Adresse IP |
| Page : domaine et chemin | Titre, paramètres et ancre de l'adresse, donc ni campagne (`utm_…`) ni identifiant de clic publicitaire |
| Nom du site de provenance (`exemple.fr`), et le type qui s'en déduit : moteur, réseau social, autre site | Adresse complète de provenance, mots recherchés |
| Type d'appareil, famille du navigateur et du système | Versions, modèle d'appareil, taille de l'écran |
| Langue (`fr`) | Pays, région, ville |
| Action : son nom, ou le numéro d'un objectif Matomo | Ses propriétés : catégorie, libellé, valeur, lien suivi |
| Empreinte du jour | Identifiant d'utilisateur, propriétés d'une personne, enregistrement de session |

**L'empreinte du jour** est calculée en mémoire à partir de l'adresse IP, de l'en-tête du navigateur, du domaine visité et d'un sel tiré au hasard chaque jour, à minuit, heure universelle (UTC) : 1 h ou 2 h du matin en France métropolitaine. Le sel de la veille est effacé deux heures plus tard, le temps que finissent les visites en cours, et n'entre pas dans les sauvegardes de `bin/backup` ; une copie du disque, elle, emporterait celui du jour. Ensuite, plus rien ne permet de revenir de l'empreinte à l'adresse. La même personne a donc une autre empreinte après chaque minuit UTC (une visite en cours garde la sienne jusqu'à sa fin), et une autre sur chaque domaine déclaré, même quand un seul site Synalyse en réunit plusieurs. Un sous-domaine suit son domaine ; si le site ne déclare aucun domaine, chaque sous-domaine compte à part.

**Le détail des visites** est gardé 395 jours, 760 au plus dans ce mode (vingt-cinq mois). Ensuite, il ne reste que des comptes par jour, sans empreinte et sans limite de durée : les totaux, et le nombre de visites par page, page d'entrée, page de sortie, action, provenance, appareil, navigateur, système et langue. Un jour de moins de cinq visiteurs ne garde que ses totaux. Les autres jours, ces comptes sont exacts dans la base, et arrondis à la lecture : une ligne peut n'y décrire qu'une visite, sans empreinte ni heure.

**Les traceurs Matomo repris** (`/matomo.js`, `/matomo.php`), l'import par l'API et la reprise d'un historique Matomo suivent les mêmes règles, avec une différence : l'empreinte d'une visite importée vient de l'identifiant que vous envoyez (`visitor`), sans sel. Qui connaît cet identifiant et lit la base retrouverait les visites de la personne, jour après jour. Envoyez un numéro tiré au hasard, différent pour chaque personne, jamais une adresse e-mail ni un numéro de client. La reprise Matomo garde aussi le numéro de visite de Matomo, et laisse entière une visite qui passe par deux de vos domaines.

## Ce que montrent l'interface et l'API

| Chiffre | Présentation |
|---|---|
| Totaux d'une période : visites, visiteurs, pages vues, par jour | Exacts. Dès qu'un jour est archivé, les visiteurs d'une période de plusieurs jours sont estimés |
| Nombre total d'événements, par jour | Les pages vues, exactes, plus les autres événements tels que leur liste les montre, chacun à la dizaine et aucun de moins de cinq visiteurs : une seule demande de devis ne se voit pas, même à côté d'événements fréquents |
| Durée moyenne, taux de rebond | Exacts à partir de cinq visiteurs, vides en dessous |
| Pages, événements, sites de provenance, appareils, navigateurs, systèmes, langues | À la dizaine la plus proche ; les lignes de moins de cinq visiteurs ne sont pas nommées, mais comptées ensemble, à la dizaine aussi |
| Objectifs, entonnoirs, parcours et [analyses](analyses.md) | À la dizaine, rien sous cinq visiteurs ; les taux et les abandons se calculent sur ces nombres. Le temps médian entre deux étapes est exact à partir de cinq visiteurs |
| Visiteurs en ce moment | À la dizaine ; la dernière visite, à l'heure près |
| [Liens de partage](partage.md) | Les mêmes nombres, avec un mot de passe obligatoire, et sans la journée en cours |

Sont fermés, pour tout le monde et quel que soit le rôle : les filtres (donc tout croisement entre une page, un appareil, une provenance), les canaux et les campagnes, le détail par heure, les étapes d'entonnoir définies par un motif (« commence par », « contient »…), les objectifs posés sur un début de chemin, la rétention, les fiches de visiteurs et les enregistrements. Dans les analyses : les conditions, les répartitions, les calculs sur une propriété, les heures de la semaine, l'étendue et la répartition des valeurs, les premières fois, l'assiduité, le cycle de vie, tout entonnoir qui suivrait une personne d'une visite à l'autre, ce que voient ensuite ceux qui s'y arrêtent, et les parcours autrement que de page en page, depuis une page ou jusqu'à une page. Changer de mode coupe les liens de partage qui montrent le site. L'API répond `403` et dit pourquoi ([API](api.md)).

## Fiche d'auto-évaluation

D'après notre auto-évaluation, la solution Synalyse est conforme aux [critères établis par la CNIL](https://www.cnil.fr/fr/cookies-et-autres-traceurs/regles/cookies-solutions-pour-les-outils-de-mesure-daudience), et peut être mise en œuvre sans requérir le consentement des utilisateurs si elle est correctement configurée, c'est-à-dire comme décrit plus haut.

Dans ce mode, elle se limite à la détection de problèmes de navigation, à l'optimisation de l'ergonomie, à l'estimation de la puissance des serveurs nécessaires et à l'analyse des contenus consultés. Elle exclut toute mesure à visée marketing (canaux d'acquisition ou de conversion, campagnes, fraude publicitaire) et toute création de cohorte.

Les critères sont cités d'après l'outil de la CNIL. Les écarts avec une mesure technique qu'elle recommande sont signalés par **≠** et justifiés.

| Objectif | Critère | Mesure recommandée | Critère respecté | À faire de votre côté |
|---|---|---|---|---|
| Finalité unique : la mesure de l'audience | Instructions pour désactiver toute fonctionnalité qui sort du cadre déterminé | – | Oui : tout est réuni dans un seul réglage, actif par défaut | Garder le mode actif |
| | Les données collectées sont minimisées au regard de la finalité | En-têtes HTTP : version majeure du système et du navigateur, par exemple | Oui, en gardant moins : aucune version, aucun modèle, aucune taille d'écran | – |
| | | Trois types d'événements au plus : page, usage d'une fonctionnalité, statistiques de chargement ou de défilement | Oui : deux types, la page vue et l'action, par son seul nom. Ni titre, ni libellé, ni destination d'un lien | Ne nommer personne dans les adresses de page ni les noms d'action |
| Sous-traitance | Un accord de traitement des données standard, avec les mentions de l'article 28 du RGPD | – | Sans objet sur votre serveur pour vos sites : aucun prestataire n'a accès aux données | Si vous mesurez pour un client, signer [cet accord](sous-traitance.md) avec lui |
| | Aucune mise en commun de données brutes provenant de plusieurs clients | – | Oui : chaque site est isolé, avec ses propres empreintes. L'aperçu de plusieurs sites affiche leurs totaux côte à côte, sans rien rapprocher | – |
| | Aucune réutilisation des données pour le propre compte du prestataire | – | Oui : Synalyse n'envoie rien à ses auteurs ni à personne | – |
| | Un point de contact pour les questions et réclamations | – | Questions sur Synalyse : les [tickets du dépôt](https://github.com/GMS64260/synalyse/issues) ; failles : [SECURITY.md](../SECURITY.md) | Donner le vôtre à vos visiteurs et à vos clients |
| Pas de suivi hors du site | Aucun import de données externes n'est possible | Ni collecte ni import d'identifiant client, d'UTM ou d'identifiant de campagne ; référent limité au domaine ; aucune intégration avec des outils tiers | Oui **≠** : la collecte ne lit ni les paramètres d'adresse ni les identifiants envoyés, le référent se limite au domaine, et Synalyse ne se connecte à aucun outil tiers. L'import d'événements datés et la reprise Matomo restent ouverts, pour l'historique de ce même site ; ni campagne ni utilisateur n'y sont gardés. Un outil muni d'un jeton, ou une personne munie d'un lien de partage et de son mot de passe, peut lire les rapports, y compris ceux compatibles Matomo (`/index.php`) | N'importer que l'historique de ce site, sans identifiant de client. Ne donner de jeton à aucun service extérieur |
| | Aucun identifiant permettant un suivi à travers plusieurs domaines n'est utilisé | Cookie : interne au site | Oui : aucun cookie de mesure. Les seuls cookies gardent un choix du visiteur : son refus et, avec les commandes d'accord de Matomo, son accord | – |
| | | Adresse IP : localisation à la ville au plus, puis dernier octet retiré | Oui **≠** : aucune localisation. L'adresse entière sert, en mémoire, à calculer l'empreinte et à écarter vos propres visites, puis est oubliée. Elle n'est écrite ni en base ni dans un journal, ce qui protège mieux qu'une adresse tronquée puis gardée | Régler les journaux du serveur web |
| | | Empreinte : une composante propre au site, par exemple le domaine visité, et une composante temporelle | Oui : le domaine visité et le sel du jour | – |
| | | Aucun marquage qui récupère des informations personnelles, par un formulaire par exemple | Oui : le traceur ne lit aucun champ | – |
| | Toute fonctionnalité visant à croiser, dédoubler ou mesurer un taux de couverture (« reach ») unifié d'un contenu est exclue | Désactivation de ces outils | Oui : aucune de ces fonctions n'existe | – |
| Statistiques anonymes seulement | L'ensemble des rapports, à l'écran comme à l'export, comportent uniquement des statistiques anonymes | Agrégation et présentation à la dizaine la plus proche ; à défaut, une analyse qui justifie le caractère anonyme | Oui **≠** : tout nombre de visites qui porte un trait est à la dizaine, et rien ne se montre sous cinq visiteurs : listes, objectifs, entonnoirs, parcours. Les visites, les visiteurs et les pages vues d'une période restent exacts, ainsi que les durées à partir de cinq visiteurs, avec l'analyse ci-dessous | – |
| | L'anonymisation est effective quels que soient les critères de sélection choisis (une combinaison de critères ne doit pas permettre d'isoler un utilisateur) | – | Oui **≠** : aucun filtre, donc aucune combinaison de page, d'appareil ou de provenance ; une étape d'entonnoir ou un objectif est une page ou une action précise. Seule la période se choisit : sur un site très peu visité, en comparer beaucoup peut isoler une visite, sans dire de qui ([voir ci-dessous](#ce-que-les-chiffres-disent-dune-personne)) | Ouvrir les chiffres aux seules personnes qui en ont besoin |
| | Aucun suivi de la navigation d'un utilisateur unique n'est possible | Pas de rejeu de session | Oui **≠** : ni enregistrement, ni fiche, ni liste de visites. Un parcours ou un entonnoir ne se montre qu'à partir de cinq visiteurs ; une personne venue cinq jours différents en compte cinq ([voir ci-dessous](#ce-que-les-chiffres-disent-dune-personne)) | Ouvrir les chiffres aux seules personnes qui en ont besoin |
| Droit d'opposition | Une modalité d'opposition | Bouton ou lien dans la politique de confidentialité | Oui : la case de `refus.js`, ou votre bouton | Poser la case sur votre page |
| | Des moyens suffisants pour prendre en compte le refus dans la durée | Cookie d'opposition, ou liste repoussoir d'empreintes | Oui : un cookie d'opposition d'un an, pour tout le domaine. DNT et Global Privacy Control valent refus permanent | Pour Safari, qui raccourcit ce cookie, en faire poser un par votre serveur |

## Ce que les chiffres disent d'une personne

Arrondir aussi les totaux rendrait la mesure inutile à un petit site, qui lirait zéro presque chaque jour. Nous les gardons exacts, et nous appuyons sur les trois questions de l'[avis 05/2014 du G29](https://ec.europa.eu/justice/article-29/documentation/opinion-recommendation/files/2014/wp216_fr.pdf) sur l'anonymisation.

**Peut-on isoler une personne ?** Un total ne porte aucun trait : ni page, ni appareil, ni provenance. « 3 visites, 9 pages vues » ne dit pas laquelle a vu quoi. Dès qu'un trait apparaît, y compris dans un objectif, le nombre est arrondi à la dizaine et rien ne se montre sous cinq visiteurs.

**Peut-on relier deux informations sur la même personne ?** Aucun identifiant n'est montré, l'empreinte change chaque jour et d'un domaine à l'autre, et aucun filtre ne croise deux traits. Un entonnoir ou un parcours suit bien plusieurs pages d'une même visite, mais pour cinq visiteurs au moins.

**Peut-on en déduire quelque chose sur quelqu'un ?** Pas à partir d'un rapport pris seul. Quatre limites restent, à connaître surtout si votre site reçoit quelques visites par jour :

- **Comparer des périodes.** L'arrondi bascule d'une dizaine à l'autre. Qui compare un grand nombre de périodes, avec et sans un jour donné, peut retrouver les nombres exacts de ce jour. S'il n'a compté qu'une visite, ce sont ses pages, ses actions, sa durée, son type d'appareil, son navigateur, son système, sa langue et sa provenance ; jamais un nom ni une adresse, que Synalyse n'a pas.
- **Cinq « visiteurs » peuvent être une seule personne** venue cinq jours, puisque l'empreinte change chaque jour. Sur un site très peu visité, ses pages, ses parcours, ses objectifs, son appareil, son navigateur, sa langue et sa provenance apparaissent alors dans les rapports.
- **De fausses visites font nombre.** Qui lit les chiffres et ouvre lui-même le site depuis quatre appareils atteint le seuil avec la première vraie visite, et voit ce qu'elle partage avec les siennes. Les durées étant exactes à partir de cinq visiteurs, il peut aussi en déduire la sienne.
- **La journée en cours** grandit sous les yeux de qui la regarde : l'arrivée d'une visite se voit, avec le nombre de pages vues. Un lien de partage ne la montre pas.

Le détail des visites, lui, reste dans votre base, où l'administrateur du serveur peut le lire. Tant qu'il existe, c'est une donnée personnelle : protégez cet accès, et ne l'exportez pas. Les comptes qui le remplacent sont exacts et n'ont pas de fin : réservez-leur le même accès.

## Changer de mode

**Quitter le mode** ouvre les filtres, les campagnes, les utilisateurs et les enregistrements. Demandez d'abord le consentement de vos visiteurs, et ne chargez `c.js` qu'une fois l'accord donné. Les visites déjà reçues s'ouvrent elles aussi aux filtres, aux canaux et au détail par heure, alors que ces visiteurs n'ont rien accepté. **Créez plutôt un second site dans Synalyse** pour la mesure avec consentement : le premier garde son mode et ses visites. Les campagnes et les identifiants ignorés, eux, ne se retrouvent pas.

**Activer le mode** sur un site déjà mesuré autrement ferme aussitôt ces analyses, y compris pour le passé, et arrête les enregistrements. Rien n'est effacé tout de suite : les fiches, les campagnes et les enregistrements déjà reçus restent dans la base jusqu'à la fin de leur durée de conservation, et redeviennent lisibles si vous quittez le mode. Mais un jour archivé pendant le mode perd pour de bon ses canaux et ses campagnes, et toutes ses listes s'il a moins de cinq visiteurs. Les campagnes des jours archivés avant y restent sans limite de durée. Avant d'activer le mode :

- ramenez la conservation des visites à 760 jours au plus, et réduisez la durée de garde des enregistrements : sa section se ferme ensuite ;
- effacez l'identifiant déjà écrit dans le navigateur de vos visiteurs, par cette ligne placée avant `c.js` : `<script>try { localStorage.removeItem('synalyse_id') } catch (e) {}</script>`.
