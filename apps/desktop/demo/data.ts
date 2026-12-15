// Fictional mailbox used by the demo build (video, screenshots).
// Every sender, address and subject here is invented: no real data.
import type { Category, Group, PlanView, FolderOption, TreeRow, MessageRow, BackupState } from "../src/api";

type Seed = [name: string, domain: string, cat: Category, total: number, unread: number, dest: string | null, isNew: boolean, moves: number, cleanup: number, reason: string];

const SEEDS: Seed[] = [
  ["Banque Lumen", "lumen-banque.example", "bank", 64, 3, "Banque / Lumen", false, 21, 0, "expéditeur reconnu (banque)"],
  ["Volta Énergie", "volta-energie.example", "bills", 38, 2, "Factures / Énergie", false, 14, 0, "factures mensuelles"],
  ["Assurances Horizon", "horizon-assur.example", "insurance", 47, 1, "Assurances / Horizon", false, 9, 0, "tu en as déjà rangé 38 ici"],
  ["Mutuelle Azur", "mutuelle-azur.example", "health", 22, 2, "Santé & mutuelle", true, 22, 0, "remboursements de soins"],
  ["Commune de Belval", "belval.example", "admin", 12, 1, "Administration", true, 12, 0, "service public"],
  ["Colis Express", "colis-express.example", "orders", 91, 4, "Achats & livraisons", false, 37, 0, "suivis de livraison"],
  ["Rail Évasion", "rail-evasion.example", "travel", 18, 0, "Voyages", true, 18, 0, "billets et réservations"],
  ["Julie Martin", "example.com", "people", 132, 2, "Personnes / Famille", false, 6, 0, "correspondante régulière"],
  ["Atelier Nord", "atelier-nord.example", "orders", 17, 2, "Achats & livraisons", false, 9, 0, "commandes et garanties"],
  ["Le Petit Moka", "petitmoka.example", "newsletters", 143, 12, "Newsletters & promos", false, 41, 96, "newsletter (désinscription dans le mail)"],
  ["Ciné Lumière", "cinelumiere.example", "newsletters", 76, 5, "Newsletters & promos", false, 20, 48, "programme hebdomadaire"],
  ["Méga Soldes", "megasoldes.example", "newsletters", 212, 31, "Newsletters & promos", false, 0, 187, "promos de plus d'un an"],
  ["Flash Promo", "flashpromo.example", "newsletters", 98, 14, "Newsletters & promos", false, 0, 91, "promos de plus d'un an"],
  ["ClicReseau", "clicreseau.example", "social", 154, 9, "Réseaux sociaux", true, 54, 63, "notifications de réseau social"],
];

function group(s: Seed, fromRule = false): Group {
  const [name, domain, category, total, unread, destination, isNew, moves, cleanup, reason] = s;
  const address = name === "Julie Martin" ? "julie.martin@example.com" : `@${domain}`;
  return {
    address, name, addresses: [address], stay_note: null, cleanup, category,
    category_label: "", reason, from_rule: fromRule, total, unread,
    last_received: "2026-12-12T09:30:00Z", destination, destination_is_new: isNew, moves,
    moves_from: moves > 0 ? [["Boîte de réception", moves]] : [],
  };
}

const LABELS: Record<Category, string> = {
  people: "Personnes", bank: "Banque", insurance: "Assurances", health: "Santé & mutuelle", bills: "Factures",
  admin: "Administration", orders: "Achats & livraisons", travel: "Voyages", social: "Réseaux sociaux", games: "Jeux & loisirs",
  notifications: "Notifications", newsletters: "Newsletters & promos", unsorted: "Non classé",
};

export const state = { rules: new Map<string, string>(), sorted: new Set<string>(), trashed: new Set<string>() };

export function plan(): PlanView {
  const groups = SEEDS.map((s) => {
    const g = group(s, state.rules.has(s[0]));
    g.category_label = LABELS[g.category];
    const forced = state.rules.get(s[0]);
    if (forced) { g.destination = forced; g.destination_is_new = false; g.moves = g.total - g.cleanup; g.reason = "ta règle"; }
    if (state.sorted.has(g.address)) g.moves = 0;
    if (state.trashed.has(g.address)) g.cleanup = 0;
    return g;
  });
  const by = new Map<Category, number>();
  for (const g of groups) by.set(g.category, (by.get(g.category) ?? 0) + g.moves);
  return {
    analysed: 3667, folders: 42, new_folders: ["Santé & mutuelle", "Administration", "Voyages", "Réseaux sociaux"],
    move_count: groups.reduce((a, g) => a + g.moves, 0),
    cleanup_count: groups.reduce((a, g) => a + g.cleanup, 0),
    by_category: [...by.entries()].filter(([, c]) => c > 0).map(([category, count]) => ({ category, label: LABELS[category], count })),
    groups,
    read_at: 1797271200,
    new_mails: 12,
  };
}

export const FOLDERS: FolderOption[] = [
  ["Banque / Lumen", 412], ["Factures / Énergie", 96], ["Factures / Téléphone", 54], ["Assurances / Horizon", 138],
  ["Achats & livraisons", 220], ["Personnes / Famille", 640], ["Personnes / Amis", 311], ["Travail / Projets", 87],
  ["Voyages / Été 2026", 23], ["Newsletters & promos", 402], ["Archives / 2024", 1290],
].map(([path, total]) => ({ path: path as string, name: (path as string).split(" / ").pop() ?? "", total: total as number }));

export const TREE: TreeRow[] = [
  ["Boîte de réception", 0, 1288, 87, "inbox"], ["À vérifier", 0, 214, 12, null], ["Banque", 0, 0, 0, null], ["Lumen", 1, 412, 3, null],
  ["Factures", 0, 0, 0, null], ["Énergie", 1, 96, 0, null], ["Téléphone", 1, 54, 1, null], ["Assurances", 0, 0, 0, null],
  ["Horizon", 1, 138, 0, null], ["Personnes", 0, 0, 0, null], ["Famille", 1, 640, 4, null], ["Amis", 1, 311, 2, null],
  ["Newsletters & promos", 0, 402, 66, null], ["Archives", 0, 0, 0, null], ["2024", 1, 1290, 0, null],
  ["Éléments envoyés", 0, 905, 0, "sentitems"], ["Courrier indésirable", 0, 37, 37, "junkemail"],
].map(([name, depth, total, unread, wk], i) => ({ id: `f${i}`, name: name as string, path: name as string, depth: depth as number, total: total as number, unread: unread as number, well_known: wk as string | null }));

const SUBJECTS: Record<string, string[]> = {
  "Banque Lumen": ["Votre extrait de compte de novembre", "Nouvelle connexion à votre espace client", "Votre carte arrive bientôt"],
  "Le Petit Moka": ["☕ -20 % sur les grains du mois", "Notre nouvelle torréfaction est là", "Dernier jour : livraison offerte"],
};

export function messages(group: string): MessageRow[] {
  const g = SEEDS.find((s) => group.includes(s[1]) || s[0] === group);
  const name = g?.[0] ?? "Banque Lumen";
  const list = SUBJECTS[name] ?? [`${name} : votre récapitulatif`, `${name} : confirmation`, `${name} : information importante`];
  return Array.from({ length: 8 }, (_, i) => ({
    id: `${name}-${i}`, subject: list[i % list.length], received: new Date(Date.UTC(2026, 11, 12 - i * 9)).toISOString(),
    folder: i % 3 === 0 ? "À vérifier" : "Boîte de réception", is_read: i > 1, flagged: false,
    planned: g && g[8] > 0 && i > 2 ? "À jeter (quarantaine)" : `→ ${g?.[5] ?? "Banque / Lumen"}`,
  }));
}

export function backupState(done: boolean): BackupState {
  return {
    settings: { backup_dir: "D:\\Sauvegardes\\TriMail" },
    location: "D:\\Sauvegardes\\TriMail\\Hotmail",
    last: done ? { account: "demo", at: 1797267600, root: "D:\\Sauvegardes\\TriMail\\Hotmail", saved: 3667, failed: 0, incomplete_folders: 0, in_backup: 3667 } : null,
  };
}
