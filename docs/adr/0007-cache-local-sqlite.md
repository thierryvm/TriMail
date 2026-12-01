# ADR 0007 — Cache local SQLite, la boîte en ligne reste la référence

- **Date** : 30 novembre 2026
- **Statut** : acceptée

## Contexte

Pour trier vite des milliers de messages (P0 de `docs/benchmark.md` §7),
TriMail ne peut pas interroger Microsoft Graph à chaque écran : chaque appel
coûte du temps et du quota (10 000 requêtes par 10 minutes et par boîte,
4 requêtes simultanées). Il faut une copie locale.

Thierry a fixé la règle : **la boîte en ligne reste la référence**. La copie
locale n'est qu'un cache, que l'on peut jeter et reconstruire à tout moment.

Contraintes reprises : un compte = un identifiant stable (ADR 0006), aucun
jeton hors du trousseau (ADR 0005), aucun contenu de mail dans un log.

## Options étudiées

1. **SQLite via `rusqlite` (feature `bundled`)** : un seul fichier, requêtes
   SQL pour les filtres (« qui m'écrit », par date, par taille), transactions
   atomiques. `bundled` compile SQLite avec le projet : même version sur
   Windows, macOS et Linux, rien à installer. Coût : une crate de plus et un
   peu de C compilé (déjà géré par la CI sur les 3 OS, comme `ring`).
2. **`sqlx` (SQLite)** : asynchrone, requêtes vérifiées à la compilation, mais
   beaucoup plus lourd (macros, base de référence au build) pour un usage
   local et mono-utilisateur.
3. **`redb` / fichiers JSON** : pur Rust, mais sans SQL ; chaque filtre devient
   du code à écrire et à tester. JSON ne tient pas des dizaines de milliers de
   messages.

## Décision

**Option 1, `rusqlite` 0.43 avec `bundled`** — nouvelle dépendance acceptée
par Thierry le 30 novembre 2026.

- **Un fichier par compte** : `<dossier de données>/TriMail/cache/<provider>-<id stable>.sqlite3`
  (`%LOCALAPPDATA%` sous Windows, `~/Library/Application Support` sous macOS,
  `$XDG_DATA_HOME` ou `~/.local/share` sous Linux). Jamais l'adresse e-mail
  dans le nom.
- **Droits** : fichier créé en `0600` sous Unix ; sous Windows, le dossier du
  profil utilisateur est déjà privé.
- **Contenu en P0 : métadonnées seulement** — identifiant du message, dossier,
  expéditeur, sujet, date, lu/non lu, taille, drapeau, catégories, et les
  jetons de reprise (`deltaLink`) de chaque dossier. **Pas de corps de message
  ni de pièce jointe** : on les lit en ligne à la demande.
- **Jetable** : si le fichier est absent, corrompu ou d'une ancienne version de
  schéma, TriMail le supprime et refait une synchro complète. Aucune donnée
  n'existe uniquement en local, sauf la file d'actions en attente (ADR 0009).
- **Déconnexion** : `trimail logout` supprime aussi le cache du compte, avant
  le jeton. Si le cache ne peut pas être effacé (fichier ouvert par une autre
  instance), rien d'autre n'est touché et il suffit de relancer la commande.
  Limite connue : la suppression retire le fichier mais ne l'écrase pas ; sur
  un SSD, les expéditeurs et sujets peuvent rester récupérables sur le disque
  avec des outils spécialisés. Le chiffrement du disque (BitLocker, FileVault,
  LUKS) couvre ce risque.
- **Abstraction** : le cœur parle à un trait `MailCache` ; SQLite en est une
  implémentation, une version en mémoire sert aux tests.

## Conséquences

- Le cache contient des expéditeurs et des sujets : c'est une donnée
  personnelle sur le disque. **Risque restant** : quelqu'un qui accède à la
  session Windows de Thierry, ou au disque non chiffré, peut le lire. Parade
  recommandée : BitLocker activé (à vérifier par Thierry). Le chiffrement du
  fichier lui-même (SQLCipher) est écarté pour l'instant : la clé devrait vivre
  dans le trousseau, et la compilation se complique sur les 3 OS. À rouvrir si
  on stocke un jour les corps de message.
- Seul un fichier **abîmé ou étranger** (code SQLite `NOTADB`/`CORRUPT`,
  `quick_check` en échec, schéma inconnu) est effacé. Un fichier verrouillé par
  un autre TriMail, un problème de droits ou d'entrée/sortie remonte en erreur
  et le fichier est gardé : il peut contenir des actions pas encore envoyées.
- Sous Unix, un fichier existant est remis en `0600` à chaque ouverture et le
  dossier `cache/` en `0700`. `wipe` efface aussi les fichiers annexes
  (`-journal`, `-wal`, `-shm`).
- **Risque restant** : les liens delta (`deltaLink`) sont stockés en clair. Ce
  sont des curseurs de reprise, inutilisables sans un jeton d'accès, qui reste
  dans le trousseau (ADR 0005). Quelqu'un qui lit le fichier apprend où en est
  la synchro, pas plus.
- Vérifié : `rusqlite` 0.43.0 est la dernière version publiée (`cargo search`,
  30 novembre 2026).
- Supposé : la taille reste modeste (quelques Mo pour 50 000 messages sans
  corps). À mesurer sur la vraie boîte.
