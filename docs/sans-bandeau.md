# Mesurer sans bandeau de consentement

La loi demande le consentement du visiteur avant de lire ou d'écrire des informations dans son appareil. La mesure d'audience peut en être dispensée si elle se limite à compter les visites, de façon anonyme, pour le seul éditeur du site. La CNIL a publié en juillet 2025 un [outil d'auto-évaluation](https://www.cnil.fr/sites/default/files/2025-07/outil_d_auto-evaluation_mesure_d_audience.pdf) qui en liste les critères, et tient une [page de référence](https://www.cnil.fr/fr/cookies-et-autres-traceurs/regles/cookies-solutions-pour-les-outils-de-mesure-daudience).

Le mode **« Mesurer sans bandeau de consentement »** de Synalyse suit ces critères. Il est actif pour tout nouveau site et se règle site par site.

**Synalyse n'a été ni évalué ni validé par la CNIL.** Ce document est notre auto-évaluation. Elle ne préjuge pas de l'avis de la CNIL, et ne vaut que si votre site fait aussi sa part, décrite ci-dessous. Elle porte sur la dispense de consentement, pas sur l'ensemble de vos obligations.

## Ce que votre site doit faire

1. **Garder le mode actif** : Réglages du site → « Mesure sans bandeau : oui ». Par l'API : `exempt_mode` à `true` dans `GET /api/v1/projects/{project_id}`.
2. **Informer les visiteurs**, dans la politique de confidentialité. Un texte à adapter :

   > **Mesure d'audience.** Nous comptons les visites de ce site avec Synalyse, installé sur notre serveur. Nous enregistrons la date et l'heure, la page, le nom du site d'où vous venez, le type d'appareil, le navigateur, le système, la langue, et quelques actions, comme l'envoi d'un formulaire, sans leur contenu. Votre adresse IP sert à calculer une empreinte valable un jour, puis est oubliée : elle n'est ni enregistrée ni transmise. Nous ne pouvons vous reconnaître ni le lendemain, ni sur un autre site. Le détail des visites est gardé 395 jours ; ensuite, il ne reste que des comptes par jour : combien de visites en tout, et par page, provenance, appareil, navigateur, langue et action. Ces chiffres nous servent à améliorer le site (intérêt légitime) et ne sont transmis à personne. Vous pouvez refuser cette mesure ici :

3. **Permettre le refus**, sur la même page. Collez cette ligne à l'endroit où la case doit apparaître :

   ```html
   <script src="https://votre-synalyse.exemple/refus.js"></script>
   ```

   Elle affiche une phrase et une case « M'opposer à la mesure d'audience », en anglais si la page est en anglais (`<html lang="en">`) ; `refus.js?showIntro=0` retire la phrase. Pour un bouton à vous, sur une page qui charge `c.js` : `synalyse('optout')`, puis `synalyse('optout', false)` pour revenir sur le refus.

   Le refus est gardé un an dans le navigateur du visiteur, par un cookie valable pour le domaine et ses sous-domaines. Safari efface ce que les scripts ont écrit après sept jours d'utilisation sans clic ni saisie sur le site ([WebKit](https://webkit.org/tracking-prevention/)). Pour un refus plus durable, faites poser par votre serveur un cookie `mtm_consent_removed`, lisible par les scripts : `c.js` le respecte aussi. Il a le nom de celui de Matomo : un site repris de Matomo garde les refus déjà donnés, et son formulaire (`optOutJS`), que Synalyse sert.

   Un navigateur qui envoie « Ne pas me pister » (DNT) ou Global Privacy Control n'est jamais compté : il n'a rien à faire.
4. **N'appeler ni `synalyse('identify', …)` ni `synalyse('consent', true)`.** Le serveur ignore ces identifiants, mais les deux appels en écrivent un dans le navigateur, ce qui demande un consentement.
5. **Ne nommer personne** dans une adresse de page ni dans le nom d'une action. Une page `/clients/jeanne-martin` entrerait telle quelle dans la base : ne posez pas `c.js` sur ces pages. Sur une application à page unique, `c.js` suit aussi les changements d'adresse : ajoutez `data-manual` à la balise, et appelez `synalyse('page')` sur les seules pages à compter.
6. **S'en tenir à la mesure du site** : améliorer ses pages, son ergonomie, dimensionner le serveur. Rapprocher ces chiffres d'un fichier de clients ou d'une campagne publicitaire sort de la dispense.
7. **Ouvrir les chiffres aux seules personnes qui en ont besoin**, surtout si le site reçoit quelques visites par jour ([les limites de l'anonymat](#ce-que-les-chiffres-disent-dune-personne)).
8. **Régler les journaux du serveur web** placé devant Synalyse : les adresses IP qu'il écrit ne dépendent pas de Synalyse.
9. **Si vous mesurez le site d'un client**, vous êtes son sous-traitant : proposez-lui un contrat conforme à l'article 28 du RGPD et un point de contact. Synalyse n'en fournit pas encore de modèle.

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

**L'empreinte du jour** est calculée en mémoire à partir de l'adresse IP, de l'en-tête du navigateur, du domaine visité et d'un sel tiré au hasard chaque jour. Le sel est effacé deux heures après la fin du jour (UTC) et n'entre pas dans les sauvegardes de `bin/backup`. Ensuite, plus rien ne permet de revenir de l'empreinte à l'adresse. La même personne a une autre empreinte le lendemain, et une autre sur chaque domaine, même quand un seul site Synalyse en réunit plusieurs. Un sous-domaine suit son domaine.

**Le détail des visites** est gardé 395 jours, 760 au plus dans ce mode (vingt-cinq mois). Ensuite, il ne reste que des comptes par jour, sans empreinte et sans limite de durée : les totaux, et le nombre de visites par page, action, provenance, appareil, navigateur, système et langue. Un jour de moins de cinq visites ne garde que ses totaux.

**Les traceurs Matomo repris** (`/matomo.js`, `/matomo.php`), l'import par l'API et la reprise d'un historique Matomo suivent les mêmes règles, avec une différence : l'empreinte d'une visite importée vient de l'identifiant que vous envoyez (`visitor`), sans sel. Qui connaît cet identifiant et lit la base retrouverait les visites de la personne, jour après jour. Envoyez un numéro tiré au hasard, jamais une adresse e-mail ni un numéro de client. La reprise Matomo garde aussi le numéro de visite de Matomo.

## Ce que montrent l'interface et l'API

| Chiffre | Présentation |
|---|---|
| Totaux d'une période : visites, visiteurs, pages vues, événements, par jour | Exacts |
| Durée moyenne, taux de rebond | Exacts à partir de cinq visites, vides en dessous |
| Pages, événements, sites de provenance, appareils, navigateurs, systèmes, langues | À la dizaine la plus proche ; les lignes de moins de cinq visiteurs sont réunies dans « Autres » |
| Objectifs, entonnoirs et parcours | À la dizaine, rien sous cinq visites ; les taux et les abandons se calculent sur ces nombres. Le temps médian entre deux étapes est exact à partir de cinq visites |
| Visiteurs en ce moment | À la dizaine ; la dernière visite, à l'heure près |

Sont fermés, pour tout le monde et quel que soit le rôle : les filtres (donc tout croisement entre une page, un appareil, une provenance), les canaux et les campagnes, le détail par heure, la rétention, les fiches de visiteurs et les enregistrements. L'API répond `403` et dit pourquoi ([API](api.md)).

## Fiche d'auto-évaluation

D'après notre auto-évaluation, la solution Synalyse est conforme aux [critères établis par la CNIL](https://www.cnil.fr/fr/cookies-et-autres-traceurs/regles/cookies-solutions-pour-les-outils-de-mesure-daudience), et peut être mise en œuvre sans requérir le consentement des utilisateurs si elle est correctement configurée, c'est-à-dire comme décrit plus haut.

Dans ce mode, elle se limite à la détection de problèmes de navigation, à l'optimisation de l'ergonomie, à l'estimation de la puissance des serveurs nécessaires et à l'analyse des contenus consultés. Elle exclut toute mesure à visée marketing (canaux d'acquisition ou de conversion, campagnes, fraude publicitaire) et toute création de cohorte.

Les critères sont cités d'après l'outil de la CNIL. Les écarts avec une mesure technique qu'elle recommande sont signalés par **≠** et justifiés.

| Objectif | Critère | Mesure recommandée | Critère respecté | À faire de votre côté |
|---|---|---|---|---|
| Finalité unique : la mesure de l'audience | Instructions pour désactiver toute fonctionnalité qui sort du cadre déterminé | – | Oui : tout est réuni dans un seul réglage, actif par défaut | Garder le mode actif |
| | Les données collectées sont minimisées au regard de la finalité | En-têtes HTTP : version majeure du système et du navigateur, par exemple | Oui, en gardant moins : aucune version, aucun modèle, aucune taille d'écran | – |
| | | Trois types d'événements au plus : page, usage d'une fonctionnalité, statistiques de chargement ou de défilement | Oui : deux types, la page vue et l'action, par son seul nom. Ni titre, ni libellé, ni destination d'un lien | Ne nommer personne dans les adresses de page ni les noms d'action |
| Sous-traitance | Un accord de traitement des données standard, avec les mentions de l'article 28 du RGPD | – | Sans objet sur votre serveur pour vos sites : aucun prestataire n'a accès aux données | Si vous mesurez pour un client, lui proposer cet accord |
| | Aucune mise en commun de données brutes provenant de plusieurs clients | – | Oui : chaque site est isolé, avec ses propres empreintes. L'aperçu de plusieurs sites affiche leurs totaux côte à côte, sans rien rapprocher | – |
| | Aucune réutilisation des données pour le propre compte du prestataire | – | Oui : Synalyse n'envoie rien à ses auteurs ni à personne | – |
| | Un point de contact pour les questions et réclamations | – | Questions sur Synalyse : les [tickets du dépôt](https://github.com/GMS64260/synalyse/issues) ; failles : [SECURITY.md](../SECURITY.md) | Donner le vôtre à vos visiteurs et à vos clients |
| Pas de suivi hors du site | Aucun import de données externes n'est possible | Ni collecte ni import d'identifiant client, d'UTM ou d'identifiant de campagne ; référent limité au domaine ; aucune intégration avec des outils tiers | Oui **≠** : la collecte ne lit ni les paramètres d'adresse ni les identifiants envoyés, le référent se limite au domaine, et aucun connecteur n'existe. L'import d'événements datés et la reprise Matomo restent ouverts, pour l'historique de ce même site ; ni campagne ni utilisateur n'y sont gardés | N'importer que l'historique de ce site, sans identifiant de client. Ne pas construire de connecteur avec l'API |
| | Aucun identifiant permettant un suivi à travers plusieurs domaines n'est utilisé | Cookie : interne au site | Oui : aucun cookie de mesure. Le seul cookie est celui du refus | – |
| | | Adresse IP : localisation à la ville au plus, puis dernier octet retiré | Oui **≠** : aucune localisation. L'adresse entière sert, en mémoire, à calculer l'empreinte et à écarter vos propres visites, puis est oubliée. Elle n'est écrite ni en base ni dans un journal, ce qui protège mieux qu'une adresse tronquée puis gardée | Régler les journaux du serveur web |
| | | Empreinte : une composante propre au site, par exemple le domaine visité, et une composante temporelle | Oui : le domaine visité et le sel du jour | – |
| | | Aucun marquage qui récupère des informations personnelles, par un formulaire par exemple | Oui : le traceur ne lit aucun champ | – |
| | Aucune mesure unifiée du taux de couverture (« reach ») d'un contenu | Désactivation de ces outils | Oui : cette fonction n'existe pas | – |
| Statistiques anonymes seulement | L'ensemble des rapports, à l'écran comme à l'export, comportent uniquement des statistiques anonymes | Agrégation et présentation à la dizaine la plus proche ; à défaut, une analyse qui justifie le caractère anonyme | Oui **≠** : tout nombre qui porte un trait d'une visite est à la dizaine : listes, objectifs, entonnoirs, parcours. Les totaux d'une période restent exacts, avec l'analyse ci-dessous | – |
| | L'anonymisation est effective quels que soient les critères de sélection choisis (une combinaison de critères ne doit pas permettre d'isoler un utilisateur) | – | Oui **≠** : aucun filtre, donc aucune combinaison de page, d'appareil ou de provenance. Seule la période se choisit : sur un site très peu visité, en comparer beaucoup peut isoler une visite, sans dire de qui ([voir ci-dessous](#ce-que-les-chiffres-disent-dune-personne)) | Ouvrir les chiffres aux seules personnes qui en ont besoin |
| | Aucun suivi de la navigation d'un utilisateur unique n'est possible | Pas de rejeu de session | Oui : ni enregistrement, ni fiche, ni liste de visites | – |
| Droit d'opposition | Une modalité d'opposition | Bouton ou lien dans la politique de confidentialité | Oui : la case de `refus.js`, ou votre bouton | Poser la case sur votre page |
| | Des moyens suffisants pour prendre en compte le refus dans la durée | Cookie d'opposition, ou liste repoussoir d'empreintes | Oui : un cookie d'opposition d'un an, pour tout le domaine. DNT et Global Privacy Control valent refus permanent | Pour Safari, qui raccourcit ce cookie, en faire poser un par votre serveur |

## Ce que les chiffres disent d'une personne

Arrondir aussi les totaux rendrait la mesure inutile à un petit site, qui lirait zéro presque chaque jour. Nous les gardons exacts, et nous appuyons sur les trois questions de l'[avis 05/2014 du G29](https://ec.europa.eu/justice/article-29/documentation/opinion-recommendation/files/2014/wp216_fr.pdf) sur l'anonymisation.

**Peut-on isoler une personne ?** Un total ne porte aucun trait : ni page, ni appareil, ni provenance. « 3 visites, 9 pages vues » ne dit pas laquelle a vu quoi. Dès qu'un trait apparaît, y compris dans un objectif, le nombre est arrondi à la dizaine et rien ne se montre sous cinq visites.

**Peut-on relier deux informations sur la même personne ?** Aucun identifiant n'est montré, l'empreinte change chaque jour et d'un domaine à l'autre, et aucun filtre ne croise deux traits. Un entonnoir ou un parcours suit bien plusieurs pages d'une même visite, mais pour cinq visites au moins.

**Peut-on en déduire quelque chose sur quelqu'un ?** Pas à partir d'un rapport pris seul. Trois limites restent, à connaître surtout si votre site reçoit quelques visites par jour :

- **Comparer des périodes.** L'arrondi bascule d'une dizaine à l'autre. Qui compare un grand nombre de périodes, avec et sans un jour donné, peut retrouver les nombres exacts de ce jour. S'il n'a compté qu'une visite, ce sont ses pages, ses actions, sa durée, son navigateur, sa langue et sa provenance ; jamais un nom ni une adresse, que Synalyse n'a pas.
- **Cinq « visiteurs » peuvent être une seule personne** venue cinq jours, puisque l'empreinte change chaque jour. Sur un site très peu visité, ses pages, son navigateur, sa langue et sa provenance apparaissent alors dans les listes.
- **La journée en cours** grandit sous les yeux de qui la regarde : l'arrivée d'une visite se voit, avec le nombre de pages vues.

Le détail des visites, lui, reste dans votre base, où l'administrateur du serveur peut le lire. Tant qu'il existe, c'est une donnée personnelle : protégez cet accès, et ne l'exportez pas.

## Changer de mode

**Quitter le mode** ouvre les filtres, les campagnes, les utilisateurs et les enregistrements. Demandez d'abord le consentement de vos visiteurs, et ne chargez `c.js` qu'une fois l'accord donné. Les visites déjà reçues s'ouvrent elles aussi aux filtres, aux canaux et au détail par heure, alors que ces visiteurs n'ont rien accepté. **Créez plutôt un second site dans Synalyse** pour la mesure avec consentement : le premier garde son mode et ses visites. Les campagnes et les identifiants ignorés, eux, ne se retrouvent pas.

**Activer le mode** sur un site déjà mesuré autrement ferme aussitôt ces analyses, y compris pour le passé, et arrête les enregistrements. Rien n'est effacé : les fiches, les campagnes et les enregistrements déjà reçus restent dans la base jusqu'à la fin de leur durée de conservation, et redeviennent lisibles si vous quittez le mode. Les campagnes des jours déjà archivés y restent sans limite de durée. Avant d'activer le mode :

- ramenez la conservation des visites à 760 jours au plus, et réduisez la durée de garde des enregistrements : sa section se ferme ensuite ;
- effacez l'identifiant déjà écrit dans le navigateur de vos visiteurs, par cette ligne placée avant `c.js` : `<script>try { localStorage.removeItem('synalyse_id') } catch (e) {}</script>`.
