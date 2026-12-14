# Sécurité et vie privée

TriMail touche à ce que tu as de plus personnel : ta boîte mail. Voici ce qu'il fait, ce qu'il
ne fait jamais, et comment le vérifier.

## Où vont tes données

| Donnée | Où elle va | Où elle ne va jamais |
|---|---|---|
| Ton mot de passe Microsoft | Nulle part : tu le tapes sur la page de Microsoft | TriMail ne le voit pas |
| Les jetons de connexion | Le coffre-fort de ton système (Gestionnaire d'identification Windows, Trousseau macOS, Secret Service Linux) | Aucun fichier, aucun journal, aucun serveur |
| Les en-têtes des mails (expéditeur, objet, date, dossier) | Une base SQLite locale, dans ton profil utilisateur, pour analyser vite | Aucun serveur |
| Le contenu des mails | Lu chez Microsoft quand tu ouvres un mail dans TriMail ; copié dans **ta** sauvegarde, dans le dossier que **tu** choisis | Aucun serveur, aucun journal |
| Tes règles et ton historique | Des fichiers JSON dans ton profil utilisateur | Aucun serveur |

TriMail ne parle qu'à deux adresses :

- `login.microsoftonline.com` et `graph.microsoft.com`, l'interface officielle de Microsoft,
  pour se connecter et lire ou ranger ta boîte ;
- `github.com`, pour vérifier s'il existe une nouvelle version de TriMail (aucune donnée
  personnelle n'est envoyée : c'est la même requête pour tout le monde).

Il n'y a **pas de serveur TriMail**, **pas de compte TriMail**, **pas de statistiques
d'utilisation**, **pas de publicité**, **pas de traceur**.

## Ce que TriMail ne fait jamais

- Supprimer un mail pour de bon, vider la corbeille ou créer une règle de transfert.
  « À jeter » déplace vers un dossier « TriMail – Quarantaine » que toi seul vides.
- Déplacer un mail absent de ta sauvegarde.
- Agir sans ton accord : rien n'est coché d'office, et chaque rangement s'annule.
- Afficher le HTML d'un mail : les mails s'ouvrent en texte simple, donc aucune image
  espionne, aucun script, aucun lien piégé ne s'exécute.
- Écrire une adresse, un objet ou un contenu de mail dans un journal.

## Comment c'est garanti

- **Client public, sans secret** : l'application Microsoft de TriMail n'a pas de « client
  secret ». Son identifiant n'est pas un secret ; il est intégré à l'appli publiée.
- **Connexion PKCE** sur une adresse locale (`http://localhost`), le standard recommandé par
  Microsoft pour les applis de bureau.
- **Permissions minimales** : lecture et rangement du courrier, rien d'autre (pas de contacts,
  pas d'agenda, pas d'envoi de mail).
- **Interface cloisonnée** (Tauri 2) : la fenêtre ne voit jamais un jeton, n'a accès ni au
  disque ni au réseau, et une politique de sécurité de contenu stricte bloque tout script
  extérieur. Chaque valeur qu'elle envoie est revérifiée côté Rust.
- **Mises à jour signées** : chaque version est signée ; TriMail refuse un fichier dont la
  signature ne correspond pas à sa clé publique.
- **Code ouvert** : tout est lisible ici, et chaque décision est expliquée dans
  [`docs/adr/`](docs/adr/).

## Ta sauvegarde

La sauvegarde contient tes mails en clair, c'est son but. Range-la sur un disque qui
t'appartient (idéalement un disque externe, chiffré avec BitLocker si possible) et ne la
partage pas.

## Signaler une faille

Merci de ne pas ouvrir de ticket public. Utilise le bouton **Report a vulnerability** de
l'onglet [Security](https://github.com/thierryvm/TriMail/security) du dépôt. S'il n'apparaît
pas, ouvre un ticket sans aucun détail technique en demandant un contact privé.
