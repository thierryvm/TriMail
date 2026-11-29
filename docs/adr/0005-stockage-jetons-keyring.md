# ADR 0005 — Stockage des jetons dans le trousseau du système

- **Date** : 29 novembre 2026
- **Statut** : proposée

## Contexte

Le jeton de rafraîchissement donne accès à la boîte pendant des semaines. Il ne
doit jamais toucher git, un fichier en clair ou un log. Le Client ID, lui, n'est
pas secret (il identifie l'application), mais reste propre à l'installation.

## Options étudiées

1. **Fichier chiffré maison** : il faudrait gérer une clé, donc un autre secret.
   Crypto maison : refusé.
2. **Variables d'environnement pour les jetons** : visibles par les processus
   enfants, perdues à chaque redémarrage. Refusé.
3. **Trousseau du système via la crate `keyring`** : Gestionnaire
   d'identification Windows, Trousseau macOS, Secret Service sous Linux.

## Décision

Option 3.

- **Seul le jeton de rafraîchissement est stocké.** Le jeton d'accès vit en
  mémoire le temps de la commande. Raison : le Gestionnaire d'identification
  Windows limite un secret à 2 560 octets, et un jeton d'accès Graph peut
  dépasser cette taille.
- **Rotation** : chaque nouveau jeton de rafraîchissement renvoyé par Microsoft
  écrase l'ancien dans le trousseau.
- Service `trimail`, une entrée par compte, **clé = `oid` ou `sub` du jeton
  d'identité**, jamais l'adresse e-mail (qui peut changer et ne doit pas
  apparaître dans le trousseau en clair).
- Backends activés explicitement : `apple-native`, `windows-native`,
  `sync-secret-service` et `crypto-rust`. Au démarrage, TriMail refuse de
  continuer si le backend factice (`mock`) est actif. À revérifier lors du choix
  de version : la série 4.x de `keyring` a séparé les backends en crates
  distinctes.
- Le code passe par un trait `TokenStore`. L'implémentation factice n'existe que
  sous `cfg(test)` : impossible de la livrer par erreur.
- Les types qui portent un jeton n'utilisent **jamais** `derive(Debug)` : ils
  implémentent un `Debug` qui affiche `[REDACTED]`, pour qu'un `{:?}` oublié dans
  un log ne fuite rien.
- Le Client ID vient de la variable `TRIMAIL_CLIENT_ID`, validé comme GUID au
  démarrage (déjà en place dans `src/lib.rs`). Il n'est pas versionné.
- `trimail logout` supprime l'entrée du trousseau. Pour couper aussi l'accès côté
  Microsoft : <https://account.microsoft.com> → **Confidentialité** →
  **Applications et services ayant accès à vos données** → TriMail → supprimer.

## Conséquences

- Sous Linux, il faut un service Secret Service actif (GNOME Keyring, KWallet) ;
  sinon TriMail refuse de stocker et le dit clairement, sans repli sur un fichier.
- Les sessions SSH et sans interface ne sont pas prises en charge : le trousseau
  y est généralement verrouillé ou absent.
- La CI ne touche jamais au trousseau : les tests utilisent l'implémentation
  factice de `TokenStore`.
- Dépendance `keyring` à valider par Thierry (voir ADR 0001).
- Risque résiduel : tout processus lancé sous la session de Thierry peut lire
  l'entrée du trousseau. Révoquer l'application côté Microsoft reste la parade
  en cas de doute.
