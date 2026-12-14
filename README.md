# TriMail

Application personnelle pour trier et ranger une boîte Hotmail / Outlook.com :
structure des dossiers, déplacement des mails, règles, nettoyage du spam.

Elle parle à la boîte via **Microsoft Graph**, avec un compte Microsoft personnel.
Écrite en **Rust**, d'abord en ligne de commande.

## État

Démarrage. Rien ne touche encore à la boîte mail.

## Prérequis

- Rust (la version est fixée par `rust-toolchain.toml`, `rustup` l'installe tout seul).
- Une application enregistrée dans Microsoft Entra : voir
  [`docs/setup/enregistrement-entra.md`](docs/setup/enregistrement-entra.md).

## Commandes

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -p trimail-cli
```

## Décisions

Chaque choix d'architecture a son ADR dans [`docs/adr/`](docs/adr/).

## Sécurité

- Aucun secret dans git. L'application est un client public : il n'y a pas de
  « client secret ».
- Le Client ID n'est pas secret, mais il reste hors du dépôt (variable
  d'environnement `TRIMAIL_CLIENT_ID`), pour que chacun utilise sa propre appli.
- Les jetons d'accès sont rangés dans le trousseau du système (Windows Credential
  Manager, macOS Keychain, Secret Service sous Linux), jamais dans un fichier.

## Organisation du code

- `crates/trimail-core` : le cœur (Microsoft Graph, cache, file d'actions). Aucune interface.
- `crates/trimail-cli` : la ligne de commande, un simple client du cœur.
- `apps/desktop` : l'appli à double-cliquer (Tauri 2, React, Tailwind). L'installeur Windows est construit par GitHub (workflow « Appli Windows »).
