# 0016 — Garder l'analyse entre deux lancements

- **Date :** 2026-12-15
- **Statut :** acceptée

## Contexte

Thierry ferme TriMail, ou l'installe dans une nouvelle version, et à la réouverture l'écran
est vide : plus de plan, plus de compte de mails, il faut relancer « Analyser » et attendre.
Il veut que l'appli se souvienne de ce qu'elle a déjà fait et qu'une nouvelle analyse ne
récupère que les nouveautés.

Ce qui existait déjà : les mails lus sont gardés dans le cache SQLite (ADR 0007) et chaque
dossier est relu en delta Graph (ADR 0008), ses règles et son historique sont dans
`rules.json` et `history.json`. Ce qui se perdait : l'arbre des dossiers et le plan, gardés
seulement en mémoire dans l'appli.

## Options étudiées

- **Ajouter une table au cache SQLite** pour l'arbre et la date : propre, mais toute
  évolution du schéma reconstruit le cache à vide (ADR 0007), donc tout serait relu une fois.
- **Enregistrer le plan complet** (avec les ids des mails) : il serait faux dès que Thierry
  range dans Outlook ou qu'une règle change.
- **Enregistrer l'arbre des dossiers et la date de lecture** dans un petit fichier
  `analyses.json` à côté des règles, et recalculer le plan à partir du cache au lancement :
  retenu.

## Décision

- Après chaque analyse, TriMail enregistre pour le compte : la date, l'arbre des dossiers et le
  nombre de mails nouveaux depuis l'analyse d'avant (les ids Graph sont immuables, ADR 0011,
  donc un mail déplacé n'est pas compté comme nouveau).
- Au lancement, l'appli recalcule le plan **hors ligne** à partir du cache et de cet arbre, et
  l'affiche tout de suite, avec la date de la dernière lecture.
- Le bouton devient « Chercher les nouveaux » : il ne relit que ce qui a changé (delta) puis
  refait le plan sur toute la boîte.
- Après un rangement qui crée un dossier, l'arbre enregistré est mis à jour.
- La boîte en ligne reste la vérité : le cache et `analyses.json` ne sont que des copies ;
  avant de ranger, l'appli vérifie toujours la sauvegarde et Graph refuse un mail qui a bougé.

## Conséquences

- Vérifié (tests) : l'analyse enregistrée survit à une relecture du fichier, par compte ; seuls
  les ids jamais vus comptent comme nouveaux.
- Supposé : un plan rouvert peut proposer un mail que Thierry a rangé à la main dans Outlook
  entre-temps ; au rangement il est simplement compté « déjà bougé ailleurs ». « Chercher les
  nouveaux » remet tout d'aplomb.
- Si le cache est reconstruit (nouveau schéma), le plan n'est pas rouvert : une lecture
  complète est demandée, comme au premier jour.
- Les cases cochées ne sont pas gardées : rien n'est jamais pré-coché (règle de Thierry).
