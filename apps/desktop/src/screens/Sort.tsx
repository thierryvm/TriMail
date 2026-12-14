import { useMemo, useState } from "react";
import { n, type Category, type FolderOption, type Group, type PlanView, type Target } from "../api";
import { Badge, Button, Card, Checkbox, Empty, Icon, PageTitle } from "../ui";
import { CorrectMenu } from "./CorrectMenu";
import { BackupGate } from "./Gate";

type Props = {
  plan: PlanView | null;
  hasBackup: boolean;
  selected: Set<string>;
  setSelected: (s: Set<string>) => void;
  folders: FolderOption[];
  onAnalyse: () => void;
  onCorrect: (g: Group, t: Target) => void;
  onOpen: (g: Group) => void;
  onApply: () => void;
  onExport: () => void;
  onGoBackup: () => void;
};

const LIMIT = 400;

export function SortScreen(props: Props) {
  const { plan, selected } = props;
  const [filter, setFilter] = useState<Category | "all">("all");
  const [onlyMoving, setOnlyMoving] = useState(true);
  const [query, setQuery] = useState("");

  const shown = useMemo(() => {
    if (!plan) return [];
    const q = query.trim().toLowerCase();
    return plan.groups.filter(
      (g) =>
        (filter === "all" || g.category === filter) &&
        (!onlyMoving || g.moves > 0) &&
        (q === "" || `${g.address} ${g.name ?? ""} ${g.addresses.join(" ")}`.toLowerCase().includes(q)),
    );
  }, [plan, filter, onlyMoving, query]);

  if (!plan) {
    return (
      <>
        <PageTitle title="À ranger" />
        <Empty icon="sort" title="Pas encore de plan">
          <p>Lance l'analyse : je lis chaque dossier et je te propose où ranger chaque expéditeur.</p>
          <div className="mt-5">
            <Button onClick={props.onAnalyse}>Analyser ma boîte</Button>
          </div>
        </Empty>
      </>
    );
  }

  const chosenMoves = plan.groups.filter((g) => selected.has(g.address)).reduce((s, g) => s + g.moves, 0);
  const visibleMovable = shown.filter((g) => g.moves > 0).map((g) => g.address);
  const allVisibleTicked = visibleMovable.length > 0 && visibleMovable.every((a) => selected.has(a));
  const toggle = (a: string) => {
    const next = new Set(selected);
    if (next.has(a)) next.delete(a);
    else next.add(a);
    props.setSelected(next);
  };
  const tickVisible = () => {
    const next = new Set(selected);
    for (const a of visibleMovable) {
      if (allVisibleTicked) next.delete(a);
      else next.add(a);
    }
    props.setSelected(next);
  };

  return (
    <div className="pb-24">
      <PageTitle
        title="À ranger"
        subtitle={
          <>
            J'ai lu <b className="tabular text-ink">{n(plan.analysed)}</b> mails dans <b className="tabular text-ink">{n(plan.folders)}</b>{" "}
            dossiers. Je propose d'en ranger <b className="tabular text-ink">{n(plan.move_count)}</b>, surtout depuis la boîte de réception et
            « À vérifier ». Ce que tu as déjà rangé toi-même ne bouge pas. Rien n'est coché : coche ce que tu valides.
            {plan.new_folders.length > 0 && <> Nouveaux dossiers proposés : {plan.new_folders.join(", ")}.</>}
          </>
        }
        actions={
          <>
            <Button kind="secondary" small onClick={props.onExport}>Exporter le rapport</Button>
            <Button kind="secondary" small onClick={props.onAnalyse}>Relire la boîte</Button>
          </>
        }
      />
      {!props.hasBackup && <BackupGate onGo={props.onGoBackup} />}

      <div className="mb-3 flex flex-wrap gap-2">
        <Chip active={filter === "all"} onClick={() => setFilter("all")}>Tout</Chip>
        {plan.by_category.map((c) => (
          <Chip key={c.category} active={filter === c.category} onClick={() => setFilter(c.category)}>
            {c.label} <span className="tabular opacity-70">{n(c.count)}</span>
          </Chip>
        ))}
      </div>

      <Card flush>
        <div className="flex flex-wrap items-center gap-3 border-b border-line px-4 py-3">
          <Checkbox checked={allVisibleTicked} onChange={tickVisible} label="Tout cocher" disabled={visibleMovable.length === 0} />
          <span className="text-sm text-ink-2">{allVisibleTicked ? "Tout décocher" : "Tout cocher"}</span>
          <label className="ml-4 flex items-center gap-2 text-sm text-ink-2">
            <input type="checkbox" checked={onlyMoving} onChange={() => setOnlyMoving(!onlyMoving)} className="accent-[var(--accent)]" />
            Seulement ce qui bouge
          </label>
          <div className="ml-auto flex items-center gap-2 rounded-lg bg-field px-3">
            <Icon name="search" className="size-4 text-ink-2" />
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Chercher un expéditeur"
              className="min-h-8 w-56 bg-transparent text-sm outline-none"
            />
          </div>
        </div>
        <ul className="divide-y divide-line">
          {shown.slice(0, LIMIT).map((g) => (
            <li key={g.address} className="flex items-center gap-3 px-4 py-3 hover:bg-card/60">
              <Checkbox checked={selected.has(g.address)} onChange={() => toggle(g.address)} label={`Ranger ${g.name ?? g.address}`} disabled={g.moves === 0} />
              <button onClick={() => props.onOpen(g)} className="min-w-0 flex-1 text-left">
                <div className="flex items-center gap-2">
                  <span className="truncate font-medium">{g.name ?? g.address}</span>
                  {g.from_rule && <Badge tone="accent">ta règle</Badge>}
                  {g.unread > 0 && <span className="tabular text-xs text-accent-text">{n(g.unread)} non lus</span>}
                </div>
                <div className="truncate text-xs text-ink-2">
                  {g.address} · {g.reason}
                  {g.stay_note && <> · {g.stay_note}</>}
                </div>
              </button>
              <div className="tabular w-16 shrink-0 text-right text-sm text-ink-2">{n(g.total)} mails</div>
              <div className="w-72 shrink-0">
                {g.destination && g.moves > 0 ? (
                  <span className="inline-flex max-w-full items-center gap-1 rounded-lg bg-mint-soft px-2 py-1 text-sm text-mint-text" title={g.destination}>
                    <span className="truncate">→ {g.destination}</span>
                    {g.destination_is_new && <span className="shrink-0 text-xs">(nouveau)</span>}
                    <span className="tabular shrink-0 font-semibold">· {n(g.moves)}</span>
                  </span>
                ) : (
                  <span className="text-sm text-ink-2">{g.destination ? "Déjà rangé" : "Reste où il est"}</span>
                )}
              </div>
              <CorrectMenu folders={props.folders} onPick={(t) => props.onCorrect(g, t)} label={`Corriger ${g.name ?? g.address}`} />
            </li>
          ))}
          {shown.length === 0 && <li className="px-4 py-8 text-center text-sm text-ink-2">Rien à ranger ici.</li>}
        </ul>
        {shown.length > LIMIT && (
          <p className="border-t border-line px-4 py-2 text-center text-xs text-ink-2">
            Les {LIMIT} plus gros expéditeurs sont affichés ; cherche un nom pour voir les autres.
          </p>
        )}
      </Card>

      <div className="fixed bottom-0 left-60 right-0 z-20 border-t border-line bg-window/95 px-8 py-3 backdrop-blur">
        <div className="mx-auto flex max-w-6xl items-center gap-4">
          <span className="text-sm text-ink-2">
            <b className="tabular text-ink">{n(selected.size)}</b> expéditeurs cochés, <b className="tabular text-ink">{n(chosenMoves)}</b> mails
          </span>
          <div className="ml-auto">
            <Button onClick={props.onApply} disabled={chosenMoves === 0 || !props.hasBackup} title={props.hasBackup ? undefined : "Fais d'abord une sauvegarde"}>
              Ranger {n(chosenMoves)} mails
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}

export function Chip(props: { active: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      onClick={props.onClick}
      className={`min-h-8 rounded-full px-3 text-sm transition ${props.active ? "bg-accent text-white" : "bg-window text-ink ring-1 ring-line hover:bg-selected"}`}
    >
      {props.children}
    </button>
  );
}
