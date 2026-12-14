// Typed bridge to the Rust commands. The web view never handles a token.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Account = { provider: string; id: string; label: string };

export type Category =
  | "people"
  | "bank"
  | "bills"
  | "admin"
  | "orders"
  | "travel"
  | "social"
  | "notifications"
  | "newsletters"
  | "unsorted";

export const CATEGORY_LABELS: Record<Category, string> = {
  people: "Personnes",
  bank: "Banque & assurances",
  bills: "Factures & abonnements",
  admin: "Administration",
  orders: "Achats & livraisons",
  travel: "Voyages",
  social: "Réseaux sociaux",
  notifications: "Notifications",
  newsletters: "Newsletters & promos",
  unsorted: "Non classé",
};

export type Group = {
  address: string;
  name: string | null;
  category: Category;
  category_label: string;
  reason: string;
  from_rule: boolean;
  total: number;
  unread: number;
  last_received: string | null;
  destination: string | null;
  destination_is_new: boolean;
  moves: number;
};

export type PlanView = {
  analysed: number;
  folders: number;
  new_folders: string[];
  move_count: number;
  cleanup_count: number;
  by_category: { category: Category; label: string; count: number }[];
  groups: Group[];
};

export type Target =
  | { kind: "keep" }
  | { kind: "category"; value: Category }
  | { kind: "folder"; value: string };

export type Rule = { sender: string; target: Target };

export type Applied = {
  moved: number;
  skipped: number;
  created: string[];
  waiting: number;
};

export type Batch = { at: number; moved: number; seqs: number[] };

export type Progress = { step: string; done: number; total: number };

export const api = {
  accounts: () => invoke<Account[]>("accounts"),
  login: () => invoke<Account>("login"),
  analyse: (account: string) => invoke<PlanView>("analyse", { account }),
  replan: (account: string) => invoke<PlanView>("replan", { account }),
  apply: (account: string, senders: string[], cleanup: boolean) =>
    invoke<Applied>("apply", { account, senders, cleanup }),
  history: () => invoke<Batch[]>("history"),
  undo: (account: string, at: number) => invoke<Applied>("undo", { account, at }),
  rules: () => invoke<Rule[]>("rules"),
  addRule: (rule: Rule) => invoke<Rule[]>("add_rule", { rule }),
  removeRule: (sender: string) => invoke<Rule[]>("remove_rule", { sender }),
  onProgress: (cb: (p: Progress) => void): Promise<UnlistenFn> =>
    listen<Progress>("progress", (event) => cb(event.payload)),
};

export function errorText(err: unknown): string {
  return typeof err === "string" ? err : "Une erreur inattendue est survenue.";
}
