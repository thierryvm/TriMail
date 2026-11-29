# ADR 0004 — Authentification Microsoft Graph : client public, PKCE loopback et device code

- **Date** : 29 novembre 2026
- **Statut** : proposée

## Contexte

TriMail agit sur une boîte Hotmail / Outlook.com, donc un **compte Microsoft
personnel**. Il tourne sur le poste de Thierry : un binaire distribué ne peut pas
garder un secret, quel qu'il soit.

## Options étudiées

1. **Client confidentiel (client secret ou certificat)** : le secret finirait dans
   le binaire ou sur disque. Refusé.
2. **Client public + code d'autorisation avec PKCE (loopback)** : ouvre le
   navigateur et récupère le code sur un port local. Le code est lié à la machine
   qui l'a demandé, ce qui ferme la porte à l'hameçonnage par code.
3. **Client public + device code** : l'outil affiche un code, Thierry se connecte
   dans un navigateur. Marche sans serveur local, mais un attaquant peut envoyer
   un code qu'il a lui-même généré (« device code phishing »).

## Décision

Client public, sans aucun secret. **PKCE loopback par défaut**, device code en
repli explicite avec `--device-code` (navigateur indisponible, pare-feu local).

- Autorité : `https://login.microsoftonline.com/consumers` (comptes perso
  uniquement : un compte professionnel ne peut pas se connecter par erreur).
- Scopes demandés à la première connexion, au strict nécessaire :
  - `openid` : identifiant stable du compte (voir ADR 0005) ;
  - `offline_access` : jeton de rafraîchissement ;
  - `Mail.ReadWrite` : lire, déplacer, marquer, gérer les dossiers.
- `MailboxSettings.ReadWrite` (règles de boîte) n'est demandé **qu'au moment où
  Thierry utilise la gestion des règles**, par consentement incrémental. Raison :
  un jeton qui crée des règles peut aussi poser une règle de transfert, qui
  survit au jeton lui-même.
- Les actions de règle `forwardTo`, `forwardAsAttachmentTo` et `redirectTo` sont
  **bloquées dans le code par défaut**. Les débloquer demandera une option
  explicite, un `--dry-run` préalable et l'accord de Thierry.
- Pas de `Mail.Send` : TriMail trie, il n'envoie pas de mail.
- Aucun consentement administrateur : avec un compte perso, Thierry consent lui-même.

## Exigences du loopback (PKCE)

- Méthode `S256` uniquement, jamais `plain`. Vérificateur aléatoire d'au moins
  43 caractères, tiré d'un générateur cryptographique.
- Paramètre `state` aléatoire, vérifié à la réception ; une réponse dont le
  `state` ne correspond pas est rejetée.
- Écoute sur `127.0.0.1`, port éphémère choisi par le système, **jamais
  `0.0.0.0`**. L'URI de redirection envoyée est `http://localhost:<port>` ou
  `http://127.0.0.1:<port>` (Entra accepte n'importe quel port en loopback).
- Une seule requête acceptée, sur le chemin exact attendu, avec un délai
  maximal (5 minutes) ; le serveur s'arrête ensuite.
- En-tête `Host` vérifié (`localhost` ou `127.0.0.1` avec le bon port) contre le
  DNS rebinding.
- Page de réponse statique, qui n'affiche jamais les paramètres de la requête.

## Exigences du device code

- N'afficher **que** le `user_code` et l'adresse de vérification, sur le
  terminal. Le `device_code` n'est jamais affiché ni journalisé.
- Vérifier que `verification_uri` pointe vers un domaine Microsoft
  (`microsoft.com`, `microsoftonline.com`, `live.com`) avant de l'afficher.
- Respecter `interval`, augmenter l'attente sur `slow_down`, arrêter à
  `expires_in` ou sur `expired_token`, continuer sur `authorization_pending`.

## Conséquences

- L'enregistrement Entra doit autoriser les « flux clients publics » (device
  code) et déclarer `http://localhost` en plateforme « client public/natif ».
- Le code d'autorisation, le code d'appareil, les jetons et les réponses OAuth ne
  sont jamais journalisés.
- Les actions destructives (suppression définitive, vidage, règle de transfert)
  passent d'abord par `--dry-run` : un jeton `Mail.ReadWrite` peut tout faire.
- Session SSH ou sans interface : non prise en charge pour l'instant (pas de
  trousseau déverrouillé, pas de navigateur). Le device code n'y change rien,
  car le stockage échouerait (voir ADR 0005).
- Ordre de merge : la PR du squelette Cargo (#1, qui contient les scopes) passe
  avant celle-ci.
- Risque résiduel : qui a accès à la session ouverte de Thierry peut utiliser le
  jeton du trousseau. C'est le niveau de protection du système (voir ADR 0005).
