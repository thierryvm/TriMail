// Typed bridge to the Rust commands. The web view never handles a token.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Account = { provider: string; id: string; label: string };

export type Category =
  | "people"
  | "bank"
  | "insurance"
  | "health"
  | "bills"
  | "admin"
  | "orders"
  | "travel"
  | "social"
  | "games"
  | "notifications"
  | "newsletters"
  | "unsorted";

export const CATEGORY_LABELS: Record<Category, string> = {
  people: "Personnes",
  bank: "Banque",
  insurance: "Assurances",
  health: "Santé & mutuelle",
  bills: "Factures",
  admin: "Administration",
  orders: "Achats & livraisons",
  travel: "Voyages",
  social: "Réseaux sociaux",
  games: "Jeux & loisirs",
  notifications: "Notifications",
  newsletters: "Newsletters & promos",
  unsorted: "Non classé",
};

export type Group = {
  address: string;
  name: string | null;
  addresses: string[];
  stay_note: string | null;
  cleanup: number;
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
  moves_from: [string, number][];
};

export type QuarantineRow = {
  id: string;
  from: string;
  from_name: string | null;
  subject: string;
  received: string;
  came_from: string;
};

export type PlanView = {
  analysed: number;
  folders: number;
  new_folders: string[];
  move_count: number;
  cleanup_count: number;
  by_category: { category: Category; label: string; count: number }[];
  groups: Group[];
  /** When the mailbox was last read (Unix seconds). */
  read_at: number | null;
  /** Mail that arrived since the reading before it. */
  new_mails: number | null;
};

export type Target =
  | { kind: "keep" }
  | { kind: "trash" }
  | { kind: "category"; value: Category }
  | { kind: "folder"; value: string };

export type Rule = { sender: string; target: Target };

export type Applied = {
  moved: number;
  skipped: number;
  created: string[];
  waiting: number;
  not_saved: number;
};

export type Batch = { at: number; kind?: string; moved: number; seqs: number[] };

export type Progress = { step: string; done: number; total: number };
export type BackupProgress = { folder: string; done: number; total: number };

export type FolderOption = { path: string; name: string; total: number };

export type TreeRow = {
  id: string;
  name: string;
  path: string;
  depth: number;
  total: number;
  unread: number;
  well_known: string | null;
};

export type MessageRow = {
  id: string;
  subject: string;
  received: string;
  folder: string;
  is_read: boolean;
  flagged: boolean;
  planned: string | null;
};

export type MessageText = {
  subject: string;
  from: string;
  from_name: string;
  to: string[];
  received: string;
  body: string;
};

export type MailView = {
  subject: string;
  from: string;
  from_name: string;
  to: string[];
  cc: string[];
  received: string;
  html: string;
  blocked: { images: number; links: number };
  web_link: string | null;
  attachments: { name: string; size: number }[];
};

export type BackupInfo = {
  account: string;
  at: number;
  root: string;
  saved: number;
  failed: number;
  incomplete_folders: number;
  in_backup: number;
};

export type BackupState = {
  settings: { backup_dir: string | null };
  location: string | null;
  last: BackupInfo | null;
};

export type UpdateInfo = { version: string; current: string; notes: string | null };
export type UpdateProgress = { done: number; total: number | null };

export const api = {
  accounts: () => invoke<Account[]>("accounts"),
  login: () => invoke<Account>("login"),
  analyse: (account: string) => invoke<PlanView>("analyse", { account }),
  replan: (account: string) => invoke<PlanView>("replan", { account }),
  /** The last analysis, rebuilt offline at launch; null before the first. */
  resume: (account: string) => invoke<PlanView | null>("resume", { account }),
  apply: (account: string, senders: string[], trash: string[]) =>
    invoke<Applied>("apply", { account, senders, trash }),
  folders: (account: string) => invoke<FolderOption[]>("folders", { account }),
  messages: (account: string, group: string) => invoke<MessageRow[]>("messages", { account, group }),
  openMessage: (account: string, id: string) => invoke<MessageText>("open_message", { account, id }),
  readMail: (account: string, id: string) => invoke<MailView>("read_mail", { account, id }),
  openInOutlook: (url: string) => invoke<void>("open_in_outlook", { url }),
  exportReport: (account: string) => invoke<string>("export_report", { account }),
  history: () => invoke<Batch[]>("history"),
  undo: (account: string, at: number) => invoke<Applied>("undo", { account, at }),
  rules: () => invoke<Rule[]>("rules"),
  addRule: (rule: Rule) => invoke<Rule[]>("add_rule", { rule }),
  removeRule: (sender: string) => invoke<Rule[]>("remove_rule", { sender }),
  mailbox: (account: string) => invoke<TreeRow[]>("mailbox", { account }),
  backupState: (account: string) => invoke<BackupState>("backup_state", { account }),
  pickBackupDir: () => invoke<{ backup_dir: string | null } | null>("pick_backup_dir"),
  backup: (account: string) => invoke<BackupInfo>("backup", { account }),
  openBackupDir: (account: string) => invoke<void>("open_backup_dir", { account }),
  quarantine: (account: string) => invoke<QuarantineRow[]>("quarantine", { account }),
  release: (account: string, ids: string[]) => invoke<Applied>("release", { account, ids }),
  emptyQuarantine: (account: string) => invoke<Applied>("empty_quarantine", { account }),
  appVersion: () => invoke<string>("app_version"),
  checkUpdate: () => invoke<UpdateInfo | null>("check_update"),
  installUpdate: () => invoke<void>("install_update"),
  onUpdateProgress: (cb: (p: UpdateProgress) => void): Promise<UnlistenFn> =>
    listen<UpdateProgress>("update-progress", (event) => cb(event.payload)),
  onProgress: (cb: (p: Progress) => void): Promise<UnlistenFn> =>
    listen<Progress>("progress", (event) => cb(event.payload)),
  onBackupProgress: (cb: (p: BackupProgress) => void): Promise<UnlistenFn> =>
    listen<BackupProgress>("backup-progress", (event) => cb(event.payload)),
};

export function errorText(err: unknown): string {
  return typeof err === "string" ? err : "Une erreur inattendue est survenue.";
}

const nf = new Intl.NumberFormat("fr-BE");
export const n = (value: number) => nf.format(value);

export function when(unixSeconds: number): string {
  return new Date(unixSeconds * 1000).toLocaleString("fr-BE", {
    dateStyle: "long",
    timeStyle: "short",
  });
}

export function dateTime(iso: string | null | undefined): string {
  if (!iso) return "";
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleString("fr-BE", { dateStyle: "full", timeStyle: "short" });
}

export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} o`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} Ko`;
  return `${(bytes / 1024 / 1024).toFixed(1).replace(".", ",")} Mo`;
}

export function day(iso: string | null | undefined): string {
  if (!iso) return "";
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleDateString("fr-BE", { dateStyle: "medium" });
}
