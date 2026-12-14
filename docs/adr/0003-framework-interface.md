# ADR 0003 — Framework de l'interface graphique

- **Date** : 29 novembre 2026
- **Statut** : acceptée (dépendances Tauri, React, Tailwind validées par Thierry le 14 décembre 2026)

## Contexte

TriMail commence en ligne de commande (ADR 0001), mais Thierry veut une
interface moderne, dans l'esprit du design Apple : typographie soignée,
matériaux translucides, animations à ressort, mode sombre. Elle doit tourner
sous Windows, macOS et Linux et réutiliser l'identité visuelle de l'ADR 0002
(`design/tokens.json`). Le cœur métier (Graph, règles, tri) ne doit dépendre
d'aucune interface.

## Options étudiées

1. **Tauri 2 (Rust + interface web)** : interface en HTML/CSS/TypeScript dans la
   vue web du système (WebView2, WKWebView, WebKitGTK). Translucidité, flou,
   animations à ressort et typographie fine sont faciles en CSS ; les jetons de
   design s'utilisent tels quels. Binaires légers (quelques Mo). Thierry connaît
   déjà la stack (React, Tailwind, Tauri). Coût : deux langages, une surface
   d'attaque web (XSS dans la vue, IPC) à verrouiller, et un rendu un peu
   différent selon la vue web de chaque OS.
2. **Slint** : interface déclarative native, compilée, très légère. Bon rendu,
   mais effets de matériaux et animations fines plus limités, écosystème de
   composants petit, et licence à vérifier (GPL ou licence libre « royalty-free »
   avec conditions).
3. **iced** : 100 % Rust, architecture Elm. Pas de vue web, donc pas de XSS.
   Mais pas de flou ni de vibrance natifs, accessibilité encore jeune, et
   obtenir un rendu « Apple » demande de tout dessiner soi-même.
4. **egui** : très rapide à écrire, mais rendu « outil de développeur », loin du
   style visé. Écarté.
5. **Dioxus (desktop)** : React-like en Rust, rendu par vue web aussi. Plus
   jeune et moins outillé que Tauri pour l'empaquetage, la signature et les
   mises à jour. Écarté pour l'instant.

## Décision

**Tauri 2**, avec une architecture en espace de travail Cargo qui garde le cœur
indépendant :

```text
crates/
  trimail-core/     # Graph, modèle, règles, tri. Aucune dépendance UI.
  trimail-cli/      # binaire en ligne de commande (l'actuel src/main.rs)
apps/
  desktop/          # Tauri 2 : src-tauri/ appelle trimail-core
```

- Le cœur n'expose que des types et des fonctions Rust ; le CLI et l'interface
  sont deux clients de la même bibliothèque.
- Front-end : TypeScript strict, React, Tailwind, alimenté par
  `design/tokens.json`. Le choix précis des composants viendra avec le chantier
  de l'interface.
- Garde-fous de sécurité Tauri, non négociables :
  - **les jetons ne traversent jamais l'IPC** : la vue web ne voit que des
    résultats (listes de dossiers, aperçus), jamais un jeton ni un code OAuth ;
  - CSP stricte (`default-src 'self'`, pas de `unsafe-inline` pour les scripts,
    pas de contenu distant) ;
  - corps de mails affichés dans une vue isolée et assainie (pas de script, pas
    d'image distante par défaut, pour bloquer les pixels de suivi) ;
  - *capabilities* Tauri au moindre privilège : aucune permission shell ni
    système de fichiers générique, seulement les commandes TriMail déclarées ;
  - commandes IPC validées côté Rust (entrées typées, refus de l'inconnu).
- Calendrier : l'interface vient **après** un CLI qui fonctionne (connexion,
  lecture des dossiers, tri en `--dry-run`). Le passage en espace de travail se
  fera dans sa propre PR, avant la première ligne d'interface.

## Conséquences

- Nouvelles dépendances (Tauri, React, Tailwind) : chacune sera proposée dans la
  PR du chantier interface et attendra l'accord de Thierry.
- La CI devra construire l'application sur les trois OS (WebKitGTK sous Linux).
- Le rendu « Apple » repose sur CSS : `backdrop-filter` est géré par les trois
  vues web récentes (supposé, à vérifier sur WebKitGTK au premier prototype).
- Une revue sécurité dédiée est requise avant le merge de la première version
  de l'interface (IPC, CSP, affichage des mails).
- Si Tauri déçoit (performances, rendu Linux), le cœur indépendant permet de
  changer d'interface sans toucher à la logique métier.
