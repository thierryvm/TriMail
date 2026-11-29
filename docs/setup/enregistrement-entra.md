# Enregistrer TriMail chez Microsoft (Entra ID)

Durée : une quinzaine de minutes. Résultat : un **Client ID** (un GUID) à mettre
dans la variable `TRIMAIL_CLIENT_ID`. Aucun secret n'est créé.

## Étape 0 — Avoir son propre annuaire (tenant)

Un compte Microsoft perso (Hotmail, Outlook.com) ne peut pas créer
d'enregistrement d'application tout seul : le portail tombe sur l'annuaire
« Microsoft Services » et renvoie l'erreur `AADSTS50020`.

Solution : créer un annuaire à toi, gratuit.

1. Va sur <https://azure.microsoft.com/free> et crée un compte Azure gratuit avec
   ton compte Microsoft. Microsoft peut demander une carte bancaire pour vérifier
   ton identité : rien n'est facturé tant que tu restes dans le gratuit, et
   l'enregistrement d'application ne coûte rien.
2. Un annuaire par défaut est créé avec le compte. Vérifie dans
   <https://entra.microsoft.com> (en haut à droite, « Changer d'annuaire ») que tu
   es bien dessus, et pas sur « Microsoft Services ».

## Étape 1 — Créer l'enregistrement

1. Dans <https://entra.microsoft.com> : **Identité** → **Applications** →
   **Inscriptions d'applications** → **Nouvelle inscription**.
2. Nom : `TriMail`.
3. Types de comptes pris en charge : **Comptes Microsoft personnels uniquement**.
4. URI de redirection : plateforme **Client public/natif (mobile et bureau)**,
   valeur `http://localhost`.
5. **Inscrire**.

## Étape 2 — Autoriser les flux clients publics

**Authentification** → en bas, **Autoriser les flux clients publics** → **Oui** →
**Enregistrer**. C'est ce qui permet la connexion par code d'appareil.

Ne crée **aucun** secret ni certificat dans « Certificats et secrets ».

## Étape 3 — Permissions

**Autorisations d'API** → **Ajouter une autorisation** → **Microsoft Graph** →
**Autorisations déléguées**, puis coche :

- `Mail.ReadWrite`
- `MailboxSettings.ReadWrite`
- `offline_access`

Pas besoin de « consentement administrateur » : tu donneras ton accord à la
première connexion.

## Étape 4 — Récupérer le Client ID

Page **Vue d'ensemble** → copie **ID d'application (client)**.

Puis, dans PowerShell, une fois pour toutes (variable utilisateur) :

```powershell
[Environment]::SetEnvironmentVariable('TRIMAIL_CLIENT_ID', '<colle-le-GUID-ici>', 'User')
```

Rouvre le terminal, puis vérifie :

```powershell
cargo run
```

La ligne `Client ID: configured` doit apparaître. Le GUID n'est jamais à mettre
dans git, même s'il n'est pas secret.

## En cas de souci

| Symptôme | Cause probable |
| --- | --- |
| `AADSTS50020` | Tu es sur l'annuaire « Microsoft Services » : refais l'étape 0. |
| `AADSTS7000218` (client_assertion requis) | Étape 2 oubliée. |
| `AADSTS50194` / mauvais type de compte | Étape 1, point 3 : il faut « comptes personnels ». |
