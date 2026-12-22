# Mesurer le site d'un client : le contrat de sous-traitance

Vous mesurez le site d'un autre avec votre Synalyse ? Pour le RGPD, il est le responsable du traitement et vous êtes son sous-traitant. L'article 28 demande un contrat écrit entre vous.

Le plus simple est de reprendre les **clauses types de la Commission européenne** ([décision d'exécution (UE) 2021/915](https://eur-lex.europa.eu/eli/dec_impl/2021/915/oj/fra)), et d'y joindre les annexes ci-dessous. Elles s'emploient telles quelles : leur clause 2 interdit de les modifier, mais permet de les glisser dans un contrat plus large, une proposition d'hébergement par exemple.

Ce modèle ne vaut que pour le mode [« Mesurer sans bandeau »](sans-bandeau.md). Il n'est pas un avis juridique : relisez-le avec votre client, et ne signez que ce que vous faites vraiment.

## Les choix à faire dans les clauses

| Clause | Choix |
|---|---|
| 1 a), 8 c) 4), 9.1 b) et c), 9.2 | **Option 1**, le RGPD. L'autre vise les institutions de l'Union |
| 5 (facultative) | À retirer, sauf si une autre entité doit pouvoir adhérer au contrat |
| 7.7 a) | **Option 2**, autorisation générale : vous prévenez votre client avant de changer d'hébergeur, il peut s'y opposer. Durée à écrire à la place du crochet : trente jours, par exemple |

## Annexe I : liste des parties

| | Responsable du traitement | Sous-traitant |
|---|---|---|
| Nom | [votre client] | [vous] |
| Adresse | […] | […] |
| Personne de contact : nom, fonction, coordonnées | […] | […] |
| Délégué à la protection des données, s'il y en a un | […] | […] |
| Signature et date | […] | […] |

## Annexe II : description du traitement

- **Personnes concernées** : les visiteurs de [adresse du site].
- **Données traitées** : date et heure ; page vue (domaine et chemin) ; nom du site de provenance ; type d'appareil, navigateur, système ; langue ; actions sur le site, par leur seul nom ; empreinte valable un jour. L'adresse IP sert à calculer l'empreinte, en mémoire, puis est oubliée.
- **Données sensibles** : aucune n'est recherchée. [Si le sujet du site en révèle, par exemple la santé, un culte ou un syndicat, une page lue en dit déjà long : écrivez-le ici, et raccourcissez la conservation.]
- **Nature du traitement** : réception, enregistrement, calcul de statistiques, sauvegarde, effacement.
- **Finalité** : compter les visites du site pour son éditeur, afin d'améliorer ses pages et de dimensionner le serveur. Ni publicité, ni croisement avec un autre site ou un fichier de clients, ni usage par le sous-traitant pour son propre compte.
- **Durée** : celle du contrat. Le détail d'une visite est gardé [395] jours. Ensuite, il reste jusqu'à la fin du contrat des comptes par jour, sans empreinte : visites en tout, et par page, page d'entrée, page de sortie, action, provenance, appareil, navigateur, système et langue. Un jour de moins de cinq visiteurs ne garde que ses totaux. Les sauvegardes sont gardées [durée].

## Annexe III : mesures de sécurité

Les clauses demandent une description concrète. Le texte sans crochets est vrai pour toute installation à jour de Synalyse ; ce qui est entre crochets dépend de vous.

| Objet | Mesure |
|---|---|
| Pseudonymisation | L'empreinte d'un visiteur mêle l'adresse IP, le navigateur, le domaine visité et un sel tiré au hasard chaque jour. Le sel est effacé deux heures après la fin du jour (UTC) et n'entre pas dans les sauvegardes de `bin/backup`. [Si vous avez repris un historique, de Matomo par exemple : l'empreinte de ces visites vient de leur ancien numéro de visiteur, sans sel, et le numéro de visite de Matomo reste jusqu'à la suppression du site] |
| Minimisation | Mode « sans bandeau » actif : ni adresse IP, ni titre de page, ni paramètre d'adresse, ni pays, ni identifiant gardés ; aucun cookie, sauf pour garder le choix du visiteur (son refus, ou son accord avec les commandes de Matomo). Listes, objectifs, entonnoirs et parcours à la dizaine, rien sous cinq visiteurs, aucun filtre |
| Accès | Mots de passe hachés (Argon2id), connexions bloquées après des échecs répétés, jetons d'API gardés sous forme d'empreinte. [Personnes qui ont un compte] |
| Cloisonnement | Chaque site a ses propres empreintes. Un compte ne voit que les sites de son organisation. [Si vous ouvrez un compte à vos clients : une organisation par client] |
| Traçabilité | Connexions, jetons, réglages, suppressions et accès du support inscrits dans un journal gardé un an au moins. [Avec deux rôles PostgreSQL : l'application ne peut ni le modifier ni l'effacer] |
| Transport | [HTTPS devant Synalyse ; TLS vers PostgreSQL s'il est sur une autre machine] |
| Stockage | [Lieu d'hébergement ; chiffrement du disque, ou son absence ; accès au serveur] |
| Disponibilité | [Sauvegarde chaque nuit par `bin/backup`, chiffrée avant toute copie hors du serveur ; dernier essai de restauration par `bin/restore` : date] |
| Mises à jour | [Délai d'installation d'un correctif de sécurité] |
| Conservation | Effacement automatique du détail à l'échéance de l'annexe II |

**Assistance au responsable du traitement**

- Une demande d'un visiteur (accès, effacement, opposition) lui est transmise sans délai. Synalyse ne sait pas retrouver les visites d'une personne : rien ne la suit d'un jour à l'autre, et son adresse n'est pas gardée [sauf dans un historique repris, si elle donne son ancien numéro de visiteur]. Le refus se fait par la case décrite dans [le guide](sans-bandeau.md).
- Une violation de données lui est signalée [sous 48 heures] après sa découverte : ce qui s'est passé, les données et le nombre de personnes touchés, les suites probables, les mesures prises, et un contact.
- À la fin du contrat, le responsable du traitement dit s'il veut d'abord récupérer ses données [aucune commande ne les exporte : elles s'extraient de la base]. Le sous-traitant supprime ensuite le site (Réglages du site → « Supprimer ce site ») : la mesure s'arrête aussitôt, et toutes ses données sont effacées de la base [en moins de deux heures pour un site ordinaire]. Il le lui confirme par écrit, avec la date de fin inscrite au journal d'audit et celle où la dernière sauvegarde aura disparu, [durée] plus tard.

## Annexe IV : sous-traitants ultérieurs

Avec l'option 2 de la clause 7.7, cette liste est celle que votre client accepte en signant.

| Nom | Adresse (hors de l'Espace économique européen : voir la clause 7.8) | Contact | Ce qu'il fait, jusqu'à quand, et ses mesures de sécurité |
|---|---|---|---|
| [hébergeur du serveur] | […] | […] | Héberge la machine et son disque, pendant tout le contrat [lien vers ses mesures] |
| [stockage des sauvegardes, s'il n'est pas chez vous] | […] | […] | [Garde des copies chiffrées pendant [durée] ; lien vers ses mesures] |
