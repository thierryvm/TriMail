# ADR 0010 — Effacer les jetons de la mémoire après usage

- **Date** : 14 décembre 2026
- **Statut** : proposée (nouvelle dépendance directe `zeroize`, à valider par Thierry)

## Contexte

Les jetons (accès, rafraîchissement) et le code d'autorisation passent par la
mémoire de TriMail. Une `String` Rust ordinaire est libérée **sans être
effacée** : son contenu reste lisible dans la mémoire rendue au système, donc
potentiellement dans un fichier d'échange (swap), une image de veille
prolongée ou un vidage mémoire après un plantage. Le jeton de rafraîchissement
donne accès à la boîte pendant des semaines : il ne doit pas traîner.

## Options étudiées

1. **Ne rien faire** : simple, mais laisse des jetons en clair dans la mémoire
   libérée. Refusé.
2. **Effacement maison** (écrire des zéros à la main) : le compilateur a le
   droit de supprimer une écriture « inutile » juste avant une libération, et
   le projet interdit le code `unsafe` qui permettrait de l'empêcher. Refusé.
3. **Crate `secrecy`** : ajoute un type `SecretString` au-dessus de `zeroize`.
   Deux dépendances pour un gain mince : un petit type maison fait la même chose.
4. **Crate `zeroize` seule** + un type maison `Secret` : `zeroize` (projet
   RustCrypto, très utilisé) garantit que l'effacement n'est pas supprimé par le
   compilateur. Elle est **déjà compilée** dans TriMail, tirée par `rustls`
   (même version 1.9.2 dans `Cargo.lock`) : l'ajouter en direct n'ajoute aucun
   code nouveau à la chaîne d'approvisionnement.

## Décision

Option 4. Nouveau module `src/secret.rs` :

- `Secret` : un texte effacé (mis à zéro) quand il est libéré. Son `Debug`
  affiche toujours `<redacted>`. Lire la valeur demande un appel explicite à
  `reveal()`, ce qui rend chaque usage facile à retrouver en relecture.
- `wipe_bytes` : efface un tampon d'octets qui a contenu un secret.

Ce qui passe sous `Secret` ou est effacé :

- jetons d'accès et de rafraîchissement renvoyés par la connexion et le
  rafraîchissement (`auth::Tokens`, `auth::Refreshed`) ;
- jeton relu depuis le trousseau (`TokenStore::load`), octets rejetés compris ;
- jeton d'accès utilisé par la synchronisation (`GraphSource`, `TokenSource`) ;
- valeur `state` attendue pendant la connexion dans le navigateur ;
- requête brute reçue par l'écoute locale (elle contient le code
  d'autorisation) et paramètres décodés de cette requête. Le tampon est
  réservé d'avance à sa taille maximale pour ne jamais être déplacé (un
  déplacement laisserait une copie non effacée).

## Conséquences

- **Vérifié** : `cargo fmt`, `clippy -D warnings`, `cargo test` et
  `cargo build` passent ; tests sur le masquage du `Debug` et l'effacement.
- **Limite connue** : les copies faites **à l'intérieur d'autres crates**
  restent hors de portée. La crate `oauth2` garde ses propres `AccessToken`,
  `RefreshToken`, `AuthorizationCode` et vérificateur PKCE, et `reqwest` /
  `hyper` / `rustls` ont leurs tampons réseau ; idem pour les tampons internes
  du trousseau du système. TriMail efface ce qu'il possède, ce qui réduit la
  durée de vie des secrets en mémoire sans la ramener à zéro.
- **Supposé** : `Secret` n'empêche pas le système de mettre une page en swap
  pendant qu'un jeton est en usage ; verrouiller la mémoire (`mlock`) demande
  du code `unsafe` ou une autre dépendance, écarté pour l'instant.
- Règle pour la suite : tout nouveau jeton, mot de passe IMAP ou code passe par
  `Secret` (à appliquer aux comptes multi-fournisseurs, ADR 0006).
