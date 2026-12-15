import { useMemo } from "react";
import { n, type Group, type PlanView } from "../api";
import { Badge, Button, Card, Checkbox, Empty, PageTitle } from "../ui";
import { BackupGate } from "./Gate";

type Props = {
  plan: PlanView | null;
  hasBackup: boolean;
  selected: Set<string>;
  setSelected: (s: Set<string>) => void;
  onAnalyse: () => void;
  onOpen: (g: Group) => void;
  onApply: () => void;
  onGoBackup: () => void;
};

export function TrashScreen(props: Props) {
  const { plan, selected } = props;
  const groups = useMemo(() => (plan ? plan.groups.filter((g) => g.cleanup > 0).sort((a, b) => b.cleanup - a.cleanup) : []), [plan]);
  if (!plan) {
    return (
      <>
        <PageTitle title="À jeter" />
        <Empty icon="trash" title="Pas encore de plan">
          <div className="mt-3">
            <Button onClick={props.onAnalyse}>Analyser ma boîte</Button>
          </div>
        </Empty>
      </>
    );
  }
  const chosen = groups.filter((g) => selected.has(g.address)).reduce((s, g) => s + g.cleanup, 0);
  const all = groups.length > 0 && groups.every((g) => selected.has(g.address));
  const toggle = (a: string) => {
    const next = new Set(selected);
    if (next.has(a)) next.delete(a);
    else next.add(a);
    props.setSelected(next);
  };

  return (
    <div className="pb-24">
      <PageTitle
        title="À jeter"
        subtitle={
          <>
            Les promos de plus d'un an, et les expéditeurs que tu as marqués « À jeter ». Ils partent dans le dossier{" "}
            <b className="text-ink">« TriMail – Quarantaine »</b>, que toi seul vides : TriMail n'y supprime rien, et chaque mise en
            quarantaine s'annule. Si tu vides la quarantaine, Outlook peut ensuite effacer ses Éléments supprimés ; la copie de ta
            sauvegarde reste sur ton PC. Les mails avec un drapeau ne sont jamais proposés.
          </>
        }
      />
      {!props.hasBackup && <BackupGate onGo={props.onGoBackup} />}
      {groups.length === 0 ? (
        <Empty icon="check" title="Rien à jeter">Ta boîte n'a pas de vieilles promos. Joli !</Empty>
      ) : (
        <Card flush>
          <div className="flex items-center gap-3 border-b border-line px-4 py-3">
            <Checkbox
              checked={all}
              onChange={() => props.setSelected(all ? new Set() : new Set(groups.map((g) => g.address)))}
              label="Tout cocher"
            />
            <span className="text-sm text-ink-2">{all ? "Tout décocher" : "Tout cocher"}</span>
          </div>
          <ul className="divide-y divide-line">
            {groups.map((g) => (
              <li key={g.address} className="flex items-center gap-3 px-4 py-3 hover:bg-card/60">
                <Checkbox checked={selected.has(g.address)} onChange={() => toggle(g.address)} label={`Jeter ${g.name ?? g.address}`} />
                <button onClick={() => props.onOpen(g)} className="min-w-0 flex-1 text-left">
                  <div className="flex items-center gap-2">
                    <span className="truncate font-medium">{g.name ?? g.address}</span>
                    {g.from_rule && <Badge tone="accent">ta règle</Badge>}
                  </div>
                  <div className="truncate text-xs text-ink-2">{g.address} · {g.from_rule ? "tu as demandé de jeter cet expéditeur" : "promos de plus d'un an"}</div>
                </button>
                <span className="tabular text-sm">
                  <b>{n(g.cleanup)}</b> <span className="text-ink-2">sur {n(g.total)}</span>
                </span>
              </li>
            ))}
          </ul>
        </Card>
      )}
      <div className="fixed bottom-0 left-60 right-0 z-20 border-t border-line bg-window/95 px-8 py-3 backdrop-blur">
        <div className="mx-auto flex max-w-6xl items-center gap-4">
          <span className="text-sm text-ink-2">
            <b className="tabular text-ink">{n(chosen)}</b> mails cochés
          </span>
          <div className="ml-auto">
            <Button kind="danger" onClick={props.onApply} disabled={chosen === 0 || !props.hasBackup}>
              Mettre {n(chosen)} mails en quarantaine
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
