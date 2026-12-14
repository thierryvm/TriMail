import { useCallback, useEffect, useMemo, useState } from "react";
import {
  api,
  CATEGORY_LABELS,
  errorText,
  type Account,
  type Applied,
  type Batch,
  type Category,
  type Group,
  type PlanView,
  type Progress,
  type Rule,
  type Target,
} from "./api";

const nf = new Intl.NumberFormat("fr-BE");
const n = (value: number) => nf.format(value);

type Screen =
  | { kind: "start" }
  | { kind: "working"; title: string }
  | { kind: "plan" }
  | { kind: "done"; result: Applied; undone: boolean };

export default function App() {
  const [accounts, setAccounts] = useState<Account[] | null>(null);
  const [account, setAccount] = useState<Account | null>(null);
  const [screen, setScreen] = useState<Screen>({ kind: "start" });
  const [progress, setProgress] = useState<Progress | null>(null);
  const [plan, setPlan] = useState<PlanView | null>(null);
  const [kept, setKept] = useState<Set<string>>(new Set());
  const [cleanup, setCleanup] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [history, setHistory] = useState<Batch[]>([]);
  const [rules, setRules] = useState<Rule[]>([]);
  const [panel, setPanel] = useState<"none" | "rules" | "history">("none");

  useEffect(() => {
    api
      .accounts()
      .then((list) => {
        setAccounts(list);
        setAccount(list[0] ?? null);
      })
      .catch((e) => setError(errorText(e)));
    api.history().then(setHistory).catch(() => {});
    api.rules().then(setRules).catch(() => {});
    const off = api.onProgress(setProgress);
    return () => {
      off.then((stop) => stop());
    };
  }, []);

  const showPlan = useCallback((view: PlanView, keepSelection?: Set<string>) => {
    setPlan(view);
    const movable = view.groups.filter((g) => g.moves > 0).map((g) => g.address);
    if (keepSelection) {
      setKept(new Set(movable.filter((a) => keepSelection.has(a) || !keepSelection.size)));
    } else {
      setKept(new Set(movable));
    }
    setScreen({ kind: "plan" });
  }, []);

  const connect = async () => {
    setError(null);
    setScreen({ kind: "working", title: "Connexion dans ton navigateur…" });
    try {
      const acc = await api.login();
      const list = await api.accounts();
      setAccounts(list);
      setAccount(acc);
      setScreen({ kind: "start" });
    } catch (e) {
      setError(errorText(e));
      setScreen({ kind: "start" });
    }
  };

  const analyse = async () => {
    if (!account) return;
    setError(null);
    setProgress(null);
    setScreen({ kind: "working", title: "J'analyse ta boîte…" });
    try {
      showPlan(await api.analyse(account.id));
    } catch (e) {
      setError(errorText(e));
      setScreen({ kind: "start" });
    }
  };

  const correct = async (group: Group, target: Target) => {
    if (!account) return;
    setError(null);
    try {
      setRules(await api.addRule({ sender: group.address, target }));
      showPlan(await api.replan(account.id), kept);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const forget = async (sender: string) => {
    if (!account) return;
    try {
      setRules(await api.removeRule(sender));
      if (plan) showPlan(await api.replan(account.id), kept);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const apply = async () => {
    if (!account) return;
    setError(null);
    setProgress(null);
    setScreen({ kind: "working", title: "Je range ta boîte…" });
    try {
      const result = await api.apply(account.id, [...kept], cleanup);
      setHistory(await api.history());
      setScreen({ kind: "done", result, undone: false });
    } catch (e) {
      setError(errorText(e));
      setScreen({ kind: "plan" });
    }
  };

  const undo = async (batch: Batch) => {
    if (!account) return;
    setError(null);
    setScreen({ kind: "working", title: "J'annule ce rangement…" });
    try {
      const result = await api.undo(account.id, batch.at);
      setHistory(await api.history());
      setScreen({ kind: "done", result, undone: true });
    } catch (e) {
      setError(errorText(e));
      setScreen({ kind: "start" });
    }
  };

  return (
    <div className="flex h-full flex-col">
      <header className="flex items-center gap-3 border-b border-line bg-window px-6 py-3">
        <Logo />
        <span className="text-lg font-bold tracking-tight">
          Tri<span className="text-accent">Mail</span>
        </span>
        <span className="ml-2 text-sm text-ink-2">{account ? account.label : ""}</span>
        <div className="ml-auto flex gap-2">
          <HeaderButton active={panel === "rules"} onClick={() => setPanel(panel === "rules" ? "none" : "rules")}>
            Mes règles ({rules.length})
          </HeaderButton>
          <HeaderButton
            active={panel === "history"}
            onClick={() => setPanel(panel === "history" ? "none" : "history")}
          >
            Historique ({history.length})
          </HeaderButton>
        </div>
      </header>

      {error && (
        <div role="alert" className="mx-6 mt-4 rounded-xl border border-danger/40 bg-window px-4 py-3 text-sm">
          <strong className="text-danger">Oups.</strong> {error}
        </div>
      )}

      <div className="flex min-h-0 flex-1">
        <main className="min-w-0 flex-1 overflow-y-auto px-6 py-6">
          {screen.kind === "start" && (
            <Start accounts={accounts} account={account} onConnect={connect} onAnalyse={analyse} />
          )}
          {screen.kind === "working" && <Working title={screen.title} progress={progress} />}
          {screen.kind === "plan" && plan && (
            <PlanScreen
              plan={plan}
              kept={kept}
              setKept={setKept}
              cleanup={cleanup}
              setCleanup={setCleanup}
              onCorrect={correct}
              onApply={apply}
              onRestart={analyse}
            />
          )}
          {screen.kind === "done" && (
            <Done
              result={screen.result}
              undone={screen.undone}
              last={history[history.length - 1]}
              onUndo={undo}
              onAgain={analyse}
            />
          )}
        </main>
        {panel === "rules" && <RulesPanel rules={rules} onRemove={forget} />}
        {panel === "history" && <HistoryPanel history={history} onUndo={undo} />}
      </div>
    </div>
  );
}

function Logo() {
  return (
    <svg width="28" height="28" viewBox="0 0 48 48" aria-hidden="true">
      <rect width="48" height="48" rx="11" fill="var(--accent)" />
      <path d="M11 16h26v18H11z" fill="none" stroke="#fff" strokeWidth="3" strokeLinejoin="round" />
      <path d="M11 16l13 9 13-9" fill="none" stroke="#fff" strokeWidth="3" strokeLinejoin="round" />
    </svg>
  );
}

function HeaderButton(props: { active: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      onClick={props.onClick}
      className={`min-h-9 rounded-lg px-3 text-sm ${props.active ? "bg-selected text-accent-text" : "text-ink-2 hover:bg-field"}`}
    >
      {props.children}
    </button>
  );
}

function Primary(props: { onClick: () => void; children: React.ReactNode; disabled?: boolean }) {
  return (
    <button
      onClick={props.onClick}
      disabled={props.disabled}
      className="min-h-11 rounded-xl bg-accent px-5 font-semibold text-white shadow-sm hover:brightness-110 disabled:opacity-40"
    >
      {props.children}
    </button>
  );
}

function Start(props: {
  accounts: Account[] | null;
  account: Account | null;
  onConnect: () => void;
  onAnalyse: () => void;
}) {
  if (props.accounts === null) return <p className="text-ink-2">Chargement…</p>;
  return (
    <div className="mx-auto max-w-xl pt-16 text-center">
      <h1 className="text-3xl font-bold tracking-tight">
        {props.account ? "Prêt à ranger ta boîte ?" : "Bienvenue dans TriMail"}
      </h1>
      <p className="mt-3 text-ink-2">
        {props.account
          ? "Je lis toute ta boîte, je te propose un rangement complet, et rien ne bouge tant que tu n'as pas dit oui. Tout reste annulable."
          : "Connecte ta boîte Hotmail. Ton mot de passe reste chez Microsoft : TriMail ne le voit jamais."}
      </p>
      <div className="mt-8">
        {props.account ? (
          <Primary onClick={props.onAnalyse}>Analyser ma boîte</Primary>
        ) : (
          <Primary onClick={props.onConnect}>Connecter ma boîte Hotmail</Primary>
        )}
      </div>
      {props.account && (
        <button onClick={props.onConnect} className="mt-4 text-sm text-ink-2 underline">
          Connecter un autre compte Microsoft
        </button>
      )}
    </div>
  );
}

function Working({ title, progress }: { title: string; progress: Progress | null }) {
  const pct = progress && progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : null;
  return (
    <div className="mx-auto max-w-xl pt-24 text-center" aria-live="polite">
      <h2 className="text-2xl font-semibold">{title}</h2>
      <p className="mt-2 text-sm text-ink-2">{progress?.step ?? "Ça démarre…"}</p>
      <div className="mt-6 h-2 overflow-hidden rounded-full bg-field">
        <div
          className={`h-full rounded-full bg-accent transition-all ${pct === null ? "w-1/3 animate-pulse" : ""}`}
          style={pct === null ? undefined : { width: `${pct}%` }}
        />
      </div>
      {pct !== null && progress && (
        <p className="tabular mt-2 text-xs text-ink-2">
          {n(progress.done)} / {n(progress.total)}
        </p>
      )}
      <p className="mt-6 text-xs text-ink-2">
        Tu peux fermer TriMail à tout moment : la prochaine fois, il reprendra où il s'est arrêté.
      </p>
    </div>
  );
}

const CORRECTIONS: { label: string; target: Target }[] = [
  { label: "Garder dans la boîte de réception", target: { kind: "keep" } },
  ...(
    ["bank", "bills", "admin", "orders", "travel", "social", "notifications", "newsletters"] as Category[]
  ).map((c) => ({ label: CATEGORY_LABELS[c], target: { kind: "category", value: c } as Target })),
];

function PlanScreen(props: {
  plan: PlanView;
  kept: Set<string>;
  setKept: (s: Set<string>) => void;
  cleanup: boolean;
  setCleanup: (v: boolean) => void;
  onCorrect: (g: Group, t: Target) => void;
  onApply: () => void;
  onRestart: () => void;
}) {
  const { plan, kept } = props;
  const [filter, setFilter] = useState<Category | "all">("all");
  const [query, setQuery] = useState("");
  const selectedMoves = useMemo(
    () => plan.groups.filter((g) => kept.has(g.address)).reduce((sum, g) => sum + g.moves, 0),
    [plan, kept],
  );
  const shown = plan.groups.filter(
    (g) =>
      (filter === "all" || g.category === filter) &&
      (query === "" || `${g.address} ${g.name ?? ""}`.toLowerCase().includes(query.toLowerCase())),
  );
  const toggle = (address: string) => {
    const next = new Set(kept);
    if (next.has(address)) next.delete(address);
    else next.add(address);
    props.setKept(next);
  };

  return (
    <div className="mx-auto max-w-5xl pb-28">
      <section className="rounded-2xl bg-window p-6 shadow-sm ring-1 ring-line">
        <h1 className="text-2xl font-bold tracking-tight">Mon plan de rangement</h1>
        <p className="mt-2 text-ink-2">
          J'ai lu <b className="tabular text-ink">{n(plan.analysed)}</b> mails dans{" "}
          <b className="tabular text-ink">{n(plan.folders)}</b> dossiers. Je te propose de ranger{" "}
          <b className="tabular text-ink">{n(plan.move_count)}</b> mails
          {plan.new_folders.length > 0 && (
            <>
              {" "}
              et de créer {plan.new_folders.length} dossier{plan.new_folders.length > 1 ? "s" : ""} :{" "}
              <span className="text-ink">{plan.new_folders.join(", ")}</span>
            </>
          )}
          . Les gens à qui tu écris restent dans ta boîte de réception, et les mails marqués d'un
          drapeau ne bougent pas.
        </p>
        <div className="mt-4 flex flex-wrap gap-2">
          <Chip active={filter === "all"} onClick={() => setFilter("all")}>
            Tout ({plan.groups.length} expéditeurs)
          </Chip>
          {plan.by_category.map((c) => (
            <Chip key={c.category} active={filter === c.category} onClick={() => setFilter(c.category)}>
              {c.label} <span className="tabular opacity-70">{n(c.count)}</span>
            </Chip>
          ))}
        </div>
      </section>

      <div className="mt-6 flex items-center gap-3">
        <h2 className="text-lg font-semibold">Qui m'écrit</h2>
        <input
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Chercher un expéditeur"
          className="ml-auto min-h-9 w-64 rounded-lg bg-field px-3 text-sm outline-none"
        />
      </div>

      <ul className="mt-3 divide-y divide-line overflow-hidden rounded-2xl bg-window ring-1 ring-line">
        {shown.slice(0, 500).map((g) => (
          <li key={g.address} className="flex items-center gap-4 px-4 py-3">
            <input
              type="checkbox"
              aria-label={`Ranger les mails de ${g.address}`}
              className="size-5 accent-[var(--accent)]"
              checked={kept.has(g.address)}
              disabled={g.moves === 0}
              onChange={() => toggle(g.address)}
            />
            <div className="min-w-0 flex-1">
              <div className="truncate font-medium">{g.name ?? g.address}</div>
              <div className="truncate text-xs text-ink-2">
                {g.name ? `${g.address} · ` : ""}
                {g.reason}
              </div>
            </div>
            <div className="tabular w-20 text-right text-sm">
              {n(g.total)} <span className="text-ink-2">mail{g.total > 1 ? "s" : ""}</span>
            </div>
            <div className="w-64 text-sm">
              {g.destination && g.moves > 0 ? (
                <span className="inline-block rounded-md bg-mint-soft px-2 py-1 leading-snug text-mint-text">
                  → {g.destination}
                  {g.destination_is_new ? " (nouveau)" : ""} · {n(g.moves)}
                </span>
              ) : (
                <span className="text-ink-2">{g.category === "people" ? "Reste dans la réception" : "Ne bouge pas"}</span>
              )}
            </div>
            <select
              aria-label={`Corriger le classement de ${g.address}`}
              className="min-h-9 w-40 rounded-lg bg-field px-2 text-sm"
              value=""
              onChange={(e) => {
                const choice = CORRECTIONS[Number(e.target.value)];
                if (choice) props.onCorrect(g, choice.target);
              }}
            >
              <option value="" disabled>
                Corriger…
              </option>
              {CORRECTIONS.map((c, i) => (
                <option key={c.label} value={i}>
                  {c.label}
                </option>
              ))}
            </select>
          </li>
        ))}
        {shown.length === 0 && <li className="px-4 py-6 text-center text-ink-2">Aucun expéditeur ici.</li>}
      </ul>
      {shown.length > 500 && (
        <p className="mt-2 text-center text-xs text-ink-2">
          Les 500 plus gros expéditeurs sont affichés ; cherche un nom pour voir les autres.
        </p>
      )}

      <div className="fixed inset-x-0 bottom-0 border-t border-line bg-window/90 px-6 py-4 backdrop-blur">
        <div className="mx-auto flex max-w-5xl items-center gap-4">
          {plan.cleanup_count > 0 && (
            <label className="flex items-center gap-2 text-sm">
              <input
                type="checkbox"
                className="size-4"
                checked={props.cleanup}
                onChange={(e) => props.setCleanup(e.target.checked)}
              />
              Mettre aussi à la corbeille {n(plan.cleanup_count)} promos de plus d'un an
            </label>
          )}
          <button onClick={props.onRestart} className="ml-auto text-sm text-ink-2 underline">
            Relire la boîte
          </button>
          <Primary onClick={props.onApply} disabled={selectedMoves === 0 && !props.cleanup}>
            Ranger {n(selectedMoves + (props.cleanup ? plan.cleanup_count : 0))} mails
          </Primary>
        </div>
      </div>
    </div>
  );
}

function Chip(props: { active: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      onClick={props.onClick}
      className={`min-h-8 rounded-full px-3 text-sm ${props.active ? "bg-accent text-white" : "bg-field text-ink hover:bg-selected"}`}
    >
      {props.children}
    </button>
  );
}

function Done(props: {
  result: Applied;
  undone: boolean;
  last: Batch | undefined;
  onUndo: (b: Batch) => void;
  onAgain: () => void;
}) {
  const { result } = props;
  return (
    <div className="mx-auto max-w-xl pt-20 text-center">
      <h1 className="text-3xl font-bold tracking-tight">
        {props.undone ? "Rangement annulé" : "C'est rangé !"}
      </h1>
      <p className="mt-3 text-ink-2">
        <b className="tabular text-ink">{n(result.moved)}</b> mails{" "}
        {props.undone ? "remis à leur place" : "déplacés dans Outlook"}.
        {result.created.length > 0 && <> Dossiers créés : {result.created.join(", ")}.</>}
        {result.skipped > 0 && <> {n(result.skipped)} avaient déjà bougé ailleurs et ont été laissés tels quels.</>}
        {result.waiting > 0 && (
          <> {n(result.waiting)} attendent qu'Outlook réponde : ils partiront au prochain rangement.</>
        )}
      </p>
      <div className="mt-8 flex justify-center gap-3">
        {!props.undone && props.last && (
          <button
            onClick={() => props.last && props.onUndo(props.last)}
            className="min-h-11 rounded-xl bg-field px-5 font-semibold hover:bg-selected"
          >
            Annuler ce rangement
          </button>
        )}
        <Primary onClick={props.onAgain}>Analyser à nouveau</Primary>
      </div>
    </div>
  );
}

function describe(target: Target): string {
  if (target.kind === "keep") return "Garder dans la réception";
  if (target.kind === "category") return CATEGORY_LABELS[target.value];
  return `Dossier « ${target.value} »`;
}

function RulesPanel({ rules, onRemove }: { rules: Rule[]; onRemove: (sender: string) => void }) {
  return (
    <aside className="w-80 shrink-0 overflow-y-auto border-l border-line bg-window p-4">
      <h2 className="font-semibold">Mes règles</h2>
      <p className="mt-1 text-xs text-ink-2">
        Chaque correction devient une règle. Elle passe avant mes suppositions, à chaque analyse.
      </p>
      <ul className="mt-3 space-y-2">
        {rules.map((r) => (
          <li key={r.sender} className="rounded-lg bg-card p-3 text-sm">
            <div className="truncate font-medium">{r.sender}</div>
            <div className="text-xs text-ink-2">{describe(r.target)}</div>
            <button onClick={() => onRemove(r.sender)} className="mt-1 text-xs text-accent-text underline">
              Oublier cette règle
            </button>
          </li>
        ))}
        {rules.length === 0 && <li className="text-sm text-ink-2">Aucune règle pour l'instant.</li>}
      </ul>
    </aside>
  );
}

function HistoryPanel({ history, onUndo }: { history: Batch[]; onUndo: (b: Batch) => void }) {
  return (
    <aside className="w-80 shrink-0 overflow-y-auto border-l border-line bg-window p-4">
      <h2 className="font-semibold">Historique</h2>
      <p className="mt-1 text-xs text-ink-2">Chaque rangement peut être annulé, le plus récent d'abord.</p>
      <ul className="mt-3 space-y-2">
        {[...history].reverse().map((b) => (
          <li key={b.at} className="rounded-lg bg-card p-3 text-sm">
            <div className="font-medium">{new Date(b.at * 1000).toLocaleString("fr-BE")}</div>
            <div className="tabular text-xs text-ink-2">{n(b.moved)} mails rangés</div>
            <button onClick={() => onUndo(b)} className="mt-1 text-xs text-accent-text underline">
              Annuler ce rangement
            </button>
          </li>
        ))}
        {history.length === 0 && <li className="text-sm text-ink-2">Rien n'a encore été rangé.</li>}
      </ul>
    </aside>
  );
}
