# Benchmark des applis mail — ce que TriMail peut en retenir

- **Date :** 2026-11-29
- **Statut :** référence de travail (à relire quand une ADR touche l'interface ou une fonctionnalité)
- **Pour qui :** Thierry, et le fil design (identité visuelle, PR #2)

> Règle du jeu : on s'inspire des **idées** (un comportement, une sensation, un principe).
> On ne reprend **ni les noms, ni les visuels, ni les marques**. Les noms de fonctionnalités
> proposés plus bas sont propres à TriMail. Aucune appli n'a été démontée ni décompilée :
> tout vient de l'usage public, de la doc officielle et de la presse (sources en fin de page).

## 1. En trois phrases

1. **Les meilleures applis sont rapides avant d'être belles.** Tout ce qui « fait premium »
   (animations, raccourcis, palette de commandes) ne marche que si chaque action répond
   instantanément. Cela se joue dans l'architecture : cache local, actions optimistes, annulation.
2. **Personne ne fait vraiment le « grand ménage » ET le « tri continu » dans la même appli.**
   Les clients (Superhuman, Spark, Hey, Mimestream, Apple Mail, Outlook) servent à lire et
   répondre. Les nettoyeurs (Clean Email, SaneBox) servent à trier, mais leur interface est
   utilitaire et ils passent par un serveur tiers qui lit votre boîte. TriMail peut occuper
   le trou : **un nettoyeur aussi beau qu'un client, qui tourne en local**.
3. **Notion a fermé Notion Mail en juin 2026**, un peu plus d'un an après son lancement.
   Leçon : un client mail généraliste est un marathon. TriMail a intérêt à rester un **outil
   de tri et de rangement d'abord**, et à ne devenir un client complet que plus tard.

## 2. Panorama

| Appli | Positionnement | Ce qu'on retient | Ce qu'on évite |
|---|---|---|---|
| **Superhuman** | Client « le plus rapide », clavier d'abord, IA intégrée | Objectif de réponse sous 100 ms ; palette de commandes ; tout au clavier avec rappel des raccourcis ; boîte découpée en flux ; tri automatique des mails de masse ; écriture assistée | Prix élevé, suivi d'ouverture des mails envoyés (contraire à notre respect de la vie privée), onboarding fermé |
| **Spark** | Client grand public soigné, multi-comptes | Boîte « intelligente » qui regroupe Personnes / Notifications / Lettres ; filtrage des nouveaux expéditeurs (accepter ou bloquer d'un geste) ; gestes de balayage configurables ; résumés IA | Beaucoup de fonctionnalités équipe qui alourdissent l'interface |
| **Hey** | Client à opinion forte, sur son propre service mail | Sas d'entrée : un inconnu ne vous écrit pas tant que vous ne l'avez pas accepté ; trois espaces (important / lecture / reçus) ; blocage des pixels espions par défaut | Adresse propriétaire obligatoire, pas d'Outlook ni de Gmail : inapplicable tel quel |
| **Mimestream** | Client Gmail natif macOS | Ce que « natif » veut dire : démarrage instantané, défilement fluide, respect des conventions du système, utilise l'API Gmail plutôt qu'IMAP | Gmail seulement, macOS seulement |
| **Apple Mail** | Client système | Catégories automatiques (principal, transactions, actualités, promotions) avec regroupement par expéditeur ; protection de la confidentialité (images chargées via relais) ; sobriété visuelle, matériaux translucides | Peu de tri en masse, règles limitées à l'appareil |
| **Outlook** | Client de référence pour Hotmail | Boîte prioritaire ; règles serveur ; « Balayer » (supprimer / déplacer tout ce qui vient d'un expéditeur) ; c'est **notre source de vérité** côté serveur | Interface dense et datée, beaucoup de menus |
| **Clean Email** | Nettoyeur de boîte | Regroupement par expéditeur et par type ; désabonnement en masse ; règles « nettoyage auto » ; filtres rapides (anciens, lourds, jamais ouverts) | Interface utilitaire ; le service lit la boîte depuis ses serveurs |
| **SaneBox** | Tri automatique côté serveur | Apprend en regardant où vous rangez les mails ; dossier « plus tard » ; résumé quotidien ; tri qui marche dans n'importe quel client | Aucune interface propre ; données sur serveur tiers |
| **Shortwave** | Client Gmail IA | Recherche en langage naturel ; assistant qui agit sur la boîte ; regroupement en lots que l'on archive d'un coup | Gmail seulement, très dépendant du cloud |
| **Notion Mail** *(fermé en 2026)* | Boîte personnalisable | Vues construites par l'utilisateur (filtres sauvegardés comme onglets) ; étiquetage IA | A fermé : prudence sur le périmètre |

## 3. Le visuel : ce qui fait « waouh »

Ce qui suit se traduit directement dans les jetons de `design/tokens.json` (PR #2).

### 3.1 Principes

- **Calme d'abord.** Les applis haut de gamme ont très peu de couleur : du gris, du blanc,
  une seule couleur d'action. Notre règle « bleu = agir, menthe = rangé, rouge = spam ou
  suppression seulement » est exactement dans cette veine. On la garde stricte.
- **La liste est reine.** 80 % du temps on regarde une liste. Hauteur de ligne régulière,
  expéditeur en gras, objet sur une ligne, aperçu en gris, date alignée à droite en chiffres
  tabulaires (déjà prévu : `tabular-nums`).
- **Deux densités.** Confortable (par défaut) et compacte, comme les clients pro.
- **Matériaux translucides.** Barre latérale et barres d'outils légèrement translucides avec
  flou d'arrière-plan. Tauri 2 sait le faire (effets de fenêtre Mica sous Windows, vibrancy
  sous macOS) ; repli sur une couleur pleine sous Linux. *À valider dans une ADR d'interface.*
- **États vides soignés.** Une boîte vide est une récompense : petite illustration au trait
  dans le style du logo, une phrase, rien d'autre.

### 3.2 Animations (le « ressenti »)

| Moment | Effet recommandé | Durée cible |
|---|---|---|
| Archiver / ranger une ligne | La ligne glisse et se replie, les suivantes remontent en ressort | 180–220 ms |
| Ouvrir un mail | Le panneau de lecture glisse de 8 px et passe d'opacité 0 à 1 | 150 ms |
| Tri en masse | Compteur qui défile + barre de progression ; les lignes partent par vagues | selon volume |
| Annulation | Bandeau en bas « 312 mails rangés · Annuler (Z) » | visible 6–8 s |
| Survol / sélection | Fond qui s'éclaire, pas d'ombre portée | 80 ms |
| Changement de dossier | Fondu enchaîné court, jamais de glissement horizontal plein écran | 120 ms |

Règles : courbes « ressort » douces plutôt que linéaires ; **aucune animation ne bloque une
action** (on peut taper la touche suivante pendant qu'elle joue) ; respect du réglage système
« réduire les animations ».

### 3.3 Interaction

- **Palette de commandes** (Ctrl/⌘ + K) : toute action est trouvable en tapant son nom, avec
  son raccourci affiché à côté. C'est la meilleure façon d'apprendre les raccourcis.
- **Raccourcis à une touche** pour l'essentiel (archiver, ranger, spam, suivant, précédent),
  affichés au survol des boutons.
- **Gestes** au trackpad : balayage gauche / droite configurable.
- **Sélection en masse** à la Finder : Maj + clic, Ctrl/⌘ + A, et « tout ce qui vient de cet
  expéditeur » en un clic.

## 4. Le technique : ce qui rend ces applis rapides

| Pratique | Qui la fait | Pour TriMail (Rust + Graph) |
|---|---|---|
| **Cache local** des en-têtes et index de recherche | Superhuman, Mimestream, Spark | Base SQLite locale (avec recherche plein texte FTS5). Nouvelle dépendance : ADR à faire |
| **Synchronisation incrémentale** | Tous | Requêtes *delta* de Graph par dossier : on ne télécharge que ce qui a changé depuis la dernière fois |
| **Actions optimistes** | Superhuman, Hey | L'interface bouge tout de suite, la requête part ensuite ; en cas d'échec on remet en place et on prévient |
| **File d'actions et annulation** | Superhuman, Gmail | Une file locale d'actions avec un délai de grâce avant l'envoi au serveur, ce qui rend « Annuler » gratuit |
| **Requêtes groupées** | — | `$batch` de Graph (jusqu'à 20 requêtes par appel) pour les déplacements en masse |
| **Respect des limites du serveur** | — | Gérer les réponses 429 avec `Retry-After`, débit adaptatif, reprise après coupure |
| **Liste virtualisée** | Tous les clients rapides | Ne dessiner que les lignes visibles : 50 000 mails doivent défiler comme 50 |
| **Tri côté serveur** | SaneBox, Outlook | Règles de boîte Graph (`messageRules`) : elles continuent de trier même quand TriMail est fermé |
| **Confidentialité des images** | Hey, Apple Mail | Ne pas charger les images distantes par défaut ; bloquer les pixels espions connus |
| **IA** | Superhuman, Shortwave, Spark | En option et en dernier : d'abord des règles simples et des statistiques, puis éventuellement un modèle local |

Pas de notifications push pour une appli de bureau : Graph exige un point d'accès public
pour ses webhooks. On fera du *delta* périodique (et au retour au premier plan).

**Supposé, à vérifier sur le vrai compte Hotmail avant d'en dépendre :** la disponibilité des
règles serveur (`messageRules`), de l'action de désabonnement de Graph et de la classification
« prioritaire » (`inferenceClassification`) pour un compte Microsoft **personnel**.

## 5. Les fonctionnalités, regroupées par besoin

### 5.1 Le grand ménage (une fois, sur une grosse boîte)

- **Vue par expéditeur** : qui m'envoie le plus, combien de non lus, quel poids. Un clic pour
  tout ranger, archiver ou supprimer de cet expéditeur. *(Clean Email, Outlook)*
- **Filtres rapides** : plus vieux que 1 an, plus gros que 5 Mo, jamais ouverts, lettres
  d'information.
- **Désabonnement en masse** via l'en-tête `List-Unsubscribe`.
- **Simulation obligatoire** : chaque action de masse montre d'abord « voici les 1 284 mails
  concernés », puis on confirme. C'est déjà une règle du projet (`--dry-run`) : on en fait une
  fonctionnalité visible, pas une contrainte cachée. **Aucun concurrent ne le fait aussi
  franchement : c'est notre signature.**

### 5.2 Le tri continu (tous les jours)

- **Sas des nouveaux expéditeurs** : un inconnu arrive dans une file à part ; d'un geste on
  l'accepte, on le range d'office ou on le bloque. *(idée de Hey et Spark)*
- **Boîte en couches** : Personnes / Notifications / Lettres / Reçus, réglable. *(Apple Mail,
  Spark, Superhuman)*
- **Règles visuelles** : on crée une règle en partant d'un mail (« tous les mails comme
  celui-ci »), avec aperçu de ce qu'elle aurait attrapé sur les 30 derniers jours, puis on la
  pousse sur le serveur.
- **Plus tard / rappel** : faire disparaître un mail jusqu'à une date.

### 5.3 Comprendre sa boîte (analyse)

- Tableau de bord : volume reçu par semaine, top expéditeurs, part de spam, place occupée,
  progression du ménage. Personne ne le fait joliment : bonne carte à jouer.

### 5.4 Plus tard

- Résumés et recherche en langage naturel (IA, en option, idéalement locale).
- Lecture et rédaction complètes (devenir un vrai client).
- Gmail, Yahoo, iCloud, IMAP (ADR 0006).

## 6. Noms propres à TriMail

Pour ne pas emprunter les noms des autres, voici des propositions (à valider) :

| Concept | Nom TriMail proposé |
|---|---|
| Filtrage des nouveaux expéditeurs | **Le Sas** |
| Boîte découpée en catégories | **Les Couches** |
| Simulation avant action de masse | **Aperçu à blanc** |
| Vue par expéditeur | **Qui m'écrit** |
| Tableau de bord d'analyse | **Bilan de boîte** |
| Palette de commandes | **Commande rapide** |

## 7. Feuille de route priorisée

Les priorités suivent une idée simple : **d'abord ce qui rend TriMail utile sur la vraie boîte
de Thierry, ensuite ce qui le rend agréable, enfin ce qui le rend malin.**

| Étape | Contenu | Pourquoi maintenant | ADR à prévoir |
|---|---|---|---|
| **P0 — Fondations** | Connexion Graph (ADR 0004/0005), cache SQLite local, synchro *delta*, file d'actions avec annulation, gestion des 429 | Sans ça, rien ne sera rapide ni sûr | Stockage local, synchro, file d'actions |
| **P1 — Le grand ménage** | « Qui m'écrit », filtres rapides, actions de masse groupées, Aperçu à blanc, désabonnement | C'est le besoin n°1 de Thierry et notre différence | Désabonnement |
| **P2 — L'interface qui claque** | Liste virtualisée, animations du §3.2, Commande rapide, raccourcis, deux densités, matériaux translucides | Le ressenti « premium » arrive une fois que le moteur suit | Animations / effets de fenêtre |
| **P3 — Le tri continu** | Le Sas, Les Couches, règles visuelles poussées sur le serveur, plus tard / rappel | Garder la boîte propre après le ménage | Règles serveur |
| **P4 — Bilan de boîte** | Tableau de bord d'analyse | Valoriser le travail fait, repérer les pollueurs | — |
| **P5 — Multi-comptes** | Gmail, puis IMAP (ADR 0006) | La structure est prévue, l'implémentation vient après Hotmail | Déjà couvert par 0006 |
| **P6 — Intelligence** | Classement appris, résumés, recherche en langage naturel, en option | Utile, mais seulement sur des fondations solides | Modèle local ou distant |

## 8. Garde-fous

- Pas de suivi d'ouverture des mails envoyés, pas d'envoi de contenu de mail à un tiers.
- Toute action destructive passe par l'Aperçu à blanc et l'accord explicite.
- Aucun logo, icône, police ou nom de fonctionnalité repris d'une autre appli.
- Mesurer avant d'affirmer « rapide » : viser < 100 ms entre la touche et l'écran, et le
  vérifier avec un banc de test sur une boîte de 50 000 mails.

## Sources

- Superhuman : [IA et assistant (blog officiel)](https://blog.superhuman.com/introducing-email-assistant/),
  [catégorisation automatique (TechCrunch, 2025)](https://techcrunch.com/2025/02/19/superhuman-introduces-ai-powered-categorization-to-reduce-spammy-emails-in-your-inbox),
  [outils IA partout dans la boîte (Dataconomy, 2025)](https://dataconomy.com/2025/12/04/superhumans-ai-email-tools-are-now-everywhere-in-your-inbox)
- Spark : [guide 2026 (Clean Email)](https://clean.email/blog/ai-for-work/spark-mail-ai-review)
- Shortwave : [site officiel](https://shortwave.com/), [changelog](https://www.shortwave.com/changelog/)
- Clean Email et SaneBox : [comparatif 2026 (Mailstrom)](https://mailstrom.co/articles/best-email-cleanup-tools-2026/),
  [comparatif G2](https://www.g2.com/compare/clean-email-vs-sanebox)
- Notion Mail : [annonce de fermeture (9to5Mac, juin 2026)](https://9to5mac.com/2026/06/25/notion-shutting-down-its-ai-powered-email-client-including-mac-and-ios-apps/),
  [aide officielle Notion](https://www.notion.com/help/notion-mail-inbox-is-going-away-what-to-do-next),
  [lancement (TechCrunch, 2025)](https://techcrunch.com/2025/04/15/notion-releases-its-ai-driven-email-inbox)
- Hey, Mimestream, Apple Mail, Outlook : usage public et documentation des éditeurs ;
  connaissances générales non revérifiées ligne par ligne le 2026-11-29.
