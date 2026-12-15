# 0017 — Licence propriétaire clarifiée (tous droits réservés)

- **Date :** 2026-12-15
- **Statut :** acceptée

## Contexte

Thierry veut garder tous ses droits sur TriMail et rendre les copies plus difficiles. Le dépôt
est public depuis l'ADR 0014. Le fichier `LICENSE` disait déjà « tous droits réservés », mais
interdisait tout, y compris d'utiliser l'appli publiée, et ne parlait ni du nom, ni du logo, ni
des bibliothèques tierces.

## Options étudiées

- **Tous droits réservés, clarifié** : personne ne peut copier, modifier, redistribuer ni
  vendre ; seule l'utilisation personnelle de l'installeur officiel est permise. Protection la
  plus forte. Retenu.
- **PolyForm Noncommercial 1.0.0** (source disponible) : chacun peut modifier et partager pour
  un usage non commercial. Écarté : autorise justement les copies.
- **AGPL-3.0** (copyleft) : copie et vente permises si le code dérivé reste publié. Écarté :
  à l'opposé du but.
- **Ne rien changer** : écarté, le texte actuel interdit l'usage normal de l'appli.

Compatibilité vérifiée le 2026-12-15 sur les 555 paquets de `Cargo.lock` et les 4 paquets npm
de production : licences permissives (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0,
Unlicense) et 5 crates MPL-2.0 (`cssparser`, `cssparser-macros`, `dtoa-short`, `option-ext`,
`selectors`). Aucune n'impose d'ouvrir le code de TriMail ; la MPL-2.0 ne s'applique qu'aux
fichiers de ces crates, que nous ne modifions pas.

## Décision

Choix de Thierry sur la carte de décision du 2026-12-15.

- `LICENSE` réécrit en français (version de référence) et en anglais : propriété de l'auteur ;
  permis : installer et utiliser gratuitement à titre personnel l'appli officielle, lire le
  code, signaler une faille, ce que les conditions de GitHub permettent ; interdit sans accord
  écrit : copier, modifier, redistribuer, vendre, usage commercial, reprendre le nom ou le
  logo, entraîner une IA sur le code ; pas de garantie ; droit belge.
- `THIRD-PARTY-NOTICES.md` liste les composants tiers et leur licence. Il est généré par
  `scripts/third_party_notices.py` (pas de nouvelle dépendance) et doit être régénéré quand
  `Cargo.lock` ou `package-lock.json` change.
- Le README résume la licence.

## Conséquences

- Vérifié : aucune dépendance n'est incompatible avec une licence propriétaire.
- Supposé, à faire vérifier par un juriste si l'enjeu grandit : la validité des clauses selon
  le droit belge. Ceci n'est pas un avis juridique.
- Une licence n'empêche pas techniquement de copier un dépôt public ; elle donne le droit
  d'agir. Seul un dépôt privé empêche la lecture (mais casse les mises à jour, voir ADR 0014).
- À faire plus tard : joindre les textes complets des licences tierces à l'installeur (par
  exemple avec `cargo-about`, nouvelle dépendance à proposer), et une page « À propos » dans
  l'appli. Le nom « TriMail » n'est pas une marque déposée ; un dépôt Benelux (OBPI) est
  possible si Thierry le souhaite.
