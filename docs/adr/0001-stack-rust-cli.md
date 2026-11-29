# ADR 0001 — Rust, outil en ligne de commande d'abord

- **Date** : 29 novembre 2026
- **Statut** : acceptée (stack) · proposée (dépendances)

## Contexte

TriMail doit trier une boîte Hotmail / Outlook.com via Microsoft Graph : lister et
déplacer des mails, gérer les dossiers, les règles et le spam. Il doit tourner sous
Windows, macOS et Linux, et manipuler des jetons OAuth sans jamais les écrire sur
disque en clair.

## Options étudiées

1. **Rust, CLI d'abord** : binaire unique, multiplateforme, typage fort, accès
   natif au trousseau du système. Une interface graphique (Tauri 2) pourra venir
   plus tard sur le même cœur.
2. **TypeScript / Node** : écosystème Graph officiel (MSAL Node), mais runtime à
   installer et stockage sécurisé des jetons moins direct.
3. **Application Tauri dès le départ** : plus séduisant, mais on construirait
   l'interface avant de savoir ce que le tri doit faire.

## Décision

Option 1. Le dépôt démarre avec un crate unique `trimail` (bibliothèque + binaire),
**sans aucune dépendance**. La toolchain est figée par `rust-toolchain.toml`
(1.99.0, édition 2024). Les lints refusent `unsafe`, `unwrap`, `expect` et `panic!`
hors tests.

Crates **proposées**, à ajouter seulement après accord de Thierry, chacune dans
la PR qui en a besoin :

| Besoin | Crate proposée | Pourquoi |
| --- | --- | --- |
| Arguments CLI | `clap` (derive) | standard de fait, aide générée |
| HTTP | `reqwest` (rustls) | pas d'OpenSSL à installer sous Windows |
| Async | `tokio` | requis par `reqwest` |
| OAuth device code + PKCE | `oauth2` | flux éprouvés, pas de crypto maison |
| Jetons | `keyring` | trousseau Windows / macOS / Secret Service |
| JSON | `serde`, `serde_json` | réponses Graph |
| Erreurs | `thiserror` | erreurs typées |

## Conséquences

- La CI vérifie format, clippy, tests et build sur les trois systèmes.
- Sur un dépôt privé, les minutes macOS comptent dix fois : si le quota gratuit
  devient serré, on passera macOS en exécution manuelle ou hebdomadaire.
- Chaque dépendance ajoutée élargit la surface d'attaque : elle passe par une PR
  dédiée et le `Cargo.lock` est versionné.
