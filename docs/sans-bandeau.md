# Mesurer sans bandeau de consentement

La loi demande le consentement du visiteur avant de lire ou d'écrire des informations dans son appareil. La mesure d'audience peut en être dispensée si elle se limite à compter les visites, de façon anonyme, pour le seul éditeur du site. La CNIL a publié en juillet 2025 un [outil d'auto-évaluation](https://www.cnil.fr/sites/default/files/2025-07/outil_d_auto-evaluation_mesure_d_audience.pdf) qui en liste les critères, et tient une [page de référence](https://www.cnil.fr/fr/cookies-et-autres-traceurs/regles/cookies-solutions-pour-les-outils-de-mesure-daudience).

Le mode **« Mesurer sans bandeau de consentement »** de Synalyse suit ces critères. Il est actif pour tout nouveau site et se règle site par site.

**Synalyse n'a été ni évalué ni validé par la CNIL.** Ce document est notre auto-évaluation. Elle ne préjuge pas de l'avis de la CNIL, et ne vaut que si votre site fait aussi sa part, décrite ci-dessous. Elle porte sur la dispense de consentement, pas sur l'ensemble de vos obligations.

## Ce que votre site doit faire

1. **Garder le mode actif** : Réglages du site → « Mesure sans bandeau : oui ». Par l'API : `exempt_mode` à `true` dans `GET /api/v1/projects/{project_id}`.
2. **Informer les visiteurs**, dans la politique de confidentialité. Un texte à adapter :

   > **Mesure d'audience.** Nous comptons les visites de ce site avec Synalyse, installé sur notre serveur. Nous enregistrons la date et l'heure, la page et son titre, le nom du site d'où vous venez, le type d'appareil, le navigateur, le système, la langue, et quelques actions, comme l'envoi d'un formulaire, sans leur contenu. Votre adresse IP sert à calculer une empreinte valable un jour, puis est oubliée : elle n'est ni enregistrée ni transmise. Nous ne pouvons vous reconnaître ni le lendemain, ni sur un autre site. Le détail des visites est gardé 395 jours, puis seuls des totaux par jour restent. Ces chiffres nous servent à améliorer le site (intérêt légitime) et ne sont transmis à personne. Vous pouvez refuser cette mesure ici : …

3. **Permettre le refus**, sur la même page. Cette case suffit :

   ```html
   <label><input type="checkbox" id="mesure"> Compter mes visites dans les statistiques de ce site</label>
   <script>
     var mesure = document.getElementById('mesure');
     mesure.checked = localStorage.getItem('synalyse_optout') !== '1';
     mesure.addEventListener('change', function () {
       if (mesure.checked) localStorage.removeItem('synalyse_optout');
       else localStorage.setItem('synalyse_optout', '1');
     });
   </script>
   ```

   Un site repris de Matomo garde son formulaire d'opposition (`optOutJS`) : Synalyse le sert.

   Le refus est gardé dans le navigateur du visiteur, pour ce site. Safari efface ce que les scripts y ont écrit après sept jours d'utilisation sans clic ni saisie sur le site ([WebKit](https://webkit.org/tracking-prevention/)). Pour un refus plus durable, gardez-le dans un cookie posé par votre serveur, et ne chargez pas `c.js` pour ces visiteurs. Un navigateur qui envoie « Ne pas me pister » (DNT) ou Global Privacy Control n'est jamais compté : il n'a rien à faire.
4. **N'appeler ni `synalyse('identify', …)` ni `synalyse('consent', true)`.** Le serveur ignore ces identifiants, mais les deux appels en écrivent un dans le navigateur, ce qui demande un consentement.
5. **Ne nommer personne** dans une adresse de page, un titre ou le libellé d'une action. Une page `/clients/jeanne-martin` ou un titre « Dossier de Jeanne Martin » entrerait tel quel dans la base. Ne posez pas `c.js` sur ces pages.
6. **S'en tenir à la mesure du site** : améliorer ses pages, son ergonomie, dimensionner le serveur. Rapprocher ces chiffres d'un fichier de clients ou d'une campagne publicitaire sort de la dispense.
7. **Régler les journaux du serveur web** placé devant Synalyse : les adresses IP qu'il écrit ne dépendent pas de Synalyse.
8. **Si vous mesurez le site d'un client**, vous êtes son sous-traitant : proposez-lui un contrat conforme à l'article 28 du RGPD et un point de contact. Synalyse n'en fournit pas encore de modèle.

## Ce qui est gardé d'une visite

| Gardé | Jamais gardé dans ce mode |
|---|---|
| Date et heure | Adresse IP |
| Page : domaine, chemin et titre | Paramètres et ancre de l'adresse, donc ni campagne (`utm_…`) ni identifiant de clic publicitaire |
| Nom du site de provenance (`exemple.fr`), et le type qui s'en déduit : moteur, réseau social, autre site | Adresse complète de provenance, mots recherchés |
| Type d'appareil, famille du navigateur et du système | Versions, modèle d'appareil, taille de l'écran |
| Langue (`fr`) | Pays, région, ville |
| Action : nom, catégorie, libellé, valeur, domaine du lien suivi, numéro d'un objectif Matomo | Toute autre propriété envoyée avec une action |
| Empreinte du jour | Identifiant d'utilisateur, propriétés d'une personne, enregistrement de session |

**L'empreinte du jour** est calculée en mémoire à partir de l'adresse IP, de l'en-tête du navigateur, du site mesuré et d'un sel tiré au hasard chaque jour. Le sel est effacé deux heures après la fin du jour (UTC) et n'entre pas dans les sauvegardes de `bin/backup`. Ensuite, plus rien ne permet de revenir de l'empreinte à l'adresse. La même personne a une autre empreinte le lendemain, et une autre sur chaque site.

Le détail des visites est gardé 395 jours, 760 au plus dans ce mode (vingt-cinq mois). Ensuite, seuls des totaux par jour restent, sans empreinte.

Les mêmes règles valent pour les traceurs Matomo repris (`/matomo.js`, `/matomo.php`), l'import par l'API et la reprise d'un historique Matomo.

## Ce que montrent l'interface et l'API

| Chiffre | Présentation |
|---|---|
| Totaux d'une période : visites, visiteurs, pages vues, événements, par jour | Exacts |
| Durée moyenne, taux de rebond | Exacts à partir de cinq visites, vides en dessous |
| Objectifs : déclenchements, visites converties, taux | Exacts à partir de cinq visites dans la période, vides en dessous |
| Pages, événements, sites de provenance, appareils, navigateurs, systèmes, langues | À la dizaine la plus proche ; les lignes de moins de cinq visiteurs sont réunies dans « Autres » |
| Entonnoirs et parcours | À la dizaine ; les taux se calculent sur ces nombres ; ni visite ni page rare n'y figure |
| Visiteurs en ce moment | À la dizaine ; la dernière visite, à l'heure près |

Sont fermés, pour tout le monde et quel que soit le rôle : les filtres (donc tout croisement entre une page, un appareil, une provenance), les canaux et les campagnes, le détail par heure, la rétention, les fiches de visiteurs et les enregistrements. L'API répond `403` et dit pourquoi ([API](api.md)).

## Fiche d'auto-évaluation

D'après notre auto-évaluation, la solution Synalyse est conforme aux [critères établis par la CNIL](https://www.cnil.fr/fr/cookies-et-autres-traceurs/regles/cookies-solutions-pour-les-outils-de-mesure-daudience), et peut être mise en œuvre sans requérir le consentement des utilisateurs si elle est correctement configurée, c'est-à-dire comme décrit plus haut.

Dans ce mode, elle se limite à la détection de problèmes de navigation, à l'optimisation de l'ergonomie, à l'estimation de la puissance des serveurs nécessaires et à l'analyse des contenus consultés. Elle exclut toute mesure à visée marketing (canaux d'acquisition ou de conversion, campagnes, fraude publicitaire) et toute création de cohorte.

Les écarts avec une mesure technique recommandée par la CNIL sont signalés par **≠** et justifiés.

| Objectif | Critère | Mesure recommandée | Critère respecté | À faire de votre côté |
|---|---|---|---|---|
| Finalité unique : la mesure de l'audience | Instructions pour désactiver ce qui sort du cadre | – | Oui : tout est réuni dans un seul réglage, actif par défaut | Garder le mode actif |
| | Données minimisées : en-têtes HTTP | Version majeure du système et du navigateur | Oui, en gardant moins : aucune version, aucun modèle, aucune taille d'écran | – |
| | Données minimisées : événements | Trois types au plus : page, usage d'une fonction, statistiques de chargement ou de défilement | Oui : deux types, la page vue et l'action (clic, téléchargement, envoi) avec son libellé | Ne nommer personne dans les adresses, titres et libellés |
| Sous-traitance | Accord de traitement des données (article 28 du RGPD) | – | Sans objet sur votre serveur pour vos sites : aucun prestataire n'a accès aux données | Si vous mesurez pour un client, lui proposer cet accord |
| | Aucune mise en commun de données brutes entre clients | – | Oui : chaque site est isolé, avec ses propres empreintes. L'aperçu de plusieurs sites affiche leurs totaux côte à côte, sans rien rapprocher | – |
| | Aucune réutilisation pour le compte du prestataire | – | Oui : Synalyse n'envoie rien à ses auteurs ni à personne | – |
| | Point de contact | – | Questions sur Synalyse : les [tickets du dépôt](https://github.com/GMS64260/synalyse/issues) ; failles : [SECURITY.md](../SECURITY.md) | Donner le vôtre à vos visiteurs et à vos clients |
| Pas de suivi hors du site | Aucun import de données externes | Ni identifiant client, ni UTM, ni identifiant de campagne ; référent limité au domaine ; aucune intégration tierce | Oui : les paramètres d'adresse et les identifiants envoyés ne sont pas lus. Aucun connecteur vers un tiers n'existe | Ne pas en construire avec l'API |
| | Aucun identifiant commun à plusieurs domaines : cookie | Cookie interne au site | Oui : aucun cookie | – |
| | Adresse IP | Localisation à la ville au plus, puis dernier octet retiré | Oui **≠** : aucune localisation. L'adresse entière sert, en mémoire, à calculer l'empreinte et à écarter vos propres visites, puis est oubliée. Elle n'est écrite ni en base ni dans un journal, ce qui protège mieux qu'une adresse tronquée puis gardée | Régler les journaux du serveur web |
| | Empreinte | Une part propre au site, une part propre au temps | Oui : l'identifiant du site et le sel du jour | – |
| | Aucune information personnelle tirée de la page | Ni formulaire ni saisie | Oui : le traceur ne lit aucun champ | Ne pas en envoyer dans un libellé |
| | Aucune mesure unifiée de couverture (« reach ») | Désactivation | Oui : cette fonction n'existe pas | – |
| Statistiques anonymes seulement | Rapports et exports anonymes | Arrondi à la dizaine, ou analyse d'anonymat | Oui **≠** : toutes les listes sont arrondies à la dizaine. Les totaux d'une période et les objectifs restent exacts, avec l'analyse ci-dessous | – |
| | Anonymes quels que soient les critères choisis | – | Oui : aucun filtre, aucun croisement | – |
| | Aucun suivi de la navigation d'une personne | Pas de rejeu de session | Oui : ni enregistrement, ni fiche, ni liste de visites | – |
| Droit d'opposition | Une modalité d'opposition | Bouton ou lien dans la politique de confidentialité | Oui : la case ci-dessus, ou `synalyse('optout')` | Poser la case sur votre page |
| | Refus pris en compte dans la durée | Cookie d'opposition ou liste d'empreintes | Oui **≠** : le refus est gardé dans le stockage local du navigateur, que le visiteur garde jusqu'à ce qu'il l'efface, sauf sous Safari (voir plus haut). DNT et Global Privacy Control valent refus permanent | Pour Safari, garder le refus dans un cookie de votre serveur |

## Pourquoi les chiffres sont anonymes

Arrondir aussi les totaux rendrait la mesure inutile à un petit site, qui lirait zéro presque chaque jour. Nous les gardons exacts et nous appuyons sur les trois questions de l'[avis 05/2014 du G29](https://ec.europa.eu/justice/article-29/documentation/opinion-recommendation/files/2014/wp216_fr.pdf) sur l'anonymisation.

**Peut-on isoler une personne ?** Un total ne porte aucun trait : ni page, ni appareil, ni provenance. « 3 visites, 9 pages vues » ne dit pas laquelle a vu quoi. Dès qu'un trait apparaît, les nombres sont arrondis à la dizaine et les petits effectifs réunis. Un objectif associe un total à une action : sous cinq visites dans la période, il n'est pas montré.

**Peut-on relier deux informations sur la même personne ?** Non. Aucun identifiant n'est montré, l'empreinte change chaque jour et d'un site à l'autre, et aucun filtre ne croise deux traits.

**Peut-on en déduire quelque chose sur quelqu'un ?** Pas à partir des chiffres seuls. Il reste des cas limites, que voici :

- **Un jour d'une seule visite** montre combien de pages elle a vues. Qui saurait déjà que telle personne est venue seule ce jour-là apprendrait ce nombre, mais ni les pages, ni l'appareil.
- **Cinq « visiteurs » peuvent être une seule personne** venue cinq jours : l'empreinte change chaque jour. Une ligne de liste peut donc apparaître pour une seule personne, sans rien dire d'autre d'elle.
- **Comparer beaucoup de périodes** qui se recouvrent peut laisser deviner l'effectif exact d'une ligne : l'arrondi bascule d'une dizaine à l'autre. On y lirait qu'une page a été vue une fois tel jour, sans savoir par qui.
- **La journée en cours** grandit sous les yeux de qui la regarde : une visite de plus se voit, sans aucun trait.
- **Un objectif rare** peut désigner quelqu'un que vous connaissez déjà : « une demande de devis » le jour où vous en avez reçu une. Vous n'apprenez rien de plus que par la demande elle-même.

Le détail des visites, lui, reste dans votre base, où l'administrateur du serveur peut le lire. Tant qu'il existe, c'est une donnée personnelle : protégez cet accès, et ne l'exportez pas.

## Changer de mode

**Quitter le mode** ouvre les filtres, les campagnes, les utilisateurs et les enregistrements. Demandez d'abord le consentement de vos visiteurs, et ne chargez `c.js` qu'une fois l'accord donné. Les visites déjà reçues gardent ce qu'elles avaient : les campagnes et les identifiants ignorés ne se retrouvent pas.

**Activer le mode** sur un site déjà mesuré autrement ferme aussitôt ces analyses, y compris pour le passé, et arrête les enregistrements. Rien n'est effacé : les fiches, les campagnes et les enregistrements déjà reçus restent dans la base jusqu'à la fin de leur durée de conservation, et redeviennent lisibles si vous quittez le mode. Raccourcissez ces durées pour les faire partir plus tôt. Les identifiants déjà écrits dans les navigateurs de vos visiteurs y restent aussi : appelez `synalyse('consent', false)` sur vos pages pour les effacer. Si la conservation dépasse 760 jours, réduisez-la d'abord.
