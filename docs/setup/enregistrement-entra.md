# Enregistrer TriMail chez Microsoft (Entra ID)

Durée : une quinzaine de minutes. Résultat : un **Client ID** (un GUID) à mettre
dans la variable `TRIMAIL_CLIENT_ID`. Aucun secret n'est créé.

## Étape 0 — Avoir son propre annuaire (tenant)

Microsoft ne permet plus de créer un enregistrement d'application hors d'un
annuaire. Symptôme : dans le portail, un bandeau indique que la création
d'applications en dehors d'un annuaire est dépréciée, ou le bouton « Nouvelle
inscription » est absent.

Solution : créer un annuaire à toi, gratuit.

1. Va sur <https://azure.microsoft.com/free> et crée un compte Azure gratuit avec
   ton compte Microsoft. Microsoft peut demander une carte bancaire pour vérifier
   ton identité : rien n'est facturé tant que tu restes dans le gratuit, et
   l'enregistrement d'application ne coûte rien.
2. Un annuaire par défaut est créé avec le compte. Vérifie dans
   <https://entra.microsoft.com> (en haut à droite, « Changer d'annuaire ») que tu
   es bien dessus.

### Sécuriser l'annuaire (5 minutes, à faire une fois)

Cet annuaire contrôle l'application qui a accès à ta boîte : qui le prend peut
modifier ses URI de redirection.

- Active l'**authentification multifacteur** sur ton compte Microsoft
  (<https://account.microsoft.com/security>).
- Garde **un seul propriétaire** sur l'application (onglet **Propriétaires**).
- De temps en temps, vérifie que la liste des **URI de redirection** n'a pas
  changé (étape 1, point 4).

## Étape 1 — Créer l'enregistrement

1. Dans <https://entra.microsoft.com> : **Entra ID** → **Inscriptions
   d'applications** → **Nouvelle inscription**.
2. Nom : `TriMail`.
3. Types de comptes pris en charge : **Comptes Microsoft personnels uniquement**.
4. URI de redirection : plateforme **Client public/natif (mobile et bureau)**,
   valeur `http://localhost`. TriMail écoutera sur `127.0.0.1` avec un port
   choisi au hasard, ce qu'Entra accepte pour cette adresse.
5. **Inscrire**.

## Étape 2 — Autoriser les flux clients publics

**Authentification** → en bas, **Autoriser les flux clients publics** → **Oui** →
**Enregistrer**. C'est ce qui permet le repli par code d'appareil
(`--device-code`).

Ne crée **aucun** secret ni certificat dans « Certificats et secrets ».

## Étape 3 — Permissions

**Autorisations d'API** → **Ajouter une autorisation** → **Microsoft Graph** →
**Autorisations déléguées**, puis coche :

- `openid`
- `offline_access`
- `Mail.ReadWrite`
- `MailboxSettings.ReadWrite` (TriMail ne la demandera qu'au moment de gérer les
  règles, pas à la première connexion)

Pas besoin de « consentement administrateur » : tu donneras ton accord à la
première connexion. Microsoft affichera peut-être « éditeur non vérifié » : c'est
normal pour une application perso, c'est la tienne.

## Étape 4 — Récupérer le Client ID

Page **Vue d'ensemble** → copie **ID d'application (client)**.

Sous Windows, dans PowerShell, une fois pour toutes (variable utilisateur) :

```powershell
[Environment]::SetEnvironmentVariable('TRIMAIL_CLIENT_ID', '<colle-le-GUID-ici>', 'User')
```

Sous macOS ou Linux, ajoute cette ligne à ton profil de shell (`~/.zshrc` ou
`~/.bashrc`) :

```sh
export TRIMAIL_CLIENT_ID='<colle-le-GUID-ici>'
```

Rouvre le terminal, puis vérifie :

```powershell
cargo run
```

La ligne `Client ID: configured` doit apparaître. Le GUID n'est jamais à mettre
dans git, même s'il n'est pas secret.

## Révoquer l'accès

Pour couper l'accès de TriMail à ta boîte : <https://account.microsoft.com> →
**Confidentialité** → **Applications et services ayant accès à vos données** →
TriMail → supprimer. Puis `trimail logout` pour vider le trousseau.

## En cas de souci

| Symptôme | Cause probable |
| --- | --- |
| Bandeau « création hors annuaire dépréciée », pas de « Nouvelle inscription » | Étape 0 à faire. |
| `AADSTS50020` | Mauvais type de compte à l'étape 1, point 3 : il faut « comptes personnels uniquement ». |
| `AADSTS50194` | Application créée en « locataire unique » mais utilisée sur `/common` : refais l'étape 1, point 3. |
| `unauthorized_client`, « not enabled for consumers » (famille `AADSTS700016`) | L'application n'accepte pas les comptes personnels : étape 1, point 3. |
| `AADSTS7000218` (client_assertion requis) | Étape 2 oubliée. |
| `authorization_pending` | Normal en mode `--device-code` : TriMail attend que tu valides dans le navigateur. |
| `expired_token` | Le code d'appareil a expiré (environ 15 minutes) : relance la connexion. |
| « Éditeur non vérifié » | Normal pour une application perso. |
