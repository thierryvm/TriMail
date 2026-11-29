# ADR 0003 — Stockage des jetons dans le trousseau du système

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
3. **Trousseau du système via la crate `keyring`** : Gestionnaire d'identification
   Windows, Trousseau macOS, Secret Service sous Linux.

## Décision

Option 3.

- Service `trimail`, une entrée par compte ; le jeton n'est jamais affiché.
- Le Client ID vient de la variable `TRIMAIL_CLIENT_ID`, validé comme GUID au
  démarrage (déjà en place dans `src/lib.rs`). Il n'est pas versionné.
- Une commande `trimail logout` supprimera l'entrée du trousseau.

## Conséquences

- Sous Linux, il faut un service Secret Service actif (GNOME Keyring, KWallet) ;
  sinon TriMail refuse de stocker et le dit clairement, sans repli sur un fichier.
- La CI ne touche jamais au trousseau : les tests utilisent un stockage factice.
- Dépendance `keyring` à valider par Thierry (voir ADR 0001).
