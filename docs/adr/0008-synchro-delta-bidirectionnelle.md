# ADR 0008 — Synchronisation dans les deux sens par requêtes *delta*

- **Date** : 30 novembre 2026
- **Statut** : proposée

## Contexte

Thierry veut que ce qu'il fait dans TriMail s'applique en ligne, et que ce qui
arrive en ligne (nouveau mail, tri fait depuis son téléphone) apparaisse dans
TriMail. Le cache local (ADR 0007) doit donc suivre la boîte sans tout
retélécharger à chaque fois.

## Options étudiées

1. **Tout relire à chaque synchro** : simple, mais des milliers de requêtes
   pour une grosse boîte ; on se fait limiter (429) très vite.
2. **Requêtes *delta* de Graph** : Graph renvoie seulement ce qui a changé
   depuis la dernière fois, grâce à un jeton de reprise (`deltaLink`).
3. **Notifications (webhooks)** : Graph prévient TriMail en direct, mais il
   faut une adresse publique pour les recevoir ; inadapté à une application de
   bureau. À reconsidérer plus tard, peut-être.

## Décision

**Option 2.**

- **Sens « en ligne → local »** :
  - les dossiers avec `/me/mailFolders/delta` ;
  - les messages, dossier par dossier, avec
    `/me/mailFolders/{id}/messages/delta`, en ne demandant que les champs
    utiles (`$select`).
  - On suit les `@odata.nextLink` jusqu'au `@odata.deltaLink`, qu'on enregistre
    dans le cache **à la fin d'une page appliquée**, dans la même transaction
    que les messages : une synchro coupée reprend là où elle s'est arrêtée.
  - Une entrée `@removed` retire le message du dossier en local (il a été
    supprimé ou déplacé ; s'il a été déplacé, il réapparaîtra par la synchro de
    l'autre dossier).
  - **410 Gone** ou erreur `syncStateNotFound` : le jeton n'est plus valable,
    on vide ce dossier en local et on refait une synchro complète de ce dossier
    (et seulement de lui).
- **Sens « local → en ligne »** : toute action passe par la file d'actions
  (ADR 0009), qui l'envoie à Graph. La synchro suivante confirme le résultat.
- **Conflits** : **la boîte en ligne gagne toujours.** Si une action locale
  échoue parce que le message a changé ou disparu en ligne, on l'abandonne, on
  le signale à Thierry et on resynchronise.
- **Garde-fous d'une synchro** (ajoutés le 1er décembre 2026, après la revue
  sécurité de `trimail sync`) :
  - un lien de reprise (enregistré dans le cache ou reçu de Graph) doit viser
    Microsoft Graph **et** la requête *delta* des messages d'un dossier
    (`v1.0/me/mailFolders/<id>/messages/delta`). Un lien enregistré qui ne
    colle pas est jeté et le dossier repart de zéro ; un lien reçu qui ne
    colle pas arrête la synchro sans rien enregistrer ;
  - si Graph renvoie un lien déjà suivi pendant la même synchro, on s'arrête
    (sinon on tournerait en rond jusqu'à la limite de pages) ;
  - une synchro dure au plus **2 heures**, tous dossiers confondus. Au-delà,
    on s'arrête proprement : tout ce qui a été appliqué est gardé, et
    `trimail sync` reprend là où elle s'est arrêtée.
- **Identifiants stables** : on envoie l'en-tête `Prefer: IdType="ImmutableId"`
  sur toutes les requêtes, pour qu'un message déplacé garde le même
  identifiant.

## Conséquences

- Vérifié (doc Microsoft Learn, *delta query* et *message delta*) : `@removed`
  pour un message supprimé ou sorti du dossier, 410 + resynchro complète,
  jetons de reprise sans durée de vie documentée.
- Vérifié (doc Microsoft Learn, *Outlook immutable id*) : l'en-tête doit être
  répété sur chaque requête ; `nextLink` et `deltaLink` restent compatibles.
- **Supposé, à vérifier** : que `ImmutableId` fonctionne sur un compte
  personnel Outlook.com (la doc ne le dit ni oui ni non, et un fil Microsoft
  Q&A signale des incohérences avec *delta*). Vérification prévue en lecture
  seule sur la boîte de Thierry ; sinon on retombe sur les identifiants normaux
  et on traite un déplacement comme « retiré ici, apparu là ».
- Pas de synchro en arrière-plan en P0 : elle se lance par une commande
  (`trimail sync`). La synchro automatique viendra avec l'interface.
