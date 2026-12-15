// Stand-in for @tauri-apps/api/core in the demo build. Answers every
// command with the fictional mailbox from ./data.ts.
import * as d from "./data";
import { emit } from "./tauri-event";

const speed = () => (window as unknown as { __demoSpeed?: number }).__demoSpeed ?? 1;
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms * speed()));
let lastMoved = 0;
let backedUp = new URLSearchParams(location.search).has("saved");

async function progress(channel: string, total: number, steps: number, label: (i: number) => string, ms: number) {
  for (let i = 0; i <= steps; i++) {
    const done = Math.round((total * i) / steps);
    emit(channel, channel === "progress" ? { step: label(i), done, total } : { folder: label(i), done, total });
    await wait(ms / steps);
  }
}

const FOLDERS = ["Boîte de réception", "À vérifier", "Banque / Lumen", "Factures", "Personnes / Famille", "Archives / 2024"];

export async function invoke<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const r = (v: unknown) => v as T;
  switch (cmd) {
    case "accounts": return r([{ provider: "microsoft", id: "demo", label: "Hotmail" }]);
    case "login": return r({ provider: "microsoft", id: "demo", label: "Hotmail" });
    case "history": return r(lastMoved ? [{ at: 1797271200, kind: "sort", moved: lastMoved, seqs: [1] }] : []);
    case "rules": return r([...d.state.rules.entries()].map(([sender, value]) => ({ sender, target: { kind: "folder", value } })));
    case "add_rule": {
      const rule = args.rule as { sender: string; target: { kind: string; value?: string } };
      const name = d.plan().groups.find((g) => g.address === rule.sender)?.name ?? rule.sender;
      d.state.rules.set(name, rule.target.value ?? "Personnes");
      return invoke("rules");
    }
    case "remove_rule": return invoke("rules");
    case "analyse":
      await progress("progress", 3667, 40, (i) => `Lecture de « ${FOLDERS[i % FOLDERS.length]} »`, 2600);
      return r(d.plan());
    case "replan": return r(d.plan());
    case "resume": return r(null);
    case "apply": {
      const senders = (args.senders as string[]) ?? [];
      const trash = (args.trash as string[]) ?? [];
      const before = d.plan().groups;
      const moved = before.filter((g) => senders.includes(g.address)).reduce((a, g) => a + g.moves, 0)
        + before.filter((g) => trash.includes(g.address)).reduce((a, g) => a + g.cleanup, 0);
      const created = [...new Set(before.filter((g) => senders.includes(g.address) && g.destination_is_new).map((g) => g.destination ?? ""))];
      await progress("progress", moved, 30, () => (trash.length ? "Mise en quarantaine" : "Déplacement des mails"), 1800);
      senders.forEach((a) => d.state.sorted.add(a));
      trash.forEach((a) => d.state.trashed.add(a));
      lastMoved = moved;
      return r({ moved, skipped: 0, created, waiting: 0, not_saved: 0 });
    }
    case "undo": return r({ moved: lastMoved, skipped: 0, created: [], waiting: 0, not_saved: 0 });
    case "folders": return r(d.FOLDERS);
    case "messages": return r(d.messages(String(args.group)));
    case "open_message": return r({ subject: "Votre extrait de compte de novembre", from: "info@lumen-banque.example", from_name: "Banque Lumen", to: ["camille@example.com"], received: "2026-12-12T09:30:00Z", body: "Bonjour Camille,\n\nVotre extrait de compte de novembre est disponible dans votre espace client.\n\nBanque Lumen (exemple fictif)" });
    case "read_mail": return r({
      subject: "Votre extrait de compte de novembre",
      from: "info@lumen-banque.example",
      from_name: "Banque Lumen",
      to: ["camille@example.com"],
      cc: [],
      received: "2026-12-12T09:30:00Z",
      html: '<table width="100%" cellpadding="0" style="font-family: Arial"><tr><td bgcolor="#0f3d5e" style="padding: 18px; color: #ffffff; font-size: 20px; font-weight: bold">Banque Lumen</td></tr><tr><td style="padding: 18px"><p>Bonjour Camille,</p><p>Votre <b>extrait de compte de novembre</b> est disponible dans votre espace client.</p><table cellpadding="6" style="border: 1px solid #dddddd; margin: 12px 0"><tr><td>Solde au 30/11</td><td align="right"><b>1 284,50 €</b></td></tr><tr><td>Opérations</td><td align="right">23</td></tr></table><p><a>Consulter mon extrait</a></p><img alt="(logo)"><p style="color: #777777; font-size: 12px">Banque Lumen (exemple fictif)</p></td></tr></table>',
      blocked: { images: 2, links: 1 },
      web_link: "https://outlook.live.com/owa/?ItemID=demo&viewmodel=ReadMessageItem",
      attachments: [{ name: "extrait-novembre.pdf", size: 184320 }],
    });
    case "open_in_outlook": return r(undefined);
    case "export_report": return r("D:\\Sauvegardes\\TriMail\\rapport.csv");
    case "mailbox": await wait(600); return r(d.TREE);
    case "backup_state": return r(d.backupState(backedUp));
    case "pick_backup_dir": return r({ backup_dir: "D:\\Sauvegardes\\TriMail" });
    case "backup":
      await progress("backup-progress", 3667, 50, (i) => FOLDERS[Math.floor(i / 9) % FOLDERS.length], 3000);
      backedUp = true;
      return r(d.backupState(true).last);
    case "open_backup_dir": return r(undefined);
    case "app_version": return r("0.3.0");
    case "check_update": return r(null);
    case "install_update": return r(undefined);
    default: throw `Commande de démo inconnue : ${cmd}`;
  }
}
