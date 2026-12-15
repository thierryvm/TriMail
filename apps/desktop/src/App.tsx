import { useCallback, useEffect, useState } from "react";
import {
  api,
  errorText,
  n,
  type Account,
  type Applied,
  type BackupState,
  type Batch,
  type FolderOption,
  type Group,
  type PlanView,
  type Progress,
  type QuarantineRow,
  type Rule,
  type Target,
  type TreeRow,
  type UpdateInfo,
} from "./api";
import { Bar, Button, Icon, Logo } from "./ui";
import { Home } from "./screens/Home";
import { Mailbox } from "./screens/Mailbox";
import { BackupScreen } from "./screens/Backup";
import { SortScreen } from "./screens/Sort";
import { TrashScreen } from "./screens/Trash";
import { QuarantineScreen } from "./screens/Quarantine";
import { SettingsScreen } from "./screens/Settings";
import { SenderDrawer } from "./screens/SenderDrawer";

export type Page = "home" | "mailbox" | "backup" | "sort" | "trash" | "quarantine" | "settings";

const NAV: { page: Page; label: string; icon: string }[] = [
  { page: "home", label: "Accueil", icon: "home" },
  { page: "mailbox", label: "État de ma boîte", icon: "tree" },
  { page: "backup", label: "Sauvegarde", icon: "shield" },
  { page: "sort", label: "À ranger", icon: "sort" },
  { page: "trash", label: "À jeter", icon: "trash" },
  { page: "quarantine", label: "Quarantaine", icon: "box" },
  { page: "settings", label: "Paramètres", icon: "gear" },
];

type Busy = { title: string; note?: string };

export default function App() {
  const [accounts, setAccounts] = useState<Account[] | null>(null);
  const [account, setAccount] = useState<Account | null>(null);
  const [page, setPage] = useState<Page>("home");
  const [busy, setBusy] = useState<Busy | null>(null);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [plan, setPlan] = useState<PlanView | null>(null);
  const [tree, setTree] = useState<TreeRow[] | null>(null);
  const [folders, setFolders] = useState<FolderOption[]>([]);
  const [backup, setBackup] = useState<BackupState | null>(null);
  const [rules, setRules] = useState<Rule[]>([]);
  const [history, setHistory] = useState<Batch[]>([]);
  const [sortSel, setSortSel] = useState<Set<string>>(new Set());
  const [trashSel, setTrashSel] = useState<Set<string>>(new Set());
  const [lastResult, setLastResult] = useState<{ result: Applied; undone: boolean; quarantined?: boolean } | null>(null);
  const [quarantine, setQuarantine] = useState<QuarantineRow[] | null>(null);
  const [drawer, setDrawer] = useState<Group | null>(null);
  const [version, setVersion] = useState("");
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [checking, setChecking] = useState(false);

  const refreshBackup = useCallback(async (acc: Account | null) => {
    if (!acc) return;
    try {
      setBackup(await api.backupState(acc.id));
    } catch (e) {
      setError(errorText(e));
    }
  }, []);

  useEffect(() => {
    api
      .accounts()
      .then((list) => {
        setAccounts(list);
        const first = list[0] ?? null;
        setAccount(first);
        void refreshBackup(first);
      })
      .catch((e) => setError(errorText(e)));
    api.history().then(setHistory).catch(() => {});
    api.rules().then(setRules).catch(() => {});
    api.appVersion().then(setVersion).catch(() => {});
    api.checkUpdate().then(setUpdate).catch(() => {});
    const offA = api.onProgress(setProgress);
    const offU = api.onUpdateProgress((p) =>
      setProgress({ step: "Téléchargement de la nouvelle version", done: Math.round(p.done / 1024), total: p.total ? Math.round(p.total / 1024) : 0 }),
    );
    const offB = api.onBackupProgress((p) =>
      setProgress({ step: p.folder ? `Dossier « ${p.folder} »` : "Finalisation", done: p.done, total: p.total }),
    );
    return () => {
      offA.then((stop) => stop());
      offB.then((stop) => stop());
      offU.then((stop) => stop());
    };
  }, [refreshBackup]);

  /** Runs a long job behind the progress overlay. */
  const run = async <T,>(title: string, job: () => Promise<T>, note?: string): Promise<T | null> => {
    setError(null);
    setNotice(null);
    setProgress(null);
    setBusy({ title, note });
    try {
      return await job();
    } catch (e) {
      setError(errorText(e));
      return null;
    } finally {
      setBusy(null);
    }
  };

  const loadFolders = async (acc: Account) => {
    try {
      setFolders(await api.folders(acc.id));
    } catch {
      /* the menu falls back to categories */
    }
  };

  const showPlan = (view: PlanView) => {
    setPlan(view);
    // Nothing is ticked for Thierry; only ticks still valid are kept.
    const movable = new Set(view.groups.filter((g) => g.moves > 0).map((g) => g.address));
    const trashable = new Set(view.groups.filter((g) => g.cleanup > 0).map((g) => g.address));
    setSortSel((s) => new Set([...s].filter((a) => movable.has(a))));
    setTrashSel((s) => new Set([...s].filter((a) => trashable.has(a))));
  };

  const connect = async () => {
    const acc = await run("Connexion dans ton navigateur…", () => api.login(), "Termine la connexion dans la page Microsoft qui vient de s'ouvrir.");
    if (!acc) return;
    const list = await api.accounts();
    setAccounts(list);
    setAccount(acc);
    void refreshBackup(acc);
  };

  const loadTree = async () => {
    if (!account) return;
    const rows = await run("Lecture de tes dossiers…", () => api.mailbox(account.id));
    if (rows) {
      setTree(rows);
      void loadFolders(account);
    }
  };

  const doBackup = async () => {
    if (!account) return;
    const info = await run(
      "Sauvegarde de ta boîte…",
      () => api.backup(account.id),
      "Chaque mail est copié sur ton PC. Tu peux fermer TriMail : la prochaine fois, il reprend où il s'est arrêté.",
    );
    if (info) {
      setNotice(
        info.failed + info.incomplete_folders === 0
          ? `Sauvegarde terminée : ${n(info.in_backup)} mails à l'abri sur ton PC.`
          : `Sauvegarde faite : ${n(info.in_backup)} mails à l'abri. ${n(info.failed)} n'ont pas pu être copiés : TriMail n'y touchera pas. Relance la sauvegarde plus tard pour les rattraper.`,
      );
      await refreshBackup(account);
    }
  };

  const pickDir = async () => {
    try {
      const chosen = await api.pickBackupDir();
      if (chosen) await refreshBackup(account);
    } catch (e) {
      setError(errorText(e));
    }
  };

  // The last analysis comes back at launch (and after an update): no need
  // to read the whole mailbox again to see the plan.
  useEffect(() => {
    if (!account) return;
    let current = true;
    api
      .resume(account.id)
      .then((view) => {
        if (current && view) {
          showPlan(view);
          void loadFolders(account);
        }
      })
      .catch(() => {
        /* a fresh analysis will do */
      });
    return () => {
      current = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [account]);

  const analyse = async () => {
    if (!account) return;
    const view = await run(
      plan ? "Je cherche les nouveaux mails…" : "J'analyse toute ta boîte…",
      () => api.analyse(account.id),
      plan
        ? "Je ne relis que ce qui a changé depuis la dernière fois : ça va vite."
        : "Je lis chaque dossier et chaque sous-dossier. La première fois, ça peut prendre quelques minutes. Ensuite, TriMail ne relit que les nouveautés.",
    );
    if (view) {
      showPlan(view);
      void loadFolders(account);
      setPage("sort");
    }
  };

  const correct = async (group: Group, target: Target) => {
    if (!account) return;
    setError(null);
    try {
      setRules(await api.addRule({ sender: group.address, target }));
      showPlan(await api.replan(account.id));
      setNotice(`C'est noté pour ${group.name ?? group.address} : TriMail s'en souviendra.`);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const forget = async (sender: string) => {
    if (!account) return;
    try {
      setRules(await api.removeRule(sender));
      if (plan) showPlan(await api.replan(account.id));
    } catch (e) {
      setError(errorText(e));
    }
  };

  const apply = async (kind: "sort" | "trash") => {
    if (!account) return;
    const senders = kind === "sort" ? [...sortSel] : [];
    const trash = kind === "trash" ? [...trashSel] : [];
    const result = await run(kind === "sort" ? "Je range ta boîte…" : "Mise en quarantaine…", () =>
      api.apply(account.id, senders, trash),
    );
    if (!result) return;
    setHistory(await api.history());
    setLastResult({ result, undone: false, quarantined: kind === "trash" });
    if (kind === "sort") setSortSel(new Set());
    else {
      setTrashSel(new Set());
      setQuarantine(null);
    }
    try {
      showPlan(await api.replan(account.id));
    } catch {
      /* the plan is refreshed at the next analysis */
    }
    setPage("home");
  };

  const loadQuarantine = async () => {
    if (!account) return;
    const rows = await run("J'ouvre la quarantaine…", () => api.quarantine(account.id));
    if (rows) setQuarantine(rows);
  };

  useEffect(() => {
    if (page === "quarantine" && quarantine === null) void loadQuarantine();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [page]);

  const afterQuarantine = async (text: string) => {
    setHistory(await api.history());
    setNotice(text);
    if (account) {
      try {
        setQuarantine(await api.quarantine(account.id));
        if (plan) showPlan(await api.replan(account.id));
      } catch {
        /* refreshed at the next visit */
      }
    }
  };

  const release = async (ids: string[]) => {
    if (!account) return;
    const result = await run("Je remets ces mails à leur place…", () => api.release(account.id, ids));
    if (result) await afterQuarantine(`${n(result.moved)} mail${result.moved > 1 ? "s" : ""} remis à leur place.`);
  };

  const emptyQuarantine = async () => {
    if (!account) return;
    const result = await run("Je vide la quarantaine…", () => api.emptyQuarantine(account.id));
    if (result)
      await afterQuarantine(
        `Quarantaine vidée : ${n(result.moved)} mails sont dans les Éléments supprimés d'Outlook, et toujours dans ta sauvegarde.`,
      );
  };

  const undo = async (batch: Batch) => {
    if (!account) return;
    const result = await run("J'annule ce rangement…", () => api.undo(account.id, batch.at));
    if (!result) return;
    setHistory(await api.history());
    setLastResult({ result, undone: true });
    setQuarantine(null);
    setPage("home");
  };

  const checkNow = async () => {
    setChecking(true);
    try {
      const found = await api.checkUpdate();
      setUpdate(found);
      if (!found) setNotice(`Tu as la dernière version de TriMail (${version}).`);
    } finally {
      setChecking(false);
    }
  };

  const installUpdate = async () => {
    await run(
      `Mise à jour vers TriMail ${update?.version ?? ""}…`,
      () => api.installUpdate(),
      "TriMail vérifie la signature de la nouvelle version, l'installe, puis redémarre tout seul.",
    );
  };

  const exportReport = async () => {
    if (!account) return;
    try {
      const path = await api.exportReport(account.id);
      setNotice(`Rapport enregistré : ${path}. Il s'ouvre dans Excel.`);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const hasBackup = Boolean(backup?.last && backup.last.in_backup > 0);
  const counts: Partial<Record<Page, number>> = {
    sort: plan?.move_count,
    trash: plan?.cleanup_count,
    quarantine: quarantine?.length,
  };

  return (
    <div className="flex h-full">
      <nav className="flex w-60 shrink-0 flex-col border-r border-line bg-window px-3 py-4">
        <div className="flex items-center gap-2 px-2">
          <Logo />
          <span className="text-lg font-bold tracking-tight">
            Tri<span className="text-accent">Mail</span>
          </span>
        </div>
        {account && (
          <div className="mx-1 mt-4 flex items-center gap-2 rounded-xl bg-card px-3 py-2">
            <Icon name="mail" className="size-4 text-ink-2" />
            <span className="truncate text-sm">{account.label || "Compte Microsoft"}</span>
          </div>
        )}
        <ul className="mt-4 space-y-1">
          {NAV.map((item) => {
            const active = page === item.page;
            const count = counts[item.page];
            return (
              <li key={item.page}>
                <button
                  onClick={() => setPage(item.page)}
                  disabled={!account && item.page !== "home" && item.page !== "settings"}
                  aria-current={active ? "page" : undefined}
                  className={`flex min-h-10 w-full items-center gap-3 rounded-xl px-3 text-left text-sm transition disabled:opacity-40 ${
                    active ? "bg-selected font-semibold text-accent-text" : "text-ink hover:bg-field"
                  }`}
                >
                  <Icon name={item.icon} className="size-[18px]" />
                  <span className="flex-1">{item.label}</span>
                  {count !== undefined && count > 0 && (
                    <span className="tabular rounded-full bg-field px-2 text-xs text-ink-2">{n(count)}</span>
                  )}
                  {item.page === "backup" && account && (
                    <span
                      className={`size-2 rounded-full ${hasBackup ? "bg-mint" : "bg-amber-500"}`}
                      title={hasBackup ? "Sauvegarde faite" : "Pas encore de sauvegarde"}
                    />
                  )}
                </button>
              </li>
            );
          })}
        </ul>
        {update && (
          <div className="mx-1 mt-auto rounded-xl bg-accent-soft p-3 text-sm">
            <div className="font-semibold text-accent-text">TriMail {update.version} est disponible</div>
            <p className="mt-0.5 text-xs text-ink-2">Tu as la {update.current}.</p>
            <div className="mt-2">
              <Button small onClick={installUpdate}>Mettre à jour</Button>
            </div>
          </div>
        )}
        <p className={`${update ? "mt-3" : "mt-auto"} px-3 text-xs leading-relaxed text-ink-2`}>
          Rien ne bouge sans ton accord. TriMail ne supprime jamais rien lui-même ; Outlook peut vider ses Éléments supprimés, ta sauvegarde reste sur ton PC.
          {version && <span className="mt-1 block">Version {version}</span>}
        </p>
      </nav>

      <main className="relative min-w-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-6xl px-8 py-7">
          {error && (
            <Alert tone="danger" onClose={() => setError(null)}>
              <strong>Oups.</strong> {error}
            </Alert>
          )}
          {notice && (
            <Alert tone="mint" onClose={() => setNotice(null)}>
              {notice}
            </Alert>
          )}

          {page === "home" && (
            <Home
              accounts={accounts}
              account={account}
              backup={backup}
              plan={plan}
              lastResult={lastResult}
              lastBatch={history[history.length - 1]}
              onConnect={connect}
              onGo={setPage}
              onAnalyse={analyse}
              onUndo={undo}
            />
          )}
          {page === "mailbox" && <Mailbox tree={tree} onLoad={loadTree} />}
          {page === "backup" && (
            <BackupScreen
              backup={backup}
              onPick={pickDir}
              onBackup={doBackup}
              onOpen={() => account && api.openBackupDir(account.id).catch((e) => setError(errorText(e)))}
            />
          )}
          {page === "sort" && (
            <SortScreen
              plan={plan}
              hasBackup={hasBackup}
              selected={sortSel}
              setSelected={setSortSel}
              folders={folders}
              onAnalyse={analyse}
              onCorrect={correct}
              onOpen={setDrawer}
              onApply={() => apply("sort")}
              onExport={exportReport}
              onGoBackup={() => setPage("backup")}
            />
          )}
          {page === "trash" && (
            <TrashScreen
              plan={plan}
              hasBackup={hasBackup}
              selected={trashSel}
              setSelected={setTrashSel}
              onAnalyse={analyse}
              onOpen={setDrawer}
              onApply={() => apply("trash")}
              onGoBackup={() => setPage("backup")}
            />
          )}
          {page === "quarantine" && (
            <QuarantineScreen
              account={account}
              rows={quarantine}
              hasBackup={hasBackup}
              onLoad={loadQuarantine}
              onRelease={release}
              onEmpty={emptyQuarantine}
              onGoBackup={() => setPage("backup")}
            />
          )}
          {page === "settings" && (
            <SettingsScreen
              accounts={accounts ?? []}
              account={account}
              backup={backup}
              rules={rules}
              history={history}
              onConnect={connect}
              onPick={pickDir}
              onForget={forget}
              onUndo={undo}
              version={version}
              update={update}
              checking={checking}
              onCheck={checkNow}
              onInstall={installUpdate}
            />
          )}
        </div>
      </main>

      {drawer && account && (
        <SenderDrawer
          account={account}
          group={drawer}
          folders={folders}
          onCorrect={(t) => {
            void correct(drawer, t);
            setDrawer(null);
          }}
          onClose={() => setDrawer(null)}
        />
      )}

      {busy && (
        <div className="fixed inset-0 z-50 grid place-items-center bg-black/30 backdrop-blur-sm" role="dialog" aria-live="polite">
          <div className="w-[min(520px,90vw)] rounded-2xl bg-window p-6 shadow-xl ring-1 ring-line">
            <h2 className="text-lg font-semibold">{busy.title}</h2>
            {busy.note && <p className="mt-1 text-sm text-ink-2">{busy.note}</p>}
            <div className="mt-5">
              <Bar progress={progress} />
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

function Alert({ tone, onClose, children }: { tone: "danger" | "mint"; onClose: () => void; children: React.ReactNode }) {
  const look = tone === "danger" ? "border-danger/40 text-ink" : "border-mint/40 bg-mint-soft text-ink";
  return (
    <div role="alert" className={`mb-5 flex items-start gap-3 rounded-xl border bg-window px-4 py-3 text-sm ${look}`}>
      <div className="flex-1">{children}</div>
      <Button kind="ghost" small onClick={onClose} title="Fermer">
        <Icon name="close" className="size-4" />
      </Button>
    </div>
  );
}
