# ADR 0011 — Envoi des actions à Microsoft Graph, avec identifiants immuables

- **Date** : 14 décembre 2026
- **Statut** : acceptée (carte blanche de Thierry du 14 décembre 2026)

## Contexte

La file d'actions (ADR 0009) existe, mais rien ne part encore vers la vraie
boîte. Pour ranger, il faut traduire chaque action en requête Graph. Un piège :
par défaut, Graph **change l'identifiant d'un mail quand on le déplace**.
L'annulation d'un déplacement (« remettre ce mail où il était ») viserait alors
un identifiant qui n'existe plus.

## Options étudiées

1. **Lire le nouvel identifiant dans la réponse du déplacement** et réécrire
   la file : fragile (la réponse peut se perdre en route), et le cache doit
   suivre chaque changement d'identifiant.
2. **Identifiants immuables** (`Prefer: IdType="ImmutableId"`) : Graph garde
   le même identifiant d'un dossier à l'autre de la même boîte.

## Décision

**Option 2.**

- Toutes les requêtes Graph de TriMail (synchro et actions) envoient
  `Prefer: IdType="ImmutableId"`.
- Le schéma du cache passe en version 2 : un cache existant, rempli avec les
  anciens identifiants, est reconstruit à la prochaine synchro. C'est sans
  perte, puisque la boîte en ligne fait foi.
- Correspondance des actions :
  - **déplacer** : `POST /me/messages/{id}/move` avec `destinationId` ;
  - **lu / non lu** : `PATCH /me/messages/{id}` avec `isRead` ;
  - **drapeau** : `PATCH /me/messages/{id}` avec `flag.flagStatus`.
- Aucune requête `DELETE`, jamais. « Supprimer » reste un déplacement vers
  « Éléments supprimés ».
- Un identifiant qui contient autre chose que des caractères base64 est refusé
  avant tout appel réseau (il ne peut pas détourner l'adresse de la requête).
- Réponses : 2xx = fait ; 429/503/504 ou coupure = on réessaie (ADR 0009) ;
  400/404/409/410 = action abandonnée, la synchro suivante corrige le cache ;
  401 = l'action reste en file, l'appelant renouvelle le jeton et relance.
- **Simulation** : l'aperçu se fait *avant* la file (le plan de rangement
  montre ce qui va bouger) ; rien n'entre en file sans validation de Thierry.

## Conséquences

- Vérifié (Microsoft Learn, « Obtain immutable identifiers for Outlook
  resources ») : l'en-tête `Prefer: IdType="ImmutableId"` fait renvoyer des
  identifiants qui ne changent pas lors d'un déplacement dans la même boîte.
- Les anciens caches sont reconstruits une fois.
- Les envois restent un par un ; le regroupement `$batch` viendra avec les
  rangements de masse.
