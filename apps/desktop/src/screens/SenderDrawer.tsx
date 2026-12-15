import { useEffect, useRef, useState } from "react";
import { api, day, errorText, n, type Account, type FolderOption, type Group, type MessageRow, type Target } from "../api";
import { Badge, Button, Icon } from "../ui";
import { CorrectMenu } from "./CorrectMenu";
import { MailReader } from "./MailReader";

type Props = {
  account: Account;
  group: Group;
  folders: FolderOption[];
  onCorrect: (t: Target) => void;
  onClose: () => void;
};

/** One sender's mail, and one mail opened in the protected reader. */
export function SenderDrawer({ account, group, folders, onCorrect, onClose }: Props) {
  const [rows, setRows] = useState<MessageRow[] | null>(null);
  const [reading, setReading] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const readingRef = useRef(reading);
  readingRef.current = reading;

  useEffect(() => {
    api.messages(account.id, group.address).then(setRows).catch((e) => setError(errorText(e)));
    // Escape leaves the open mail first, then the drawer.
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (readingRef.current !== null) setReading(null);
      else onClose();
    };
    document.addEventListener("keydown", esc);
    return () => document.removeEventListener("keydown", esc);
  }, [account.id, group.address, onClose]);

  return (
    <div className="fixed inset-0 z-40 flex justify-end bg-black/20" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <aside className="flex h-full w-[min(760px,92vw)] flex-col bg-window shadow-2xl ring-1 ring-line">
        <header className="flex items-start gap-3 border-b border-line px-5 py-4">
          <div className="min-w-0 flex-1">
            <h2 className="truncate text-lg font-semibold">{group.name ?? group.address}</h2>
            <p className="truncate text-xs text-ink-2">{group.addresses.join(", ")}</p>
            <p className="mt-1 text-sm text-ink-2">
              {n(group.total)} mails · {group.reason}
              {group.destination && group.moves > 0 && <> · proposition : <b className="text-mint-text">→ {group.destination}</b></>}
            </p>
          </div>
          <CorrectMenu folders={folders} onPick={onCorrect} label="Corriger cet expéditeur" />
          <Button kind="ghost" small onClick={onClose} title="Fermer">
            <Icon name="close" className="size-4" />
          </Button>
        </header>
        {error && <p className="border-b border-line px-5 py-2 text-sm text-danger">{error}</p>}
        {rows && reading !== null && rows[reading] ? (
          <MailReader
            account={account}
            id={rows[reading].id}
            position={{ index: reading, total: rows.length }}
            onPrev={reading > 0 ? () => setReading(reading - 1) : undefined}
            onNext={reading < rows.length - 1 ? () => setReading(reading + 1) : undefined}
            onBack={() => setReading(null)}
          />
        ) : (
          <ul className="min-h-0 flex-1 divide-y divide-line overflow-y-auto">
            {rows && rows.length > 0 && (
              <li className="flex items-center gap-2 bg-field/60 px-5 py-2 text-xs text-ink-2">
                <Icon name="eye" className="size-3.5" /> Clique sur un mail pour le lire ici, en toute sécurité.
              </li>
            )}
            {rows === null && <li className="px-5 py-6 text-sm text-ink-2">Chargement…</li>}
            {rows?.map((m, i) => (
              <li key={m.id}>
                <button onClick={() => setReading(i)} title="Lire ce mail" className="group flex w-full items-center gap-3 px-5 py-2.5 text-left hover:bg-card">
                  <span className={`size-2 shrink-0 rounded-full ${m.is_read ? "bg-transparent" : "bg-accent"}`} />
                  <div className="min-w-0 flex-1">
                    <div className={`truncate text-sm ${m.is_read ? "" : "font-semibold"}`}>{m.subject || "(sans objet)"}</div>
                    <div className="truncate text-xs text-ink-2">
                      {day(m.received)} · {m.folder}
                    </div>
                  </div>
                  {m.flagged && <Badge tone="danger">drapeau</Badge>}
                  {m.planned ? <Badge tone={m.planned.startsWith("À jeter") ? "danger" : "mint"}>{m.planned}</Badge> : <Badge>ne bouge pas</Badge>}
                  <span className="inline-flex shrink-0 items-center gap-1 text-xs text-accent-text opacity-60 group-hover:opacity-100">
                    <Icon name="eye" className="size-4" /> Lire
                  </span>
                </button>
              </li>
            ))}
            {rows?.length === 0 && <li className="px-5 py-6 text-sm text-ink-2">Aucun mail en mémoire pour cet expéditeur.</li>}
          </ul>
        )}
      </aside>
    </div>
  );
}
