# ADR 0002 — Authentification Microsoft Graph : client public, device code et PKCE

- **Date** : 29 novembre 2026
- **Statut** : proposée

## Contexte

TriMail agit sur une boîte Hotmail / Outlook.com, donc un **compte Microsoft
personnel**. Il tourne sur le poste de Thierry : un binaire distribué ne peut pas
garder un secret, quel qu'il soit.

## Options étudiées

1. **Client confidentiel (client secret ou certificat)** : le secret finirait dans
   le binaire ou sur disque. Refusé.
2. **Client public + device code** : l'outil affiche un code, Thierry se connecte
   dans son navigateur. Marche partout, même en SSH, sans serveur local.
3. **Client public + code d'autorisation avec PKCE (loopback `http://localhost`)** :
   ouvre le navigateur et récupère le code sur un port local. Plus fluide sur un
   poste de bureau.

## Décision

Client public, sans aucun secret. Device code d'abord (le plus simple et le plus
robuste), PKCE loopback ensuite comme confort.

- Autorité : `https://login.microsoftonline.com/consumers` (comptes perso
  uniquement : un compte professionnel ne peut pas se connecter par erreur).
- Scopes délégués, au strict nécessaire :
  - `Mail.ReadWrite` : lire, déplacer, marquer, gérer les dossiers ;
  - `MailboxSettings.ReadWrite` : règles de boîte et paramètres ;
  - `offline_access` : jeton de rafraîchissement.
- Pas de `Mail.Send` : TriMail trie, il n'envoie pas de mail.
- Aucun consentement administrateur : avec un compte perso, Thierry consent lui-même.

## Conséquences

- L'enregistrement Entra doit autoriser les « flux clients publics ».
- Le code d'appareil, les jetons et les réponses OAuth ne sont jamais journalisés.
- Les actions destructives (suppression définitive, vidage, règle de transfert)
  passent d'abord par `--dry-run` : un jeton `Mail.ReadWrite` peut tout faire.
- Risque résiduel : qui a accès à la session ouverte de Thierry peut utiliser le
  jeton du trousseau. C'est le niveau de protection du système (voir ADR 0003).
