# Vidéo de présentation

`trimail-presentation.mp4` (46 s, 1920 × 1080, avec son) et `trimail-presentation.gif` (extrait muet de 14 s pour le README).

Tout ce qu'on voit est **inventé** : la boîte « Camille », les expéditeurs (Banque Lumen, Volta Énergie…)
et les adresses en `example`. Aucune vraie donnée n'entre dans la vidéo.

## Comment elle est faite

1. **Le vrai écran, sur une fausse boîte.** `apps/desktop/vite.demo.config.ts` lance l'interface de
   TriMail sans Tauri : les commandes Rust sont remplacées par `apps/desktop/demo/`, qui répond avec la
   boîte fictive. Ce mode n'existe que pour la démo ; l'appli livrée ne le contient pas.
2. **Les captures.** `capture.mjs` pilote cette interface (sauvegarde, analyse, cases cochées, menu
   « Corriger », quarantaine, rangement) et enregistre chaque état en 2x, avec la position des boutons
   que vise le curseur.
3. **Le montage.** `composition.html` est le film : titres, logo animé, caméra, curseur, effets.
   Chaque image est une fonction du temps (`render(t)`), ouvrable dans un navigateur pour la regarder.
4. **Le son.** `sound.py` compose la musique et les bruitages (clics, whoosh, pops, carillons), calés sur
   les temps de `composition.html`. Tout est synthétisé à partir d'ondes simples : c'est une création
   originale du projet, sans échantillon ni licence tierce.
5. **Le rendu.** `render.mjs` dessine les 1 380 images une par une, puis ffmpeg assemble le MP4 avec
   le son, et le GIF.

## La refaire (après un changement d'interface)

Il faut Node, Google Chrome, ffmpeg, Python avec numpy, et la police Inter installée.

```sh
cd apps/desktop && npx vite --config vite.demo.config.ts   # dans un terminal à part
cd docs/video && npm install
npm run capture && npm run render && npm run sound && npm run encode && npm run gif
```

Les dossiers `shots/`, `frames/`, `preview/` et `soundtrack.wav` sont temporaires et ne vont pas dans git.
