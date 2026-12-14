// Drives the demo build (fictional mailbox) through every step of the video
// and saves a 2x screenshot of each state plus the boxes the cursor aims at.
import puppeteer from "puppeteer-core";
import fs from "node:fs";

// Usage: node capture.mjs (with the demo build running: npx vite --config vite.demo.config.ts in apps/desktop)
const OUT = process.argv[2] ?? new URL("./shots", import.meta.url).pathname;
fs.mkdirSync(OUT, { recursive: true });
const b = await puppeteer.launch({ executablePath: "/usr/bin/google-chrome", args: ["--no-sandbox"] });
const p = await b.newPage();
await p.setViewport({ width: 1440, height: 900, deviceScaleFactor: 2 });
p.on("pageerror", (e) => console.log("err:", e.message));
const meta = {};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function find(text, sel = "button") {
  const h = await p.evaluateHandle((t, s) => [...document.querySelectorAll(s)].find((e) => e.textContent.trim().includes(t) && !e.disabled) ?? [...document.querySelectorAll(s)].find((e) => e.textContent.trim().includes(t)), text, sel);
  const el = h.asElement(); if (!el) throw new Error("not found: " + text);
  return el;
}
async function box(el) { const r = await el.boundingBox(); return [r.x + r.width / 2, r.y + r.height / 2, r.width, r.height, r.x, r.y]; }
async function shot(name, targets = {}) {
  await sleep(250);
  await p.screenshot({ path: `${OUT}/${name}.png` });
  meta[name] = {};
  for (const [k, el] of Object.entries(targets)) meta[name][k] = await box(el);
  console.log("shot", name);
}
async function click(el) { await el.click(); }

await p.goto("http://localhost:5174/", { waitUntil: "networkidle0" });
await p.evaluate(() => (window.__demoSpeed = 1));
// 1. Backup page, before.
await click(await find("Sauvegarde"));
const bb = await find("Sauvegarder");
await shot("backup-before", { go: bb });
await p.evaluate(() => (window.__demoSpeed = 6));
await click(bb);
await sleep(7000); await shot("backup-busy-40");
await sleep(9000); await shot("backup-busy-90");
await p.waitForFunction(() => !document.querySelector('[role="dialog"]'), { timeout: 60000 });
await shot("backup-done");
// 2. Home, ready to analyse.
await click(await find("Accueil"));
const an = await find("Analyser");
await shot("home-saved", { go: an });
await click(an);
await sleep(5000); await shot("analyse-busy-30");
await sleep(7000); await shot("analyse-busy-80");
await p.waitForFunction(() => !document.querySelector('[role="dialog"]'), { timeout: 60000 });
await p.evaluate(() => (window.__demoSpeed = 1));
// 3. Sort plan.
await sleep(300);
const rows = await p.$$("main li input[type=checkbox]");
const rowBoxes = {}; for (let i = 0; i < 6; i++) rowBoxes["cb" + i] = rows[i];
await shot("sort", rowBoxes);
let k = 0;
for (const i of [0, 1, 3]) { await rows[i].click(); await sleep(120); await shot("sort-c" + ++k, { apply: await find("Ranger ") }); }
// 4. Correct menu on "Colis Express".
const corr = await find("Corriger", "main li button");
const corrBtns = await p.$$("main li button");
let target = null;
for (const btn of corrBtns) { const lab = await btn.evaluate((e) => e.getAttribute("aria-label") || e.title || ""); if (lab.includes("Julie")) { target = btn; break; } }
target = target ?? corr;
// Bring the row near the top so the menu opens without scrolling the page.
await target.evaluate((e) => { const m = document.querySelector("main"); const r = e.getBoundingClientRect(); m.scrollBy(0, r.top - 330); });
await sleep(300);
await shot("sort-scrolled", { corr: target });
await click(target);
await sleep(300);
const opt = await find("Personnes / Amis", "button");
await shot("correct-menu", { opt });
await click(opt);
await sleep(600);
await shot("corrected");
// 5. Trash.
await click(await find("À jeter"));
await sleep(300);
const trows = await p.$$("main li input[type=checkbox]");
const tb = {}; for (let i = 0; i < 4; i++) tb["cb" + i] = trows[i];
await shot("trash", tb);
for (let i = 0; i < 4; i++) { await trows[i].click(); await sleep(100); await shot("trash-c" + (i + 1), { go: await find("quarantaine") }); }
// 6. Apply sort.
await click(await find("À ranger"));
await sleep(300);
await p.evaluate(() => document.querySelector("main").scrollTo(0, 0));
const all = await p.$('input[aria-label="Tout cocher"]');
await shot("sort-ready", { all });
await all.click();
await sleep(200);
const ab = await find("Ranger ");
await shot("sort-all", { apply: ab });
await p.evaluate(() => (window.__demoSpeed = 6));
await click(ab);
await sleep(6000); await shot("apply-busy-50");
await p.waitForFunction(() => !document.querySelector('[role="dialog"]'), { timeout: 60000 });
await shot("home-done");
// 7. Mailbox tree.
await click(await find("État de ma boîte"));
await sleep(300);
try { await click(await find("Lire")); } catch {}
await sleep(4500);
await shot("tree");
fs.writeFileSync(`${OUT}/meta.json`, JSON.stringify(meta, null, 1));
await b.close();
