// Renders composition.html frame by frame (deterministic: every frame is render(t)).
// Usage: node render.mjs [--from N] [--at t1,t2,...]
//   frames land in ./frames/fNNNNN.jpg (or ./preview/*.png with --at).
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";

const here = path.dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const opt = (name) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : undefined; };
const from = Number(opt("--from") ?? 0);
const at = opt("--at")?.split(",").map(Number);
const fps = 30;
const chrome = process.env.CHROME ?? "/usr/bin/google-chrome";

// Tiny static server: the page fetches shots/meta.json, which file:// forbids.
const types = { ".html": "text/html", ".png": "image/png", ".json": "application/json", ".svg": "image/svg+xml" };
const server = http.createServer((req, res) => {
  const file = path.join(here, decodeURIComponent(new URL(req.url, "http://x").pathname));
  if (!file.startsWith(here) || !fs.existsSync(file)) { res.writeHead(404).end(); return; }
  res.writeHead(200, { "content-type": types[path.extname(file)] ?? "application/octet-stream" });
  fs.createReadStream(file).pipe(res);
}).listen(0);
const port = server.address().port;

const browser = await puppeteer.launch({ executablePath: chrome, args: ["--no-sandbox", "--font-render-hinting=none", "--force-color-profile=srgb"] });
const page = await browser.newPage();
await page.setViewport({ width: 1920, height: 1080, deviceScaleFactor: 1 });
page.on("pageerror", (e) => console.error("page error:", e.message));
await page.goto(`http://localhost:${port}/composition.html?render`, { waitUntil: "networkidle0" });
await page.evaluate(() => window.ready);
const duration = await page.evaluate(() => window.DURATION);

const outDir = path.join(here, at ? "preview" : "frames");
fs.mkdirSync(outDir, { recursive: true });
const frames = at ? at.map((t, i) => [i, t]) : Array.from({ length: Math.round(duration * fps) }, (_, i) => [i, i / fps]).slice(from);
for (const [i, t] of frames) {
  await page.evaluate((t) => window.render(t), t);
  const name = `f${String(i).padStart(5, "0")}`;
  await page.screenshot(at ? { path: `${outDir}/${name}.png` } : { path: `${outDir}/${name}.jpg`, type: "jpeg", quality: 94 });
  if (i % 150 === 0) console.error(`frame ${i} / ${frames.length + from}`);
}
await browser.close();
server.close();
