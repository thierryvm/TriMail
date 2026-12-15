import { n, when, type Account, type Applied, type BackupState, type Batch, type PlanView } from "../api";
import type { Page } from "../App";
import { Button, Card, Empty, Icon, Logo } from "../ui";

type Props = {
  accounts: Account[] | null;
  account: Account | null;
  backup: BackupState | null;
  plan: PlanView | null;
  lastResult: { result: Applied; undone: boolean; quarantined?: boolean } | null;
  lastBatch: Batch | undefined;
  onConnect: () => void;
  onGo: (p: Page) => void;
  onAnalyse: () => void;
  onUndo: (b: Batch) => void;
};

export function Home(props: Props) {
  const { account, backup, plan } = props;
  if (props.accounts === null) return <p className="text-ink-2">Chargement…</p>;
  if (!account) {
    return (
      <div className="flex flex-col items-center pt-20 text-center">
        <Logo size={64} />
        <h1 className="mt-6 text-3xl font-bold tracking-tight">Bienvenue dans TriMail</h1>
        <p className="mt-3 max-w-md text-ink-2">
          Connecte ta boîte Hotmail. Ton mot de passe reste chez Microsoft : TriMail ne le voit jamais.
        </p>
        <div className="mt-8">
          <Button onClick={props.onConnect}>Connecter ma boîte Hotmail</Button>
        </div>
      </div>
    );
  }

  const dirChosen = Boolean(backup?.location);
  const saved = Boolean(backup?.last && backup.last.in_backup > 0);
  const steps: { done: boolean; title: string; text: string; action: React.ReactNode }[] = [
    {
      done: dirChosen,
      title: "Choisir où ranger la sauvegarde",
      text: dirChosen ? (backup?.location ?? "") : "Un dossier sur ton PC ou un disque externe.",
      action: <Button kind={dirChosen ? "secondary" : "primary"} small onClick={() => props.onGo("backup")}>{dirChosen ? "Changer" : "Choisir"}</Button>,
    },
    {
      done: saved,
      title: "Sauvegarder toute la boîte",
      text: saved && backup?.last
        ? `${n(backup.last.in_backup)} mails à l'abri, le ${when(backup.last.at)}.`
        : "Chaque mail copié en .eml sur ton PC, avant de toucher à quoi que ce soit.",
      action: <Button kind={saved ? "secondary" : "primary"} small disabled={!dirChosen} onClick={() => props.onGo("backup")}>{saved ? "Mettre à jour" : "Sauvegarder"}</Button>,
    },
    {
      done: Boolean(plan),
      title: "Analyser la boîte",
      text: plan
        ? `${n(plan.analysed)} mails lus dans ${n(plan.folders)} dossiers${plan.read_at ? `, le ${when(plan.read_at)}` : ""}.${
            plan.new_mails === null ? "" : ` ${n(plan.new_mails)} nouveau${plan.new_mails > 1 ? "x" : ""} depuis la fois d'avant.`
          }`
        : "Je lis chaque dossier et je prépare un plan complet.",
      action: <Button kind={plan ? "secondary" : "primary"} small onClick={props.onAnalyse}>{plan ? "Chercher les nouveaux" : "Analyser"}</Button>,
    },
    {
      done: false,
      title: "Vérifier et appliquer le plan",
      text: plan
        ? `${n(plan.move_count)} mails à ranger, ${n(plan.cleanup_count)} à jeter. Tu coches ce que tu valides.`
        : "Tu coches ce que tu valides ; rien n'est coché d'office.",
      action: <Button kind="primary" small disabled={!plan} onClick={() => props.onGo("sort")}>Voir le plan</Button>,
    },
  ];
  const next = steps.findIndex((s) => !s.done);

  return (
    <div>
      <h1 className="text-2xl font-bold tracking-tight">Bonjour Thierry 👋</h1>
      <p className="mt-1 text-sm text-ink-2">Voici où en est ta boîte. Suis les étapes dans l'ordre : la sauvegarde d'abord, toujours.</p>

      {props.lastResult && (
        <Card className="mt-5 border-l-4 border-mint">
          <h2 className="font-semibold">{props.lastResult.undone ? "Rangement annulé" : "C'est fait !"}</h2>
          <p className="mt-1 text-sm text-ink-2">
            <b className="tabular text-ink">{n(props.lastResult.result.moved)}</b> mails{" "}
            {props.lastResult.undone ? "remis à leur place" : props.lastResult.quarantined ? "mis en quarantaine" : "déplacés dans Outlook"}.
            {props.lastResult.quarantined && !props.lastResult.undone && (
              <> Ils sont dans le dossier « TriMail – Quarantaine » d'Outlook. Rien n'est supprimé : tu les vois, les remets ou vides la quarantaine depuis l'écran Quarantaine.</>
            )}
            {props.lastResult.result.created.length > 0 && <> Dossiers créés : {props.lastResult.result.created.join(", ")}.</>}
            {props.lastResult.result.skipped > 0 && <> {n(props.lastResult.result.skipped)} avaient déjà bougé ailleurs.</>}
            {props.lastResult.result.not_saved > 0 && (
              <> {n(props.lastResult.result.not_saved)} n'étaient pas encore sauvegardés : je n'y ai pas touché.</>
            )}
            {props.lastResult.result.waiting > 0 && <> {n(props.lastResult.result.waiting)} attendent qu'Outlook réponde.</>}
          </p>
          {!props.lastResult.undone && props.lastBatch && (
            <div className="mt-3 flex gap-2">
              {props.lastResult.quarantined && (
                <Button small onClick={() => props.onGo("quarantine")}>
                  Voir la quarantaine
                </Button>
              )}
              <Button kind="secondary" small onClick={() => props.lastBatch && props.onUndo(props.lastBatch)}>
                Annuler ce rangement
              </Button>
            </div>
          )}
        </Card>
      )}

      <ol className="mt-5 space-y-3">
        {steps.map((s, i) => (
          <li key={s.title}>
            <Card className={`flex items-center gap-4 ${i === next ? "ring-2 ring-accent" : ""}`}>
              <div
                className={`grid size-9 shrink-0 place-items-center rounded-full text-sm font-bold ${
                  s.done ? "bg-mint-soft text-mint-text" : i === next ? "bg-accent text-white" : "bg-field text-ink-2"
                }`}
              >
                {s.done ? <Icon name="check" className="size-4" /> : i + 1}
              </div>
              <div className="min-w-0 flex-1">
                <div className="font-semibold">{s.title}</div>
                <div className="truncate text-sm text-ink-2">{s.text}</div>
              </div>
              {s.action}
            </Card>
          </li>
        ))}
      </ol>

      {plan && plan.by_category.length > 0 && (
        <Card className="mt-5">
          <h2 className="font-semibold">Ce que contient ta boîte</h2>
          <div className="mt-3 grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-4">
            {plan.by_category.map((c) => (
              <div key={c.category} className="rounded-xl bg-card px-3 py-2">
                <div className="tabular text-lg font-semibold">{n(c.count)}</div>
                <div className="text-xs text-ink-2">{c.label}</div>
              </div>
            ))}
          </div>
        </Card>
      )}
      {!plan && <Empty icon="sort" title="Pas encore d'analyse">Lance l'analyse quand ta sauvegarde est faite.</Empty>}
    </div>
  );
}
