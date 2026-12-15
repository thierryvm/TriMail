# 0015 — Lire les mails dans TriMail, mis en page mais sans danger

- **Date :** 2026-12-15
- **Statut :** acceptée

## Contexte

Thierry valide le plan de rangement expéditeur par expéditeur. Le nom de l'expéditeur et le
sujet ne suffisent pas toujours : il veut ouvrir chaque mail proposé pour vérifier avant de
ranger ou de jeter. Depuis la 0.2, un clic sur un mail du volet expéditeur l'ouvrait déjà en
texte brut, mais rien ne le montrait, et un texte brut de newsletter ou de facture est souvent
illisible. La quarantaine, elle, ne permettait pas du tout de lire un mail.

Un mail est du contenu hostile par principe : scripts, formulaires, pixels espions qui
signalent à l'expéditeur que le mail a été lu, liens d'hameçonnage.

## Options étudiées

- **Garder le texte brut** : aucun risque, mais peu lisible ; ne répond pas à la demande.
- **Afficher le HTML tel quel** dans la fenêtre de l'appli : lisible, mais un script du mail
  tournerait à côté des commandes Tauri, et chaque image distante préviendrait l'expéditeur.
- **Seulement un bouton « Ouvrir dans Outlook »** : sûr, mais on quitte l'appli pour chaque
  mail, ce qui casse la vérification d'une liste.
- **HTML nettoyé dans un cadre isolé, plus un bouton Outlook** : retenu.

## Décision

Un lecteur intégré, protégé par trois murs indépendants :

1. **Nettoyage côté Rust** avec la crate `ammonia` (liste blanche, basée sur le parseur HTML de
   Servo, maintenue par l'équipe rust-ammonia) : plus de script, de formulaire, de bloc
   `<style>`, d'attribut `on…`. Les liens perdent leur adresse (le texte reste). Les images
   distantes et `cid:` sont retirées ; seules les images déjà contenues dans le mail
   (`data:image/png|jpeg|gif|webp;base64`) restent, jamais le SVG. Les déclarations CSS qui
   pourraient charger quelque chose (`url(`, `@import`, `expression`…) sont retirées.
2. **Cadre `<iframe sandbox="">`** : aucun script ne peut s'exécuter, aucune navigation, aucun
   accès à l'appli.
3. **Politique de contenu dans le cadre** : `default-src 'none'; img-src data:;
   style-src 'unsafe-inline'`. Vérifié dans Chrome : une image distante et un `url()` CSS
   glissés exprès sont bloqués par cette politique.

L'appli dit ce qu'elle a bloqué (« 2 images bloquées, 1 lien désactivé ») et propose
**« Ouvrir dans Outlook »**, qui ouvre le `webLink` de Graph dans le navigateur par défaut.
Seule une adresse `https://outlook.live.com/`, `outlook.office.com` ou `outlook.office365.com`
est acceptée, revérifiée côté Rust. Un bouton **« Texte seul »** garde l'ancienne vue, qui sert
aussi de secours si le mail est trop gros.

Lire ne marque pas le mail comme lu (simple `GET` Graph). Les pièces jointes sont listées
(nom et taille), jamais téléchargées.

## Conséquences

- Nouvelle dépendance `ammonia` 4.2 dans `trimail-core` (carte blanche de Thierry du
  2026-12-14 pour les dépendances non destructives).
- Les images des newsletters ne s'affichent pas : c'est voulu (pixels espions). Pour les voir,
  Outlook.
- Les liens ne sont pas cliquables dans TriMail : c'est voulu aussi (hameçonnage).
- Le lecteur est disponible depuis le volet d'un expéditeur (À ranger, À jeter) et depuis la
  Quarantaine, avec mail précédent / suivant (flèches du clavier) et Échap pour revenir.
- Supposé, à revérifier sur la vraie boîte : la forme exacte du `webLink` des comptes
  personnels (`https://outlook.live.com/owa/?ItemID=…`).
