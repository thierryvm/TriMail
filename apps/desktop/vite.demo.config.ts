// Demo build: the real interface on a fictional mailbox, without Tauri.
// Used to record the presentation video (docs/video). Run: npx vite --config vite.demo.config.ts
import { defineConfig, mergeConfig } from "vite";
import { fileURLToPath } from "node:url";
import base from "./vite.config";

const here = (p: string) => fileURLToPath(new URL(p, import.meta.url));

export default mergeConfig(
  base,
  defineConfig({
    resolve: {
      alias: {
        "@tauri-apps/api/core": here("./demo/tauri-core.ts"),
        "@tauri-apps/api/event": here("./demo/tauri-event.ts"),
      },
    },
    plugins: [
      {
        name: "trimail-demo-greeting",
        transform(code, id) {
          // The real app greets its owner by name; the demo uses a fictional user.
          return id.endsWith("Home.tsx") ? code.replace("Bonjour Thierry", "Bonjour Camille") : null;
        },
      },
    ],
    server: { port: 5174 },
  }),
);
