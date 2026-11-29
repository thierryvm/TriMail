# Identité visuelle de TriMail

Maquettes interactives (logo, réception claire/sombre, analyse et tri en masse) :
https://claude.ai/artifact/KGaVQWfsgfMHdPvmhjGZfX (privé, à partager depuis le menu Partager si besoin).

## Le logo

Une enveloppe dont le rabat se prolonge en trois chevrons qui se resserrent vers le bas :
le courrier entre, il ressort trié. « Tri » comme trier, et trois chevrons.

| Fichier | Usage |
|---|---|
| `assets/brand/trimail-icon.svg` | Icône d'application principale (48 px et plus) |
| `assets/brand/trimail-icon-dark.svg` | Variante sombre ; le dernier chevron passe en menthe |
| `assets/brand/trimail-symbol-mono.svg` | Symbole seul en `currentColor` : barre système, impression |
| `assets/brand/trimail-icon-32.svg` | 32 px : on garde l'enveloppe et le rabat |
| `assets/brand/trimail-favicon-16.svg` | 16 px : le rabat seul |

Mot-symbole : « Tri » en encre, « Mail » en bleu, Inter Bold, interlettrage -0,03 em.

## Couleurs

Les valeurs exactes, en paires clair/sombre, sont dans [`design/tokens.json`](../../design/tokens.json).
Chaque couleur a un sens unique :

- **Bleu Tri** : agir (boutons principaux, sélection, liens).
- **Menthe** : « rangé » (suggestions acceptées, confirmations).
- **Rouge** : spam et suppressions uniquement.

Les textes respectent un contraste de 4,5:1 minimum dans les deux modes.

## Typographie

Inter (licence SIL OFL, libre d'embarquer dans l'appli). Échelle dans `tokens.json`.
Chiffres tabulaires pour tous les compteurs.

## Principes d'interface

1. **Le contenu d'abord.** Peu de chrome, beaucoup d'air, coins arrondis doux, pas d'ombres lourdes.
2. **Trois colonnes** : dossiers, liste, lecture. Elles s'empilent sur petite fenêtre.
3. **Le tri est une suggestion, pas une surprise.** Chaque action en masse montre un aperçu
   (« 37 mails correspondent ») et propose « Annuler ». Cohérent avec la règle du projet :
   rien de destructif sans simulation d'abord.
4. **Clair et sombre à égalité**, le mode suit celui du système.
5. **Clavier partout** : cibles de 44 px minimum, focus visible.

## Ce qu'on ne fait pas

On s'inspire de l'esthétique sobre des applis Apple, sans reprendre leurs icônes, leurs
polices propriétaires (SF Pro) ni leurs éléments de fenêtre.
