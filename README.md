<p align="center">
  <img src="assets/brand/trimail-icon.svg" width="88" alt="">
</p>

<h1 align="center">TriMail</h1>

<p align="center">
  <b>Ta boîte Hotmail / Outlook.com enfin rangée, sans rien perdre.</b><br>
  Une appli Windows qui lit toute ta boîte, te propose un plan de rangement complet,
  et ne touche à rien sans ton accord. Tout reste sur ton PC.
</p>

<p align="center">
  <a href="https://github.com/thierryvm/TriMail/releases/latest"><b>⬇ Télécharger pour Windows</b></a>
  ·
  <a href="#comment-ça-marche">Comment ça marche</a>
  ·
  <a href="SECURITY.md">Sécurité et vie privée</a>
</p>

https://github.com/user-attachments/assets/b48016af-d3b2-4892-ac6b-5d69e0cd8814

<p align="center"><sub>▶ La présentation en 46 secondes, avec le son (musique et bruitages originaux). <a href="https://github.com/thierryvm/TriMail/raw/main/docs/video/trimail-presentation.mp4">Télécharger en 1080p</a></sub></p>

![L'écran « À ranger » : chaque expéditeur, où TriMail propose de le ranger, et pourquoi](docs/captures/sort.png)

<sub>La vidéo et toutes les captures utilisent des données inventées.</sub>

---

## Pourquoi TriMail ?

Après des années, une boîte mail devient un grenier : des milliers de mails dans la boîte de
réception, des dossiers créés à la va-vite, des promos de 2019, et cette facture importante
qu'on ne retrouve jamais. Ranger à la main prend des soirées entières. Les règles d'Outlook
aident pour le courrier qui arrive, mais pas pour tout ce qui est déjà là.

TriMail fait le gros du travail à ta place, comme un assistant qui connaît le métier :

- il **lit toute la boîte**, chaque dossier et chaque sous-dossier ;
- il **comprend comment tu ranges déjà** (« les mails d'Ethias vont dans 02 Assurances / Ethias ») et s'en sert ;
- il **propose un plan complet** : quoi ranger, où, et pourquoi, expéditeur par expéditeur ;
- **tu valides** ce que tu veux, d'un clic, et tu peux tout annuler ensuite.

## Ce que fait TriMail

| | |
|---|---|
| 🛡️ **Sauvegarde d'abord** | Avant toute action, TriMail copie chaque mail sur ton PC en fichier `.eml` (pièces jointes comprises), dans les mêmes dossiers que dans Outlook. Un double-clic sur un `.eml` l'ouvre dans Outlook. Sans sauvegarde, le bouton « Ranger » reste grisé. |
| 🗂️ **État de ma boîte** | Tout l'arbre de tes dossiers, avec le nombre de mails et de non-lus de chacun. |
| 🧭 **À ranger** | Un plan par expéditeur, regroupé par société (MediaMarkt et ses cinq adresses ne font qu'un). Factures, assurances, santé, administration, achats, newsletters… Rien n'est coché d'office. |
| ✏️ **Corriger** | Pas d'accord ? Choisis un de tes vrais dossiers, « Ne pas toucher », « À jeter » ou un nouveau dossier. TriMail retient ta correction pour toutes les analyses suivantes. |
| 👀 **Lire avant de décider** | Un clic sur un expéditeur montre ses mails ; le bouton **Lire** ouvre chaque mail dans TriMail, avec sa mise en page, l'adresse complète de l'expéditeur et ses pièces jointes. Aussi dans la Quarantaine. **Ouvrir dans Outlook** l'affiche dans ton navigateur. |
| 🗑️ **À jeter** | Les vieilles promos partent dans un dossier « TriMail – Quarantaine » que toi seul vides. TriMail ne supprime rien lui-même. |
| ↩️ **Tout s'annule** | Chaque rangement est gardé dans l'historique et peut être défait. |
| 📊 **Rapport** | Exporte toute l'analyse en un fichier qui s'ouvre dans Excel. |
| 🔄 **Mises à jour** | TriMail te prévient quand une nouvelle version existe et s'installe d'un clic. Chaque version est signée : une fausse mise à jour est refusée. |

<table>
  <tr>
    <td><img src="docs/captures/home.png" alt="Accueil : les quatre étapes, sauvegarde d'abord"></td>
    <td><img src="docs/captures/tree.png" alt="État de ma boîte : l'arbre des dossiers"></td>
  </tr>
  <tr>
    <td><img src="docs/captures/correct.png" alt="Le menu Corriger avec les vrais dossiers"></td>
    <td><img src="docs/captures/drawer.png" alt="Les mails d'un expéditeur"></td>
  </tr>
  <tr>
    <td><img src="docs/captures/backup.png" alt="La sauvegarde"></td>
    <td><img src="docs/captures/trash.png" alt="À jeter : la quarantaine"></td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/captures/reader.png" alt="Un mail ouvert dans TriMail : mise en page gardée, images distantes bloquées, bouton Ouvrir dans Outlook"></td>
  </tr>
</table>

## Nouveautés

**0.6.0 — Lire chaque mail, et un plan plus juste**
- Bouton **Lire** sur chaque mail, dans le volet d'un expéditeur (À ranger, À jeter) et dans la Quarantaine, avec mail précédent / suivant aux flèches du clavier.
- Le mail garde sa mise en page, mais rien n'est chargé depuis internet : pas de pixel espion, liens désactivés, aucun script ([ADR 0015](docs/adr/0015-lecture-des-mails-dans-l-appli.md)). **Ouvrir dans Outlook** pour cliquer un lien ou télécharger une pièce jointe ; **Texte seul** pour la version brute.
- Une catégorie va dans le bon dossier, et non plus dans le dossier d'une marque qui contient le même mot.
- Nouvelles catégories : Jeux & loisirs, fournisseurs d'énergie et d'eau, attestations fiscales ; l'école, la famille et la sécurité retrouvent leurs dossiers.
- Les vieilles publicités de n'importe quel magasin sont proposées dans « À jeter ».
- Le rapport Excel compte tous les déplacements, y compris ceux des expéditeurs regroupés par société.

**0.5.0**
- Un plan moins pressé de deviner l'expéditeur, et les vieilles promos que tu as rangées toi-même restent à leur place.

## Comment ça marche

1. **Installe** TriMail : télécharge `TriMail_…_x64-setup.exe` dans les
   [releases](https://github.com/thierryvm/TriMail/releases/latest) et double-clique dessus.
   Pas besoin de droits administrateur.
2. **Connecte ta boîte** : TriMail ouvre la page de connexion de Microsoft. Ton mot de passe
   reste chez Microsoft ; TriMail ne le voit jamais.
3. **Choisis où ranger la sauvegarde** (un dossier de ton PC ou un disque externe), puis
   **sauvegarde ta boîte**.
4. **Analyse** : TriMail lit tes dossiers et prépare le plan.
5. **Vérifie, corrige, coche**, puis clique sur **Ranger**. Les vieilles promos se traitent à
   part, dans « À jeter ».

Sous le capot, TriMail parle à ta boîte par **Microsoft Graph**, l'interface officielle de
Microsoft. Il garde une copie des en-têtes (expéditeur, objet, date) dans une petite base
locale pour analyser vite, et ne déplace un mail qu'avec l'interface officielle, jamais en le
supprimant.

## Vie privée et sécurité

En bref : **tes mails ne vont nulle part ailleurs que chez Microsoft et sur ton PC.**

- Aucun serveur TriMail, aucun compte TriMail, aucune statistique, aucune publicité.
- Lire un mail dans TriMail ne charge rien depuis internet (images distantes bloquées, liens désactivés, aucun script) et ne le marque pas comme lu.
- Les jetons de connexion sont dans le coffre-fort de Windows (Gestionnaire d'identification),
  jamais dans un fichier.
- TriMail ne supprime rien lui-même ; tout déplacement s'annule. Une fois la quarantaine vidée, les mails sont dans les Éléments supprimés d'Outlook, qu'Outlook peut effacer au bout d'un temps : la copie `.eml` de la sauvegarde reste alors sur ton PC.
- Le code est ouvert : chacun peut vérifier ce qu'il fait.

Tous les détails, et comment signaler une faille : [SECURITY.md](SECURITY.md).

## Feuille de route

- ✅ Analyse et plan de rangement, corrections qui deviennent des règles
- ✅ Sauvegarde complète, quarantaine, annulation
- ✅ Mises à jour signées dans l'appli
- ✅ Lire chaque mail dans l'appli, sans danger
- ⏳ Restaurer depuis une sauvegarde
- ⏳ Gmail et autres boîtes (IMAP)
- ⏳ Tri continu des nouveaux mails

## Pour les développeurs

TriMail est écrit en **Rust** (cœur et appli) avec une interface **Tauri 2 + React + Tailwind**.

```
crates/trimail-core   le cœur : Microsoft Graph, cache SQLite, analyse, sauvegarde, file d'actions
crates/trimail-cli    une ligne de commande, simple client du cœur
apps/desktop          l'appli à double-cliquer (Tauri 2)
docs/adr              chaque décision d'architecture, expliquée
```

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cd apps/desktop && npm ci && npm run tauri dev
```

Pour faire tourner ta propre version, enregistre une application dans Microsoft Entra
([guide](docs/setup/enregistrement-entra.md)) et donne son identifiant dans la variable
`TRIMAIL_CLIENT_ID`. L'appli publiée intègre l'identifiant de l'application TriMail, qui n'est
pas un secret.

Chaque choix d'architecture a son ADR dans [`docs/adr/`](docs/adr/).

## Licence

TriMail est un logiciel propriétaire : © 2026 Thierry Vm, tous droits réservés.

- Vous pouvez installer et utiliser gratuitement, à titre personnel, l'appli officielle des
  [releases](https://github.com/thierryvm/TriMail/releases), et lire le code pour vérifier sa
  sécurité.
- Sans accord écrit de l'auteur, il est interdit de copier, modifier, redistribuer ou vendre le
  code, d'en faire un usage commercial, ou de reprendre le nom et le logo TriMail.

Texte complet : [LICENSE](LICENSE). Bibliothèques tierces et leurs licences :
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
