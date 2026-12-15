# 0015 — Étiquette « suspect » pour les mails qui ressemblent à de l'hameçonnage

- **Date :** 2026-12-15
- **Statut :** proposée

## Contexte

La revue externe du 2026-12-15 a relevé, dans la quarantaine, des mails qui
ressemblent à de l'hameçonnage : un nom affiché de grande marque (« COSTCO »)
envoyé depuis un domaine sans rapport (un domaine de notaire au Royaume-Uni),
ou plus généralement un nom affiché qui ne correspond pas au domaine.
Aujourd'hui, TriMail les montre comme n'importe quelle promo : Thierry n'a
aucun signal pour se méfier, et pourrait « remettre » un tel mail ou cliquer
dedans.

## Options étudiées

1. **Ne rien faire.** Outlook a déjà son filtre ; mais ces mails sont passés
   à travers, donc le besoin est réel.
2. **Étiquette « suspect » calculée en local, sans rien télécharger de plus.**
   Règles simples sur ce que le cache connaît déjà (nom affiché, adresse,
   domaine) :
   - le nom affiché contient une marque connue de TriMail (listes de
     domaines de `analysis.rs` : banques, boutiques, réseaux…) alors que le
     domaine d'envoi n'est pas celui de cette marque ;
   - le nom affiché contient lui-même une adresse e-mail différente de
     l'adresse d'envoi (« service@banque.be <x@autre.xyz> ») ;
   - le domaine imite une marque connue à une lettre près (`paypa1`,
     `amaz0n`).
   Coût : quelques fausses alertes possibles ; aucune dépendance, aucun appel
   réseau en plus.
3. **Lire les en-têtes d'authentification (SPF, DKIM, DMARC)** que Microsoft
   ajoute aux mails. Plus fiable, mais il faut demander ces en-têtes à
   Microsoft Graph pour chaque mail (requête en plus, et contenu de mail à
   manipuler). Supposé faisable via les en-têtes du message ; à vérifier.
4. **Déplacer automatiquement les suspects** (vers les indésirables).
   Écarté : TriMail ne bouge rien sans l'accord de Thierry.

## Décision

Option 2 d'abord, en **simple étiquette** : un badge « suspect » avec sa
raison en clair (« se présente comme COSTCO mais écrit depuis
expensesofnotary.org.uk »), dans les écrans « À jeter », « Quarantaine » et
dans la liste des mails d'un expéditeur.

- L'étiquette **n'agit jamais seule** : elle ne coche rien, ne déplace rien,
  ne crée aucune règle.
- « Remettre » un mail suspect demande une confirmation de plus, qui rappelle
  de ne pas cliquer sur ses liens.
- Rien n'est journalisé avec l'adresse ou le sujet (règle du CLAUDE.md).
- L'option 3 pourra compléter plus tard, dans un ADR à part, si l'option 2
  laisse passer trop de cas.

## Conséquences

- Nouveau champ calculé dans le plan (`suspect: Option<String>`), sans
  changement du cache ni de la synchronisation.
- Tests avec des données inventées pour chaque règle, et pour les faux
  positifs connus (une vraie adresse de la marque, une marque citée dans
  l'objet seulement).
- Risque : une marque absente des listes n'est pas reconnue ; un expéditeur
  honnête qui écrit au nom d'une marque (revendeur) peut être étiqueté. Le
  texte dit « à vérifier », jamais « dangereux ».
- À coder seulement après acceptation de cet ADR par Thierry.
