# ADR 0009 — File d'actions avec annulation, et respect des limites de Graph

- **Date** : 30 novembre 2026
- **Statut** : proposée

## Contexte

Trier des centaines de mails d'un coup ne doit ni bloquer l'écran, ni tout
casser si Graph répond « trop de requêtes » (HTTP 429), ni être définitif en
cas d'erreur de clic. Il faut une file d'actions et un bouton « Annuler ».

## Options étudiées

1. **Appeler Graph directement à chaque clic** : lent, et une coupure réseau
   au milieu d'un tri de masse laisse la boîte dans un état inconnu.
2. **File d'actions persistée** : l'action s'affiche tout de suite en local,
   part en ligne ensuite, et reste en file tant qu'elle n'est pas confirmée.

## Décision

**Option 2.**

- **Actions prises en charge en P0** : déplacer, marquer lu / non lu, poser ou
  retirer un drapeau. **« Supprimer » = déplacer vers « Éléments supprimés »**,
  jamais de suppression définitive (règle du projet).
- **Chaque action garde ce qu'il faut pour la défaire** : le dossier d'origine,
  l'ancien état lu/non lu, l'ancien drapeau.
- **Annuler** :
  - action encore en file : on la retire, et on remet le cache comme avant ;
  - action déjà envoyée : on met en file l'action inverse (remettre dans le
    dossier d'origine, remettre l'ancien état), sauf si une action plus
    récente a déjà changé ce message : dans ce cas on ne fait rien et on le
    dit (« dépassée »), pour ne pas défaire aussi l'action plus récente.
- **Ordre** : les actions partent une par une, dans l'ordre (Graph limite à
  4 requêtes simultanées par boîte). Le regroupement par `$batch` viendra en
  P1 pour les tris de masse.
- **Persistance** : la file vit dans le cache du compte (ADR 0007), pour
  survivre à une fermeture de TriMail. C'est la seule donnée locale qui n'est
  pas encore en ligne.
- **Échecs** :
  - **429 ou 503** : on attend la durée indiquée par `Retry-After` (bornée à
    5 minutes), sinon on recule de façon exponentielle avec un peu de hasard
    (1 s, 2 s, 4 s… plafonné), puis on réessaie ; au-delà de 6 tentatives,
    l'action reste en file et on le signale.
  - **404** (message disparu en ligne) ou **400** : l'action est abandonnée, le
    cache est corrigé par la synchro suivante, Thierry est prévenu.
  - **Coupure réseau** (connexion refusée ou coupée, délai dépassé, réponse
    tronquée) : traitée comme un 503 sans `Retry-After`, donc réessayée avec
    le même recul (ajouté le 1er décembre 2026).
  - **Budget global** : une même exécution (une synchro, par exemple) ne
    s'autorise que **40 nouvelles tentatives** au total, toutes requêtes
    confondues. Au-delà, on s'arrête et on dit de réessayer plus tard, au
    lieu d'attendre des heures sur un réseau en panne.
  - **401** : on renouvelle le jeton (en enregistrant le nouveau jeton de
    rafraîchissement si Microsoft en envoie un), puis on refait la requête
    une fois. Au plus **3 renouvellements** par exécution : une synchro
    d'une grosse boîte peut durer plus longtemps que la vie d'un jeton
    d'accès (environ une heure). Si le renouvellement échoue, on s'arrête et
    on conseille `trimail login`.
- **Logs** : on journalise le type d'action, le code HTTP et le nombre de
  tentatives. Jamais l'expéditeur, le sujet ni l'adresse.

## Conséquences

- Vérifié (doc Microsoft Learn, *throttling* et *throttling limits*) : 429 avec
  `Retry-After` en secondes ; recul exponentiel conseillé sans `Retry-After` ;
  Outlook limite à 10 000 requêtes / 10 min et 4 requêtes simultanées par
  boîte.
- Supposé : la limite de simultanéité ne se règle pas en attendant
  `Retry-After` (réponse communautaire) ; en restant à une requête à la fois,
  on ne devrait pas la toucher.
- Une annulation après envoi n'est pas magique : si le message a changé en
  ligne entre-temps, la boîte en ligne gagne (ADR 0008).
- Le code de la file et des reculs est testé sans réseau, avec une horloge et
  un faux serveur simulés.
