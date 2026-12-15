# ADR 0012 — Analyse de la boîte et plan de rangement proposé

- **Date** : 14 décembre 2026
- **Statut** : acceptée (demande de Thierry du 14 décembre 2026)

## Contexte

Thierry ne veut ni ligne de commande ni « mille questions ». Il veut une appli
qui lit toute sa boîte, propose elle-même un rangement complet comme le ferait
un expert, puis apprend de ses corrections. Rien d'important ne doit se perdre.

## Options étudiées

1. **Règles écrites à la main par Thierry** avant tout tri : précis, mais c'est
   exactement le questionnaire qu'il refuse.
2. **Modèle d'IA** qui classe chaque mail : puissant, mais envoie le contenu des
   mails à un service externe, coûte, et sort du périmètre P1 (l'IA est en P6).
3. **Analyse locale par expéditeur, avec heuristiques et règles apprises** :
   tout reste sur le PC, chaque proposition est expliquée, et chaque
   correction devient une règle.

## Décision

**Option 3.**

- L'appli lit **tous les dossiers** (sauf Brouillons et Éléments supprimés),
  dossiers créés par Thierry compris, en synchro delta (ADR 0008).
- Les mails sont regroupés **par expéditeur** (« Qui m'écrit »). Chaque
  expéditeur reçoit une catégorie : Banque & assurances, Factures &
  abonnements, Administration, Achats & livraisons, Voyages, Réseaux sociaux,
  Notifications, Newsletters & promos, ou Non classé (laissé en place).
- Indices utilisés, dans l'ordre : règle de Thierry, puis « tu lui écris »
  (destinataires des Éléments envoyés = **Personnes**, qui restent en boîte de
  réception), domaine connu, objets des mails, adresse d'envoi en masse,
  classement « Autres » d'Outlook.
- Un dossier existant qui joue déjà le rôle (« Ma banque ») est **réutilisé** ;
  sinon un dossier est créé.
- Garde-fous codés en dur : un mail avec drapeau ne bouge jamais ; seuls la
  boîte de réception et l'archive sont rangées (ce que Thierry a déjà classé
  ailleurs reste) ; un mail non lu récent d'une personne reste.
- **Jamais de suppression dans le plan.** Les promos de plus d'un an sont
  seulement *proposées* pour « Éléments supprimés », dans une case décochée
  par défaut.
- Chaque correction (« Garder », « Mettre dans Banque »…) devient une
  **règle** par adresse ou par domaine, stockée dans `rules.json` à côté de la
  liste des comptes, et gagne sur toute supposition aux analyses suivantes.
- Chaque rangement appliqué est inscrit dans `history.json` et **annulable**
  depuis l'appli (actions inverses, ADR 0009).

## Conséquences

- Nouveaux champs synchronisés : nom de l'expéditeur, destinataires (20 au
  plus) et classement Focus/Autres. Le cache passe sa version 2 (déjà
  reconstruit par l'ADR 0011).
- Les listes de domaines sont un point de départ belge et européen, à
  enrichir ; les règles de Thierry comblent les trous.
- Supposé : `$select=toRecipients,inferenceClassification` est accepté par la
  requête delta des messages (à vérifier au premier essai réel).
- `rules.json` contient des adresses e-mail, en local seulement, comme le
  cache ; il n'est jamais versionné.

## Révision du 2026-12-15 (revue externe)

Trois propositions du plan réel étaient douteuses. Ordre des indices pour la
destination d'un expéditeur, désormais :

1. Règle de Thierry.
2. Dossier où il range déjà cet expéditeur. **Nouveau :** pour une adresse
   sur un service public (Gmail, Hotmail…) ou un expéditeur au domaine connu
   (réseau social, banque…), il faut que **la majorité de tous ses mails** y
   soit déjà ; quelques mails rangés ne décident plus pour tous les autres.
   La raison affichée le dit (« seulement 2 sur 37 rangé(s) dans … »).
3. **Nouveau :** un dossier de Thierry qui porte le nom de l'organisation
   (`@exempla.be` → « Exempla – documents »), en mot entier, d'au moins
   4 lettres ; les dossiers « fourre-tout » ne comptent pas.
4. Catégorie devinée.

Conséquence : moins de déplacements proposés pour les personnes et les
expéditeurs connus ; ceux qui restent en place restent corrigeables à la main,
et chaque correction devient une règle.

## Révision du 15 décembre 2026 : thèmes, famille et rejeu sur la vraie boîte

Le plan a été rejoué sur la boîte exportée de Thierry et comparé à un plan de
référence fait à la main, mail par mail : 42 % d'accord. Trois règles générales
ont été ajoutées. Aucune ne contient un expéditeur de Thierry.

Entre l'étape 3 et l'étape 4, dans cet ordre :

- **Thème** : si la majorité des objets d'un expéditeur parle d'école (devoir,
  bulletin, cours…) ou de sécurité (code, connexion, mot de passe…), ses mails
  vont dans le dossier de Thierry pour ce thème (« Scolarité & école »,
  « Sécurité & comptes »). **Exception à la règle des personnes** : l'école
  s'applique aussi aux personnes à qui il écrit, par exemple les professeurs.
  La sécurité l'emporte aussi sur un dossier rangé à la main, car quelques
  achats rangés ne font pas des alertes de compte des achats.
- **Famille** : un expéditeur qui porte son nom de famille (lu sur ses mails
  envoyés) va dans son dossier « Famille ».
- Ces règles n'utilisent que des dossiers **existants**. Elles n'en créent
  jamais.

« À jeter » propose aussi les vieux avis de non-remise (mailer-daemon,
postmaster). Chaque avis est jugé sur son propre expéditeur, pour ne jamais
entraîner tout un groupe.

### Complément : formations, chèques-repas et sécurité élargie

- Deux thèmes s'ajoutent : **formations** (tuto, MOOC, « formation », webinaire…) et **chèques-repas** (Sodexo/Pluxee, Edenred, Monizze, éco-chèques). Comme les autres thèmes, ils n'envoient un mail que dans un dossier que Thierry a déjà créé, et seulement si la majorité des objets du groupe en parlent.
- Les mots sont cherchés en début de mot : « Informations sur votre compte » n'est pas une formation.
- La sécurité reconnaît aussi OAuth, la double authentification et la vérification d'adresse.
- Les salles de sport (Basic-Fit…) rejoignent la santé.
- Rejeu sur la vraie boîte : 59,3 % d'accord avec l'analyse de Claude, 62,0 % après ce changement.

### Complément : dossier au nom d'un expéditeur

- Un dossier dont le premier mot est le nom d'une entreprise qui écrit à Thierry (« Microsoft achat ») est le dossier de cette entreprise, même sans tiret. Il n'accueille plus les colis UPS, bpost ou SOSav.
- Trouvé en vérifiant la 0.6.0 sur la vraie boîte avant le premier rangement. Le rejeu compte maintenant la taille réelle des dossiers, comme l'appli.
