import { useEffect, useMemo, useRef, useState } from "react";
import { CATEGORY_LABELS, n, type Category, type FolderOption, type Target } from "../api";
import { Icon } from "../ui";

/** "Corriger…": Thierry's real folders (searchable), keep, trash, a new folder. */
export function CorrectMenu({ folders, onPick, label }: { folders: FolderOption[]; onPick: (t: Target) => void; label: string }) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (box.current && !box.current.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", esc);
    };
  }, [open]);

  const q = query.trim().toLowerCase();
  const shown = useMemo(() => folders.filter((f) => f.path.toLowerCase().includes(q)).slice(0, 200), [folders, q]);
  const categories = (Object.keys(CATEGORY_LABELS) as Category[]).filter(
    (c) => c !== "people" && c !== "unsorted" && CATEGORY_LABELS[c].toLowerCase().includes(q),
  );
  const pick = (t: Target) => {
    setOpen(false);
    setQuery("");
    onPick(t);
  };

  return (
    <div className="relative" ref={box}>
      <button
        onClick={() => setOpen(!open)}
        aria-label={label}
        aria-expanded={open}
        className="inline-flex min-h-8 items-center gap-1 rounded-lg bg-field px-3 text-sm hover:bg-selected"
      >
        Corriger <Icon name="chevron" className="size-3.5 rotate-90" />
      </button>
      {open && (
        <div className="absolute right-0 z-30 mt-1 w-80 overflow-hidden rounded-xl bg-window shadow-xl ring-1 ring-line">
          <div className="flex items-center gap-2 border-b border-line px-3 py-2">
            <Icon name="search" className="size-4 text-ink-2" />
            <input
              autoFocus
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Chercher un dossier…"
              className="min-h-8 flex-1 bg-transparent text-sm outline-none"
            />
          </div>
          <div className="max-h-80 overflow-y-auto py-1 text-sm">
            <Item onClick={() => pick({ kind: "keep" })} icon="check">Ne pas toucher</Item>
            <Item onClick={() => pick({ kind: "trash" })} icon="trash" danger>À jeter (quarantaine)</Item>
            {q && (
              <Item onClick={() => pick({ kind: "folder", value: query.trim() })} icon="folder">
                Nouveau dossier « {query.trim()} »
              </Item>
            )}
            {shown.length > 0 && <Heading>Tes dossiers</Heading>}
            {shown.map((f) => (
              <Item key={f.path} onClick={() => pick({ kind: "folder", value: f.path })} icon="folder" count={f.total}>
                {f.path}
              </Item>
            ))}
            {categories.length > 0 && <Heading>Catégories TriMail</Heading>}
            {categories.map((c) => (
              <Item key={c} onClick={() => pick({ kind: "category", value: c })} icon="sort">
                {CATEGORY_LABELS[c]}
              </Item>
            ))}
            {!q && <p className="px-3 py-2 text-xs text-ink-2">Tape un nom pour créer un nouveau dossier.</p>}
          </div>
        </div>
      )}
    </div>
  );
}

function Heading({ children }: { children: React.ReactNode }) {
  return <div className="px-3 pb-1 pt-3 text-xs font-semibold uppercase tracking-wide text-ink-2">{children}</div>;
}

function Item(props: { onClick: () => void; icon: string; children: React.ReactNode; count?: number; danger?: boolean }) {
  return (
    <button onClick={props.onClick} className={`flex w-full items-center gap-2 px-3 py-1.5 text-left hover:bg-selected ${props.danger ? "text-danger" : ""}`}>
      <Icon name={props.icon} className="size-4 shrink-0 opacity-70" />
      <span className="min-w-0 flex-1 truncate">{props.children}</span>
      {props.count !== undefined && <span className="tabular text-xs text-ink-2">{n(props.count)}</span>}
    </button>
  );
}
