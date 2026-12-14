# 0014 — Dépôt public, mises à jour signées dans l'appli, pas de compte TriMail

- **Date :** 2026-12-14
- **Statut :** acceptée

## Contexte

Thierry veut télécharger les nouvelles versions sans passer par GitHub : une notification dans
l'appli et un bouton « Mettre à jour ». Une appli ne peut pas lire les releases d'un dépôt privé
sans embarquer un jeton GitHub, ce qui est exclu. Thierry a choisi de rendre le dépôt public
(carte de décision du 2026-12-14), et demande que l'outil soit sûr pour n'importe quel
utilisateur, avec un README qui présente le produit. Il a aussi évoqué des « profils ».

## Options étudiées

- **Releases dans un dépôt public séparé** : garde le code privé, mais un dépôt de plus à tenir.
- **Dépôt TriMail public** : retenu par Thierry. Les releases sont lisibles sans jeton.
- **Pas de mise à jour automatique** : écarté, c'est la demande.

Pour les profils :
- **Compte TriMail en ligne** : demanderait un serveur, donc une nouvelle porte d'entrée pour des
  fuites, pour un gain nul (tout est déjà local).
- **Un TriMail par session Windows**, avec plusieurs comptes mail dans Paramètres : retenu.

## Décision

- Audit de tout l'historique git et des PR avant le passage en public (aucun secret, aucune
  adresse réelle, aucune capture de la boîte). Captures du README sur données inventées.
- Plugin `tauri-plugin-updater` : vérification au démarrage et à la demande, notification dans
  la barre latérale, installation passive puis redémarrage. Point d'accès :
  `https://github.com/thierryvm/TriMail/releases/latest/download/latest.json`.
- Mises à jour signées (minisign). Clé privée créée sur le PC de Thierry, jamais transmise ;
  il la colle lui-même dans le secret GitHub `TAURI_SIGNING_PRIVATE_KEY`. La clé publique est
  dans `tauri.conf.json`. Sans le secret, la CI construit l'installeur sans fichiers de mise à
  jour (`tauri.updater.conf.json` n'est passé qu'avec la clé).
- L'identifiant d'application Entra (pas un secret) est intégré à la construction depuis la
  variable GitHub `TRIMAIL_CLIENT_ID` (`option_env!`). La variable d'environnement du même nom
  reste prioritaire, pour les développeurs. Il n'est toujours pas écrit dans le dépôt.
- `SECURITY.md` décrit les flux de données et la manière de signaler une faille.

## Conséquences

- Si la clé privée est perdue, les versions installées refusent toute mise à jour : il faudra
  réinstaller à la main une version signée avec une nouvelle clé. Thierry doit la sauvegarder.
- Le README et les captures doivent rester sans donnée réelle.
- La licence reste « tous droits réservés » : le code est lisible, pas réutilisable.
- Supposé, non vérifié : l'installation passive NSIS sur le PC de Thierry ; à confirmer avec la
  première mise à jour réelle (0.3 vers la suivante).
