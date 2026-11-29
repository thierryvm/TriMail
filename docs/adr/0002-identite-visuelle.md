# 0002 — Identité visuelle et jetons de design

- **Date :** 2026-11-29
- **Statut :** proposée

## Contexte

TriMail a besoin d'un logo, d'une palette et de règles d'interface avant d'écrire la moindre
vue, pour que le choix du framework d'interface (ADR à venir) se fasse sur des maquettes concrètes.
Thierry veut un rendu moderne et épuré, dans l'esprit du design Apple, en clair et en sombre.

## Options étudiées

- **Police système (Segoe UI / San Francisco / Cantarell)** : zéro poids, mais rendu différent
  sur chaque OS et SF Pro n'est pas redistribuable.
- **Inter embarquée** : rendu identique partout, licence OFL, ~300 Ko par graisse. Retenue.
- **Palette multicolore par dossier** vs **une couleur = un sens** : la seconde garde
  l'interface calme et rend le spam immédiatement repérable. Retenue.

## Décision

- Logo « enveloppe et trois chevrons » en SVG (`assets/brand/`), avec variantes sombre,
  monochrome, 32 px et 16 px.
- Jetons de design dans `design/tokens.json`, en paires clair/sombre, indépendants du framework.
- Police Inter, échelle typographique et rayons définis dans les jetons.
- Guide d'usage dans `docs/design/identite-visuelle.md`.

## Conséquences

- Pour l'ADR du framework d'interface : les maquettes reposent sur des coins arrondis,
  des fonds unis, une typo fine et un basculement de thème à chaud. **Supposé** : Tauri
  (rendu web) les reproduit à l'identique sans effort ; Slint les reproduit bien avec ses
  `global` de thème ; iced demande plus de travail pour la typographie et les états de focus.
  À vérifier par un prototype d'un écran dans le framework retenu.
- Il faudra générer les icônes binaires (`.ico` Windows, `.icns` macOS, PNG Linux) depuis
  les SVG au moment du packaging.
- **Vérifié** : les SVG s'affichent correctement de 16 à 160 px. **Supposé** : contrastes
  conformes WCAG AA, calculés sur les valeurs des jetons, à revérifier dans l'appli réelle.
