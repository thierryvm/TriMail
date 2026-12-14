import { useMemo, useState } from "react";
import { n, type TreeRow } from "../api";
import { Button, Card, Empty, Icon, PageTitle } from "../ui";

const OUTLOOK_NAMES: Record<string, string> = {
  inbox: "Boîte de réception",
  archive: "Archive",
  sentitems: "Éléments envoyés",
  drafts: "Brouillons",
  junkemail: "Courrier indésirable",
  deleteditems: "Éléments supprimés",
};

export function Mailbox({ tree, onLoad }: { tree: TreeRow[] | null; onLoad: () => void }) {
  const [query, setQuery] = useState("");
  const [closed, setClosed] = useState<Set<string>>(new Set());
  const totals = useMemo(() => {
    if (!tree) return { mails: 0, unread: 0, folders: 0 };
    return {
      mails: tree.reduce((s, r) => s + r.total, 0),
      unread: tree.reduce((s, r) => s + r.unread, 0),
      folders: tree.length,
    };
  }, [tree]);
  const biggest = useMemo(() => (tree ? Math.max(1, ...tree.map((r) => r.total)) : 1), [tree]);

  if (!tree) {
    return (
      <>
        <PageTitle title="État de ma boîte" subtitle="Tous tes dossiers et sous-dossiers, avec le nombre de mails de chacun, tels qu'ils sont aujourd'hui dans Outlook." />
        <Empty icon="tree" title="Voir l'état actuel de ta boîte">
          <p>La lecture des dossiers prend quelques secondes et ne change rien.</p>
          <div className="mt-5">
            <Button onClick={onLoad}>Lire mes dossiers</Button>
          </div>
        </Empty>
      </>
    );
  }

  const q = query.trim().toLowerCase();
  // A folder is hidden when one of its parents is folded (search shows all).
  const visible: TreeRow[] = [];
  const foldedAt: number[] = [];
  for (const row of tree) {
    while (foldedAt.length && (foldedAt[foldedAt.length - 1] ?? -1) >= row.depth) foldedAt.pop();
    const hidden = foldedAt.length > 0;
    if (q ? row.path.toLowerCase().includes(q) : !hidden) visible.push(row);
    if (!q && closed.has(row.id)) foldedAt.push(row.depth);
  }
  const hasChildren = (i: number) => (tree[i + 1]?.depth ?? -1) > (tree[i]?.depth ?? 0);
  const toggle = (id: string) => {
    const next = new Set(closed);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setClosed(next);
  };

  return (
    <>
      <PageTitle
        title="État de ma boîte"
        subtitle="Tes dossiers tels qu'ils sont aujourd'hui dans Outlook. Clique sur une flèche pour replier un dossier."
        actions={<Button kind="secondary" onClick={onLoad}>Relire</Button>}
      />
      <div className="mb-4 grid grid-cols-3 gap-3">
        <Stat label="mails" value={totals.mails} />
        <Stat label="non lus" value={totals.unread} />
        <Stat label="dossiers" value={totals.folders} />
      </div>
      <Card flush>
        <div className="flex items-center gap-2 border-b border-line px-4 py-3">
          <Icon name="search" className="size-4 text-ink-2" />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Chercher un dossier"
            className="min-h-8 flex-1 bg-transparent text-sm outline-none"
          />
        </div>
        <ul className="max-h-[calc(100vh-300px)] overflow-y-auto py-1">
          {visible.map((row) => {
            const i = tree.indexOf(row);
            const parent = hasChildren(i);
            return (
              <li key={row.id} className="flex items-center gap-2 px-4 py-1.5 text-sm hover:bg-card">
                <span style={{ width: (q ? 0 : row.depth) * 20 }} className="shrink-0" />
                {parent && !q ? (
                  <button onClick={() => toggle(row.id)} className="grid size-5 place-items-center rounded text-ink-2 hover:bg-field" aria-label="Replier ou déplier">
                    <Icon name="chevron" className={`size-3.5 transition ${closed.has(row.id) ? "" : "rotate-90"}`} />
                  </button>
                ) : (
                  <span className="size-5 shrink-0" />
                )}
                <Icon name="folder" className={`size-4 shrink-0 ${row.well_known ? "text-accent" : "text-ink-2"}`} />
                <span className="min-w-0 flex-1 truncate">
                  {q ? row.path : row.well_known ? OUTLOOK_NAMES[row.well_known] ?? row.name : row.name}
                </span>
                {row.unread > 0 && <span className="tabular text-xs font-semibold text-accent-text">{n(row.unread)} non lus</span>}
                <span className="hidden w-32 sm:block">
                  <span className="block h-1.5 rounded-full bg-accent/60" style={{ width: `${Math.max(2, (row.total / biggest) * 100)}%` }} />
                </span>
                <span className="tabular w-16 text-right text-ink-2">{n(row.total)}</span>
              </li>
            );
          })}
          {visible.length === 0 && <li className="px-4 py-6 text-center text-sm text-ink-2">Aucun dossier ne correspond.</li>}
        </ul>
      </Card>
    </>
  );
}

function Stat({ label, value }: { label: string; value: number }) {
  return (
    <Card className="py-3">
      <div className="tabular text-2xl font-bold">{n(value)}</div>
      <div className="text-xs text-ink-2">{label}</div>
    </Card>
  );
}
