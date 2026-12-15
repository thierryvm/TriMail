import { useMemo, useState } from "react";
import { n, type Category, type FolderOption, type Group, type PlanView, type Target } from "../api";
import { Badge, Button, Card, Empty, Icon, PageTitle } from "../ui";
import { Modal } from "../ui-modal";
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

type Tab = "moving" | "staying";
const LIMIT = 300;

/** "89 mails : Boîte de réception → 01 Travail" */
function moveSentence(g: Group): string {
  const from = g.moves_from.map(([name, count]) => (g.moves_from.length > 1 ? `${name} (${n(count)})` : name)).join(", ");
  return `${n(g.moves)} mail${g.moves > 1 ? "s" : ""} : ${from || "Boîte de réception"} → ${g.destination ?? ""}`;
}

function staySentence(g: Group): string {
  if (g.category === "people") return "Reste en place : une personne à qui tu écris.";
  if (g.stay_note) return `Reste en place : ${g.stay_note}.`;
  return `Reste en place : ${g.reason}.`;
}

export function SortScreen(props: Props) {
  const { plan, selected } = props;
  const [tab, setTab] = useState<Tab>("moving");
  const [filter, setFilter] = useState<Category | "all">("all");
  const [query, setQuery] = useState("");
  const [recap, setRecap] = useState(false);

  const movable = useMemo(() => (plan ? plan.groups.filter((g) => g.moves > 0 && g.destination) : []), [plan]);
  const staying = useMemo(() => (plan ? plan.groups.filter((g) => !(g.moves > 0 && g.destination)) : []), [plan]);
  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    return (tab === "moving" ? movable : staying).filter(
      (g) =>
        (filter === "all" || g.category === filter) &&
        (q === "" || `${g.address} ${g.name ?? ""} ${g.addresses.join(" ")} ${g.destination ?? ""}`.toLowerCase().includes(q)),
    );
  }, [tab, movable, staying, filter, query]);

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

  const chosen = movable.filter((g) => selected.has(g.address));
  const chosenMoves = chosen.reduce((s, g) => s + g.moves, 0);
  const destinations = new Set(movable.map((g) => g.destination)).size;
  const planMoves = movable.reduce((s, g) => s + g.moves, 0);
  const toggle = (a: string) => {
    const next = new Set(selected);
    if (next.has(a)) next.delete(a);
    else next.add(a);
    props.setSelected(next);
  };
  const followPlan = () => {
    props.setSelected(new Set(movable.map((g) => g.address)));
    setRecap(true);
  };

  return (
    <div className="pb-24">
      <PageTitle
        title="À ranger"
        actions={
          <>
            <Button kind="secondary" small onClick={props.onExport}>Exporter le rapport</Button>
            <Button kind="secondary" small onClick={props.onAnalyse}>Chercher les nouveaux mails</Button>
          </>
        }
      />
      {!props.hasBackup && <BackupGate onGo={props.onGoBackup} />}

      <Card className="mb-5 border-l-4 border-accent">
        <div className="flex flex-wrap items-center gap-4">
          <div className="min-w-0 flex-1">
            <h2 className="text-lg font-semibold">Le plan recommandé</h2>
            <p className="mt-1 text-sm text-ink-2">
              <b className="tabular text-ink">{n(planMoves)}</b> mails de <b className="tabular text-ink">{n(movable.length)}</b> expéditeurs
              iraient dans <b className="tabular text-ink">{n(destinations)}</b> dossiers.{" "}
              {staying.length > 0 && (
                <>
                  <b className="tabular text-ink">{n(staying.length)}</b> autre{staying.length > 1 ? "s" : ""} expéditeur{staying.length > 1 ? "s restent" : " reste"} où{" "}
                  {staying.length > 1 ? "ils sont" : "il est"}.{" "}
                </>
              )} Rien ne bouge tant que tu
              n'as pas confirmé le récapitulatif, et tout s'annule ensuite.
            </p>
          </div>
          <Button onClick={followPlan} disabled={!props.hasBackup || movable.length === 0}>
            Suivre le plan recommandé…
          </Button>
        </div>
      </Card>

      <p className="mb-3 text-sm text-ink-2">
        Ou choisis ligne par ligne : <b className="text-ink">D'accord</b> valide la proposition, <b className="text-ink">Ne pas toucher</b> et{" "}
        <b className="text-ink">Quarantaine</b> deviennent des règles que TriMail retient, <b className="text-ink">Autre dossier</b> te laisse choisir.
        Clique sur un nom pour voir ses mails.
      </p>

      <div className="mb-3 flex flex-wrap items-center gap-2">
        <TabButton active={tab === "moving"} onClick={() => setTab("moving")}>
          Va bouger <span className="tabular opacity-70">{n(movable.length)}</span>
        </TabButton>
        <TabButton active={tab === "staying"} onClick={() => setTab("staying")}>
          Reste en place <span className="tabular opacity-70">{n(staying.length)}</span>
        </TabButton>
        <select
          value={filter}
          onChange={(e) => setFilter(e.target.value as Category | "all")}
          className="ml-2 min-h-9 rounded-lg bg-window px-2 text-sm ring-1 ring-line"
          aria-label="Filtrer par catégorie"
        >
          <option value="all">Toutes les catégories</option>
          {plan.by_category.map((c) => (
            <option key={c.category} value={c.category}>
              {c.label} ({n(c.count)})
            </option>
          ))}
        </select>
        <div className="ml-auto flex items-center gap-2 rounded-lg bg-window px-3 ring-1 ring-line">
          <Icon name="search" className="size-4 text-ink-2" />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Chercher un expéditeur ou un dossier"
            className="min-h-9 w-64 bg-transparent text-sm outline-none"
          />
        </div>
      </div>

      <Card flush>
        <ul className="divide-y divide-line">
          {shown.slice(0, LIMIT).map((g) => {
            const moving = tab === "moving";
            const ok = selected.has(g.address);
            return (
              <li key={g.address} className={`px-4 py-3 ${ok ? "bg-mint-soft/40" : ""}`}>
                <div className="flex items-start gap-3">
                  <button onClick={() => props.onOpen(g)} className="min-w-0 flex-1 text-left">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-semibold hover:underline">{g.name ?? g.address}</span>
                      <span className="truncate text-xs text-ink-2">{g.address}</span>
                      {g.from_rule && <Badge tone="accent">ta règle</Badge>}
                    </div>
                    <div className={`mt-1 text-sm ${moving ? "text-ink" : "text-ink-2"}`}>
                      {moving ? (
                        <>
                          <span className="tabular">{moveSentence(g)}</span>
                          {g.destination_is_new && <span className="text-ink-2"> (nouveau dossier)</span>}
                        </>
                      ) : (
                        staySentence(g)
                      )}
                    </div>
                    <div className="mt-0.5 text-xs text-ink-2">
                      Pourquoi : {g.reason}
                      {moving && g.stay_note && <> · {g.stay_note}</>}
                    </div>
                  </button>
                  {moving ? (
                    <Badge tone={ok ? "mint" : "neutral"}>{ok ? "Va bouger" : "En attente de ton accord"}</Badge>
                  ) : (
                    <Badge>Reste en place</Badge>
                  )}
                </div>
                <div className="mt-2 flex flex-wrap items-center gap-2 pl-0">
                  {moving && (
                    <Choice active={ok} onClick={() => toggle(g.address)} tone="mint">
                      <Icon name="check" className="size-4" /> D'accord
                    </Choice>
                  )}
                  <Choice onClick={() => props.onCorrect(g, { kind: "keep" })}>Ne pas toucher</Choice>
                  <Choice onClick={() => props.onCorrect(g, { kind: "trash" })} tone="danger">
                    Quarantaine
                  </Choice>
                  <CorrectMenu folders={props.folders} onPick={(t) => props.onCorrect(g, t)} label={`Autre dossier pour ${g.name ?? g.address}`} />
                </div>
              </li>
            );
          })}
          {shown.length === 0 && <li className="px-4 py-8 text-center text-sm text-ink-2">Rien ici.</li>}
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
            Tu as validé <b className="tabular text-ink">{n(chosen.length)}</b> expéditeur{chosen.length > 1 ? "s" : ""}, soit <b className="tabular text-ink">{n(chosenMoves)}</b> mails.
          </span>
          {chosen.length > 0 && (
            <Button kind="ghost" small onClick={() => props.setSelected(new Set())}>Tout désélectionner</Button>
          )}
          <div className="ml-auto">
            <Button onClick={() => setRecap(true)} disabled={chosenMoves === 0 || !props.hasBackup}>
              Voir le récapitulatif ({n(chosenMoves)} mails)
            </Button>
          </div>
        </div>
      </div>

      {recap && (
        <Recap
          groups={movable.filter((g) => selected.has(g.address))}
          onCancel={() => setRecap(false)}
          onConfirm={() => {
            setRecap(false);
            props.onApply();
          }}
        />
      )}
    </div>
  );
}

function Recap({ groups, onCancel, onConfirm }: { groups: Group[]; onCancel: () => void; onConfirm: () => void }) {
  const byFolder = new Map<string, { mails: number; senders: string[]; isNew: boolean }>();
  for (const g of groups) {
    const key = g.destination ?? "";
    const entry = byFolder.get(key) ?? { mails: 0, senders: [], isNew: g.destination_is_new };
    entry.mails += g.moves;
    entry.senders.push(g.name ?? g.address);
    byFolder.set(key, entry);
  }
  const rows = [...byFolder.entries()].sort((a, b) => b[1].mails - a[1].mails);
  const total = groups.reduce((s, g) => s + g.moves, 0);
  const created = rows.filter(([, v]) => v.isNew).length;
  return (
    <Modal
      title={`Récapitulatif : ${n(total)} mails à ranger`}
      onClose={onCancel}
      actions={
        <>
          <Button kind="secondary" onClick={onCancel}>Revenir</Button>
          <Button onClick={onConfirm}>Ranger {n(total)} mails</Button>
        </>
      }
    >
      <p className="text-ink-2">
        Voici exactement ce qui va se passer dans Outlook. Les mails sont <b className="text-ink">déplacés</b>, jamais supprimés.
        {created > 0 && <> {n(created)} dossier{created > 1 ? "s" : ""} sera créé{created > 1 ? "s" : ""}.</>} Tu pourras tout annuler
        depuis l'accueil ou les Paramètres.
      </p>
      <ul className="mt-4 divide-y divide-line rounded-xl ring-1 ring-line">
        {rows.map(([folder, v]) => (
          <li key={folder} className="px-4 py-2.5">
            <div className="flex items-center gap-2">
              <Icon name="folder" className="size-4 shrink-0 text-mint-text" />
              <span className="min-w-0 flex-1 truncate font-medium">{folder}</span>
              {v.isNew && <Badge tone="accent">nouveau</Badge>}
              <span className="tabular font-semibold">{n(v.mails)}</span>
            </div>
            <div className="mt-0.5 truncate pl-6 text-xs text-ink-2">{v.senders.join(", ")}</div>
          </li>
        ))}
      </ul>
    </Modal>
  );
}

function TabButton(props: { active: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      onClick={props.onClick}
      className={`min-h-9 rounded-lg px-4 text-sm font-medium transition ${props.active ? "bg-accent text-white" : "bg-window text-ink ring-1 ring-line hover:bg-selected"}`}
    >
      {props.children}
    </button>
  );
}

function Choice(props: { active?: boolean; onClick: () => void; children: React.ReactNode; tone?: "mint" | "danger" }) {
  const look = props.active
    ? "bg-mint text-white ring-mint"
    : props.tone === "danger"
      ? "bg-window text-danger ring-line hover:bg-danger/10"
      : "bg-window text-ink ring-line hover:bg-selected";
  return (
    <button onClick={props.onClick} aria-pressed={props.active} className={`inline-flex min-h-8 items-center gap-1 rounded-lg px-3 text-sm ring-1 transition ${look}`}>
      {props.children}
    </button>
  );
}
