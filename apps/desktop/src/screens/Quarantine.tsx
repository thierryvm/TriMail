import { useEffect, useMemo, useState } from "react";
import { day, n, type Account, type QuarantineRow } from "../api";
import { Badge, Button, Card, Empty, Icon, PageTitle } from "../ui";
import { Modal } from "../ui-modal";
import { BackupGate } from "./Gate";
import { MailReader } from "./MailReader";

type Props = {
  account: Account | null;
  rows: QuarantineRow[] | null;
  hasBackup: boolean;
  onLoad: () => void;
  onRelease: (ids: string[]) => void;
  onEmpty: () => void;
  onGoBackup: () => void;
};

type Sender = { key: string; label: string; address: string; rows: QuarantineRow[]; origins: string[] };

/** The quarantine folder: see what is in it, put mail back, or empty it. */
export function QuarantineScreen(props: Props) {
  const { rows } = props;
  const [open, setOpen] = useState<string | null>(null);
  const [confirm, setConfirm] = useState(false);
  const [reading, setReading] = useState<{ list: QuarantineRow[]; index: number } | null>(null);

  useEffect(() => {
    if (!reading) return;
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setReading(null);
    document.addEventListener("keydown", esc);
    return () => document.removeEventListener("keydown", esc);
  }, [reading]);

  const senders = useMemo<Sender[]>(() => {
    const map = new Map<string, Sender>();
    for (const r of rows ?? []) {
      const key = r.from.toLowerCase();
      const s = map.get(key) ?? { key, label: r.from_name || r.from, address: r.from, rows: [], origins: [] };
      s.rows.push(r);
      if (!s.origins.includes(r.came_from)) s.origins.push(r.came_from);
      map.set(key, s);
    }
    return [...map.values()].sort((a, b) => b.rows.length - a.rows.length);
  }, [rows]);

  const explain = (
    <>
      Dans Outlook, c'est le dossier <b className="text-ink">« TriMail – Quarantaine »</b>, dans la liste de tes dossiers à gauche (sous
      Boîte de réception, Envoyés…). Les mails y attendent ta décision : rien n'est supprimé tant que tu ne vides pas la quarantaine.
    </>
  );

  if (rows === null) {
    return (
      <>
        <PageTitle title="Quarantaine" subtitle={explain} />
        <Empty icon="box" title="Voyons ce qu'il y a dedans">
          <div className="mt-3">
            <Button onClick={props.onLoad}>Ouvrir la quarantaine</Button>
          </div>
        </Empty>
      </>
    );
  }

  return (
    <div>
      <PageTitle
        title="Quarantaine"
        subtitle={explain}
        actions={<Button kind="secondary" small onClick={props.onLoad}>Actualiser</Button>}
      />
      {rows.length === 0 ? (
        <Empty icon="check" title="La quarantaine est vide">
          Rien n'attend. Les mails que tu envoies depuis « À jeter » arriveront ici.
        </Empty>
      ) : (
        <>
          <Card className="mb-5">
            <div className="flex flex-wrap items-center gap-4">
              <div className="min-w-0 flex-1">
                <h2 className="text-lg font-semibold">
                  <span className="tabular">{n(rows.length)}</span> mails de <span className="tabular">{n(senders.length)}</span> expéditeurs
                </h2>
                <p className="mt-1 text-sm text-ink-2">
                  Un mail jeté par erreur ? Clique sur <b className="text-ink">Remettre à sa place</b> : il retourne dans le dossier d'où il
                  venait. Quand tout te va, <b className="text-ink">Vider la quarantaine</b> les envoie dans les Éléments supprimés d'Outlook.
                </p>
              </div>
              <Button kind="secondary" onClick={() => props.onRelease(rows.map((r) => r.id))}>Tout remettre à sa place</Button>
              <Button kind="danger" onClick={() => setConfirm(true)} disabled={!props.hasBackup}>
                Vider la quarantaine…
              </Button>
            </div>
          </Card>
          {!props.hasBackup && <BackupGate onGo={props.onGoBackup} />}

          <Card flush>
            <ul className="divide-y divide-line">
              {senders.map((s) => (
                <li key={s.key}>
                  <div className="flex items-center gap-3 px-4 py-3">
                    <button onClick={() => setOpen(open === s.key ? null : s.key)} className="flex min-w-0 flex-1 items-center gap-3 text-left">
                      <Icon name="chevron" className={`size-4 shrink-0 text-ink-2 transition ${open === s.key ? "rotate-90" : ""}`} />
                      <div className="min-w-0">
                        <div className="truncate font-semibold">{s.label}</div>
                        <div className="truncate text-xs text-ink-2">
                          {s.address} · venait de {s.origins.join(", ")}
                        </div>
                      </div>
                    </button>
                    <Badge>
                      <span className="tabular">{n(s.rows.length)}</span> mail{s.rows.length > 1 ? "s" : ""}
                    </Badge>
                    <Button kind="secondary" small onClick={() => props.onRelease(s.rows.map((r) => r.id))}>
                      <Icon name="undo" className="size-4" /> Remettre à sa place
                    </Button>
                  </div>
                  {open === s.key && (
                    <ul className="border-t border-line bg-field/50">
                      {s.rows.slice(0, 200).map((r) => (
                        <li key={r.id} className="flex items-center gap-3 px-4 py-2 pl-11 text-sm">
                          <span className="min-w-0 flex-1 truncate">{r.subject || "(sans objet)"}</span>
                          <span className="shrink-0 text-xs text-ink-2">{day(r.received)}</span>
                          <button
                            onClick={() => setReading({ list: s.rows, index: s.rows.indexOf(r) })}
                            className="inline-flex shrink-0 items-center gap-1 text-xs text-accent-text hover:underline"
                          >
                            <Icon name="eye" className="size-3.5" /> Lire
                          </button>
                          <button onClick={() => props.onRelease([r.id])} className="shrink-0 text-xs text-accent-text hover:underline">
                            Remettre
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                </li>
              ))}
            </ul>
          </Card>
        </>
      )}

      {reading && props.account && reading.list[reading.index] && (
        <div className="fixed inset-0 z-40 flex justify-end bg-black/20" onMouseDown={(e) => e.target === e.currentTarget && setReading(null)}>
          <aside className="flex h-full w-[min(760px,92vw)] flex-col bg-window shadow-2xl ring-1 ring-line">
            <MailReader
              account={props.account}
              id={reading.list[reading.index]!.id}
              position={{ index: reading.index, total: reading.list.length }}
              onPrev={reading.index > 0 ? () => setReading({ ...reading, index: reading.index - 1 }) : undefined}
              onNext={reading.index < reading.list.length - 1 ? () => setReading({ ...reading, index: reading.index + 1 }) : undefined}
              onBack={() => setReading(null)}
              backLabel="Retour à la quarantaine"
            />
          </aside>
        </div>
      )}

      {confirm && (
        <Modal
          title={`Vider la quarantaine (${n(rows.length)} mails) ?`}
          onClose={() => setConfirm(false)}
          actions={
            <>
              <Button kind="secondary" onClick={() => setConfirm(false)}>Garder la quarantaine</Button>
              <Button
                kind="danger"
                onClick={() => {
                  setConfirm(false);
                  props.onEmpty();
                }}
              >
                Oui, vider
              </Button>
            </>
          }
        >
          <p>
            Les <b className="tabular">{n(rows.length)}</b> mails partent dans les <b>Éléments supprimés</b> d'Outlook. Ce qui se passe ensuite :
          </p>
          <ul className="mt-3 list-disc space-y-1.5 pl-5 text-ink-2">
            <li>Tu peux encore les récupérer depuis les Éléments supprimés tant qu'Outlook ne les a pas effacés (en général 30 jours).</li>
            <li>Une copie de chacun reste dans ta sauvegarde sur ton PC, quoi qu'il arrive.</li>
            <li>TriMail ne supprime jamais rien pour de bon lui-même.</li>
          </ul>
        </Modal>
      )}
    </div>
  );
}
