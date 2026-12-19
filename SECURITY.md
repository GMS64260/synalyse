# Sécurité

Synalyse recueille des données d'audience et des enregistrements de session : une faille peut exposer les visiteurs des sites mesurés, pas seulement les comptes de l'instance. Merci de la signaler en privé.

## Versions suivies

Aucune version n'est encore publiée. En attendant, seule la branche `main` reçoit les correctifs.

| Version | Correctifs de sécurité |
|---|---|
| `main` | oui |
| dernière version publiée (`0.x`) | oui, dans une nouvelle version `0.x` |
| versions antérieures | non : passez à la dernière version |

Avant la version 1.0, un correctif n'est pas reporté sur les versions précédentes. Les notes de version signalent les correctifs de sécurité et les éventuelles étapes de mise à jour (migrations, jetons à recréer).

## Signaler une vulnérabilité

N'ouvrez ni ticket, ni demande de fusion, ni discussion publics.

Passez par le signalement privé de GitHub : onglet **Security** du dépôt, bouton **Report a vulnerability** (<https://github.com/GMS64260/synalyse/security/advisories/new>). Le signalement n'est visible que des mainteneurs. Il devient un avis de sécurité, dont la rédaction et le correctif se discutent avec vous en privé.

Pour un signalement utile, indiquez :

- la version ou le commit, et la configuration concernée (rôles des serveurs, mandataire, `SYNALYSE_TRUSTED_PROXIES`, une ou deux connexions à la base) ;
- les étapes pour reproduire, avec une preuve de concept minimale ;
- l'impact : ce qu'un attaquant obtient, avec quel accès de départ (aucun, visiteur d'un site mesuré, lecteur, jeton d'une portée donnée, compte du support…).

N'y joignez aucune donnée personnelle réelle. Ne testez que sur une instance que vous exploitez : `bin/dev run` en démarre une en local.

## Délais visés

Synalyse est un petit projet. Ces délais sont des objectifs, comptés en jours ouvrés à partir du signalement :

| Étape | Délai visé |
|---|---|
| Accusé de réception | 3 jours |
| Première évaluation : vulnérabilité confirmée ou non, gravité (CVSS) | 10 jours |
| Correctif publié, gravité critique ou élevée | 30 jours |
| Correctif publié, gravité moyenne ou faible | 90 jours, ou la version suivante |

Le correctif publié, l'avis de sécurité est rendu public sur GitHub, avec un identifiant CVE pour les gravités moyennes et au-delà. Sans correctif, la publication se fait au plus tard 90 jours après le signalement, sauf accord avec vous. Vous êtes cité dans l'avis si vous le souhaitez.

## Périmètre

Sont concernés le serveur (API, collecte, compatibilité Matomo, interface web), le traceur `c.js` et l'enregistreur de session, le lecteur d'enregistrements, les scripts `bin/backup` et `bin/restore`, et l'image publiée sur ghcr.io.

Sont des vulnérabilités, en particulier :

- un contournement d'autorisation : rôle, rôle par projet, portée d'un jeton, accès du support, lecture ou modification d'un autre projet ou d'une autre organisation ;
- une injection (SQL, en-têtes), un script exécuté dans l'interface ou dans le lecteur d'enregistrements ;
- tout manquement aux engagements envers les visiteurs : adresse IP d'un visiteur stockée ou journalisée, écriture dans son navigateur sans consentement, contenu masqué qui sort dans un enregistrement, sel de l'empreinte des visiteurs qui sort de la base (sauvegarde, journal, réplica) ;
- un secret qui apparaît dans un journal, le journal d'audit, une réponse ou un message d'erreur.

Hors périmètre :

- une instance exploitée par un tiers : signalez-lui directement. Son contact figure dans `/.well-known/security.txt` quand il l'a configuré (voir ci-dessous) ;
- une vulnérabilité d'une dépendance, sans effet propre à Synalyse : signalez-la à son projet. Les avis RustSec sont suivis par `cargo deny`, en CI à chaque changement et chaque lundi ;
- un rapport d'outil automatique sans démonstration d'un impact.

## Pour les exploitants : `security.txt`

Une instance publie `/.well-known/security.txt` (RFC 9116) quand l'exploitant donne son contact dans `SYNALYSE_SECURITY_CONTACT` : une ou plusieurs valeurs séparées par des virgules, chacune une adresse électronique (servie en `mailto:`), une URI `mailto:`, `tel:` ou une adresse `https://`.

```
SYNALYSE_SECURITY_CONTACT=securite@exemple.fr,https://exemple.fr/securite
```

Le fichier donne ces contacts, `Preferred-Languages: fr, en`, l'adresse canonique quand `SYNALYSE_BASE_URL` est en `https`, et une date d'expiration recalculée à chaque réponse : minuit UTC du jour, plus 180 jours. Sans la variable, l'adresse répond `404` : Synalyse n'invente aucun contact. Ce contact est celui de l'exploitant de l'instance, pas celui du projet.
