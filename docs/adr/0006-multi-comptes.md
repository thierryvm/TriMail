# ADR 0006 — Plusieurs comptes et plusieurs fournisseurs de messagerie

- **Date** : 29 novembre 2026
- **Statut** : proposée

## Contexte

TriMail vise d'abord la boîte Hotmail de Thierry via Microsoft Graph
(ADR 0004). Thierry veut pouvoir gérer **plusieurs comptes**, y compris hors
Microsoft (Gmail, autres hébergeurs). Il faut le prévoir maintenant pour que le
cœur ne soit pas soudé à Graph, sans pour autant construire tout de suite des
connecteurs dont on n'a pas besoin.

Contraintes reprises des ADR précédentes : jetons dans le trousseau du système
uniquement (ADR 0005), cœur sans dépendance d'interface (ADR 0003), aucune
action destructive sans `--dry-run` d'abord.

## Options étudiées

1. **Tout passer par IMAP** : un seul protocole pour tous les comptes, y compris
   Outlook.com (IMAP + XOAUTH2). Mais IMAP ne gère ni les règles côté serveur, ni
   les catégories, ni le dossier « Courrier indésirable » avec la même finesse
   que Graph ; on perdrait ce qui fait l'intérêt de TriMail pour Hotmail.
2. **Un trait commun, un connecteur par famille** : `MailProvider` dans le cœur,
   implémenté par Graph (comptes Microsoft), puis par l'API Gmail ou par IMAP
   avec XOAUTH2 (autres comptes). Chaque connecteur annonce ce qu'il sait faire.
3. **Graph seulement, multi-comptes Microsoft** : le plus simple, mais ferme la
   porte à Gmail et oblige à tout refaire plus tard.

## Décision

**Option 2.** Le cœur définit un trait `MailProvider` et un modèle neutre
(compte, dossier, message, règle). Les connecteurs sont des implémentations :

| Connecteur | Comptes | Authentification | Ordre |
| --- | --- | --- | --- |
| `graph` | Hotmail, Outlook.com, Live | OAuth PKCE, autorité `consumers` (ADR 0004) | 1er |
| `gmail` | Gmail | OAuth PKCE (client « application de bureau » Google) | plus tard |
| `imap` | autres hébergeurs | XOAUTH2 si possible, sinon mot de passe d'application | plus tard |

- **Capacités explicites** : chaque connecteur expose ce qu'il supporte (règles
  serveur, catégories, déplacement, dossier spam…). Le tri et l'interface
  consultent ces capacités au lieu de supposer que tout existe ; une action non
  supportée renvoie une erreur typée, jamais un échec silencieux.
- **Un compte = un identifiant stable** : `provider` + identifiant immuable
  (`oid`/`sub` côté Microsoft, `sub` côté Google). Jamais l'adresse e-mail, qui
  peut changer et ne doit pas apparaître dans les logs.
- **Trousseau** : une entrée par compte, service `trimail`, nom
  `<provider>:<id stable>`, contenant le jeton de rafraîchissement (ADR 0005).
  Supprimer un compte supprime son entrée.
- **Liste des comptes** : un fichier de configuration local ne contient que des
  métadonnées non secrètes (provider, id stable, libellé choisi par Thierry).
  Aucun jeton, aucun mot de passe.
- **Isolation** : une opération porte toujours sur un compte nommé. Aucune
  commande ne déplace ou ne supprime des messages sur plusieurs comptes à la
  fois sans les lister en `--dry-run` d'abord.
- **Mot de passe d'application IMAP** : dernier recours, stocké lui aussi dans le
  trousseau, avec un avertissement clair (accès complet à la boîte, révocable
  chez l'hébergeur).

## Conséquences

- Le premier livrable reste Graph seul ; le trait est posé dès le passage en
  espace de travail (`trimail-core`), sans connecteur Gmail ni IMAP.
- Gmail impose une vérification Google pour les scopes sensibles (`gmail.modify`)
  au-delà d'un usage personnel en mode test ; à réévaluer au moment de ce
  connecteur, dans son propre ADR.
- Les crates IMAP, Gmail ou OAuth supplémentaires seront proposées dans la PR de
  chaque connecteur et attendront l'accord de Thierry.
- Une revue sécurité dédiée accompagnera chaque nouveau connecteur
  (authentification, stockage, portée des scopes).
- Risque : un trait trop calqué sur Graph rendrait IMAP pénible. Parade : garder
  le modèle neutre minimal et laisser les capacités dire ce qui manque.
