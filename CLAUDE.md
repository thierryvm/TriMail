# CLAUDE.md — TriMail

Projet personnel de Thierry. Le profil global `~/.claude/CLAUDE.md` s'applique ; ce fichier le complète.

## Identité et accès

- Contexte DevContext **`perso`** : toute commande sortante part de PowerShell, préfixée par `work perso -NoCd &&`.
- GitHub : dépôt `thierryvm/TriMail`, **public**.
- Microsoft Graph, compte Microsoft personnel (Hotmail / Outlook.com). Application publique (pas de client secret).

## Interdits absolus

- Aucun jeton, code d'appareil, mot de passe ou contenu de mail dans git, dans un log, une URL ou un outil navigateur.
- Les jetons vivent dans le trousseau du système (crate `keyring`), jamais dans un fichier.
- Le Client ID arrive par la variable `TRIMAIL_CLIENT_ID` ; il n'est pas secret mais n'est pas versionné.
- Aucune action destructive sur la vraie boîte (suppression définitive, vidage de la corbeille, règle de transfert) sans un mode simulation (`--dry-run`) d'abord et l'accord explicite de Thierry.
- Logs sans adresse e-mail, sujet ni corps de message.

## Règles du projet

- Tout ce qui s'adresse à Thierry est en **français** : messages, rapports, PR, README, ADR. Le code, ses commentaires et les commits sont en anglais.
- Une décision = un ADR dans `docs/adr/NNNN-titre.md` (modèle : `docs/adr/0000-modele.md`).
- Une branche + une PR par chantier (`feature/`, `fix/`, `docs/`) ; jamais de commit direct sur `main` après le commit initial.
- Gates avant commit : `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build`.
- Rust : pas d'`unwrap`/`expect` hors tests, erreurs typées.
- Nouvelle dépendance : la proposer dans un ADR ou une PR et attendre l'accord de Thierry.
- Doit tourner sous Windows, macOS et Linux (la CI le vérifie).
