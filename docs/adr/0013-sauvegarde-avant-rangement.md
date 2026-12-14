# 0013 — Sauvegarde complète avant tout rangement, quarantaine et analyse en profondeur

- **Date :** 2026-12-14
- **Statut :** acceptée

## Contexte

Après le premier essai de l'appli (v0.1.0), Thierry a demandé :

1. une sauvegarde complète de sa boîte avant toute action réelle, dans un dossier qu'il choisit, pour travailler sans crainte de perdre des mails importants ;
2. qu'aucune suppression ne soit définitive, mais qu'elle passe par un dossier dédié ;
3. une analyse qui descend dans chaque dossier et sous-dossier, tient compte de la structure déjà en place sans la considérer comme sacrée ;
4. deux étapes séparées « À ranger » et « À jeter », rien de coché d'office, la possibilité de voir et d'ouvrir les mails, un menu « Corriger » avec ses vrais dossiers ;
5. une interface refaite, avec une partie Paramètres.

## Options étudiées

**Format de sauvegarde.**
- *Fichiers `.eml` (MIME) via `GET /me/messages/{id}/$value`* : format standard, chaque mail s'ouvre d'un double-clic dans Outlook, pièces jointes comprises, lisible sans TriMail. Un fichier par mail.
- *Export PST* : non disponible via Microsoft Graph pour un compte personnel.
- *Copie JSON des métadonnées* : ne sauve ni le corps complet ni les pièces jointes. Insuffisant.

**Quarantaine.**
- *Éléments supprimés* : Outlook.com peut le vider automatiquement. Écarté.
- *Dossier dédié « TriMail – Quarantaine »* : seul Thierry le vide. Retenu.

**Restauration.**
- *Réimport MIME via `POST /me/mailFolders/{id}/messages`* : Microsoft Graph crée alors des brouillons (limite documentée), et refuse les corps de plus de 4 Mo. Le contournement connu passe par l'API d'import/export Exchange, réservée aux comptes professionnels.
- Décision : la restauration depuis TriMail fera l'objet d'une PR séparée, avec ce défaut expliqué. En attendant, chaque `.eml` s'ouvre dans Outlook.

## Décision

- **Sauvegarde** (`crates/trimail-core/src/backup.rs`) : chaque mail de chaque dossier (dossiers d'Outlook compris) est copié en `.eml` sous `<dossier choisi>/TriMail - Sauvegardes/<compte>/`, dans une arborescence qui reproduit celle de la boîte. Noms de fichiers sûrs sous Windows, macOS et Linux (caractères interdits, noms réservés, longueur). Écriture dans un fichier `.part` puis renommage. Un index `trimail-index.tsv` (id → fichier) rend la sauvegarde incrémentale et reprenable ; une ligne qui sortirait du dossier de sauvegarde est ignorée.
- **Garde-fou** : `Service::apply` refuse d'agir sans sauvegarde, et ne déplace que les mails dont l'id figure dans l'index. Un mail arrivé après la sauvegarde n'est pas touché tant qu'elle n'a pas été mise à jour.
- **Quarantaine** : « À jeter » déplace vers « TriMail – Quarantaine » (créé au besoin). Annulable comme tout déplacement. Les mails déjà en quarantaine ne sont jamais reproposés.
- **Analyse** : le chemin complet des dossiers est calculé (`02 Assurances / Ethias`). Quand Thierry a déjà rangé au moins deux mails d'un expéditeur, et plus de la moitié de ceux qu'il a rangés, dans un même dossier, ce dossier devient la proposition (après ses règles, avant les suppositions). Les dossiers fourre-tout (À vérifier, Archives, Junk, Notes…) n'enseignent rien. Le contenu de « 00 À vérifier » et « À trier » est trié comme la boîte de réception. Une règle peut viser un sous-dossier par son chemin.
- **Interface** : barre latérale (Accueil, État de ma boîte, Sauvegarde, À ranger, À jeter, Paramètres), sélecteur de dossier natif (crate `rfd`), rien de coché d'office, fiche expéditeur avec ses mails et lecture en texte brut.

## Conséquences

- Nouvelle dépendance : `rfd` (sélecteur de dossier natif), dans l'appli seulement. Carte blanche de Thierry pour les dépendances non destructives (2026-12-14).
- La première sauvegarde lit toute la boîte, un mail à la fois : compter quelques minutes par millier de mails. Vérifié par tests avec une source simulée ; le débit réel sur Outlook.com reste à mesurer.
- Un mail que Graph refuse de fournir est compté comme « non sauvegardé » et ne sera jamais déplacé par TriMail.
- La sauvegarde contient le contenu des mails en clair sur le disque choisi par Thierry : c'est le but. Rien n'en est écrit dans les journaux.
- Reste à faire : restauration (PR séparée), compte Gmail et sa sauvegarde (ADR multi-comptes 0006).
