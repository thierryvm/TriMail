import { useEffect, useState } from "react";
import { api, day, errorText, n, type Account, type FolderOption, type Group, type MessageRow, type MessageText, type Target } from "../api";
import { Badge, Button, Icon } from "../ui";
import { CorrectMenu } from "./CorrectMenu";

type Props = {
  account: Account;
  group: Group;
  folders: FolderOption[];
  onCorrect: (t: Target) => void;
  onClose: () => void;
};

/** One sender's mail, and one mail opened as plain text. */
export function SenderDrawer({ account, group, folders, onCorrect, onClose }: Props) {
  const [rows, setRows] = useState<MessageRow[] | null>(null);
  const [opened, setOpened] = useState<MessageText | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api.messages(account.id, group.address).then(setRows).catch((e) => setError(errorText(e)));
    const esc = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", esc);
    return () => document.removeEventListener("keydown", esc);
  }, [account.id, group.address, onClose]);

  const open = async (id: string) => {
    setError(null);
    try {
      setOpened(await api.openMessage(account.id, id));
    } catch (e) {
      setError(errorText(e));
    }
  };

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
        {opened ? (
          <div className="flex min-h-0 flex-1 flex-col">
            <div className="border-b border-line px-5 py-3">
              <Button kind="ghost" small onClick={() => setOpened(null)}>← Retour à la liste</Button>
              <h3 className="mt-2 font-semibold">{opened.subject || "(sans objet)"}</h3>
              <p className="text-xs text-ink-2">
                De {opened.from_name || opened.from} · {day(opened.received)}
              </p>
            </div>
            <pre className="min-h-0 flex-1 overflow-y-auto whitespace-pre-wrap break-words px-5 py-4 font-sans text-sm leading-relaxed">
              {opened.body || "(message vide)"}
            </pre>
          </div>
        ) : (
          <ul className="min-h-0 flex-1 divide-y divide-line overflow-y-auto">
            {rows === null && <li className="px-5 py-6 text-sm text-ink-2">Chargement…</li>}
            {rows?.map((m) => (
              <li key={m.id}>
                <button onClick={() => open(m.id)} className="flex w-full items-center gap-3 px-5 py-2.5 text-left hover:bg-card">
                  <span className={`size-2 shrink-0 rounded-full ${m.is_read ? "bg-transparent" : "bg-accent"}`} />
                  <div className="min-w-0 flex-1">
                    <div className={`truncate text-sm ${m.is_read ? "" : "font-semibold"}`}>{m.subject || "(sans objet)"}</div>
                    <div className="truncate text-xs text-ink-2">
                      {day(m.received)} · {m.folder}
                    </div>
                  </div>
                  {m.flagged && <Badge tone="danger">drapeau</Badge>}
                  {m.planned ? <Badge tone={m.planned.startsWith("À jeter") ? "danger" : "mint"}>{m.planned}</Badge> : <Badge>ne bouge pas</Badge>}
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
