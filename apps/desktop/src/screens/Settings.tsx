import { CATEGORY_LABELS, n, when, type Account, type BackupState, type Batch, type Rule, type Target, type UpdateInfo } from "../api";
import { Button, Card, Icon, PageTitle } from "../ui";

type Props = {
  accounts: Account[];
  account: Account | null;
  backup: BackupState | null;
  rules: Rule[];
  history: Batch[];
  onConnect: () => void;
  onPick: () => void;
  onForget: (sender: string) => void;
  onUndo: (b: Batch) => void;
  version: string;
  update: UpdateInfo | null;
  checking: boolean;
  onCheck: () => void;
  onInstall: () => void;
};

function describe(target: Target): string {
  switch (target.kind) {
    case "keep":
      return "Ne pas toucher";
    case "trash":
      return "À jeter (quarantaine)";
    case "category":
      return CATEGORY_LABELS[target.value];
    case "folder":
      return `Dossier « ${target.value} »`;
  }
}

export function SettingsScreen(props: Props) {
  return (
    <>
      <PageTitle title="Paramètres" subtitle="Tes comptes, le dossier de sauvegarde, les règles que TriMail a apprises de tes corrections, et l'historique des rangements." />
      <div className="grid gap-4 lg:grid-cols-2">
        <Card className="lg:col-span-2">
          <div className="flex flex-wrap items-center gap-3">
            <div className="min-w-0 flex-1">
              <h2 className="font-semibold">Mises à jour</h2>
              <p className="mt-1 text-sm text-ink-2">
                {props.update
                  ? `TriMail ${props.update.version} est disponible (tu as la ${props.update.current}).`
                  : `Tu as TriMail ${props.version || "…"}. TriMail vérifie à chaque démarrage s'il existe une nouvelle version signée.`}
              </p>
            </div>
            {props.update ? (
              <Button onClick={props.onInstall}>Mettre à jour</Button>
            ) : (
              <Button kind="secondary" small onClick={props.onCheck} disabled={props.checking}>
                {props.checking ? "Vérification…" : "Vérifier maintenant"}
              </Button>
            )}
          </div>
        </Card>
        <Card>
          <h2 className="font-semibold">Comptes</h2>
          <ul className="mt-3 space-y-2">
            {props.accounts.map((a) => (
              <li key={a.id} className="flex items-center gap-3 rounded-xl bg-card px-3 py-2 text-sm">
                <Icon name="mail" className="size-4 text-ink-2" />
                <span className="flex-1 truncate">{a.label || "Compte Microsoft"}</span>
                <span className="text-xs text-ink-2">Microsoft{a.id === props.account?.id ? " · actif" : ""}</span>
              </li>
            ))}
            {props.accounts.length === 0 && <li className="text-sm text-ink-2">Aucun compte connecté.</li>}
          </ul>
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <Button kind="secondary" small onClick={props.onConnect}>Connecter un compte Microsoft</Button>
            <span className="text-xs text-ink-2">Gmail : bientôt.</span>
          </div>
        </Card>

        <Card>
          <h2 className="font-semibold">Dossier de sauvegarde</h2>
          <p className="mt-3 break-all rounded-lg bg-card px-3 py-2 font-mono text-xs">
            {props.backup?.settings.backup_dir ?? "Pas encore choisi"}
          </p>
          <div className="mt-3">
            <Button kind="secondary" small onClick={props.onPick}>
              {props.backup?.settings.backup_dir ? "Changer de dossier" : "Choisir le dossier"}
            </Button>
          </div>
          <p className="mt-2 text-xs text-ink-2">
            Changer de dossier ne déplace pas l'ancienne sauvegarde : la prochaine repartira de zéro dans le nouveau.
          </p>
        </Card>

        <Card>
          <h2 className="font-semibold">Mes règles <span className="tabular text-ink-2">({n(props.rules.length)})</span></h2>
          <p className="mt-1 text-xs text-ink-2">Chaque correction devient une règle. Elle passe avant mes suppositions, à chaque analyse.</p>
          <ul className="mt-3 max-h-96 space-y-2 overflow-y-auto">
            {[...props.rules].reverse().map((r) => (
              <li key={r.sender} className="flex items-center gap-3 rounded-xl bg-card px-3 py-2 text-sm">
                <div className="min-w-0 flex-1">
                  <div className="truncate font-medium">{r.sender}</div>
                  <div className="truncate text-xs text-ink-2">{describe(r.target)}</div>
                </div>
                <Button kind="ghost" small onClick={() => props.onForget(r.sender)}>Oublier</Button>
              </li>
            ))}
            {props.rules.length === 0 && <li className="text-sm text-ink-2">Aucune règle pour l'instant.</li>}
          </ul>
        </Card>

        <Card>
          <h2 className="font-semibold">Historique <span className="tabular text-ink-2">({n(props.history.length)})</span></h2>
          <p className="mt-1 text-xs text-ink-2">Chaque rangement peut être annulé, le plus récent d'abord.</p>
          <ul className="mt-3 max-h-96 space-y-2 overflow-y-auto">
            {[...props.history].reverse().map((b) => (
              <li key={b.at} className="flex items-center gap-3 rounded-xl bg-card px-3 py-2 text-sm">
                <div className="min-w-0 flex-1">
                  <div className="font-medium">{when(b.at)}</div>
                  <div className="tabular text-xs text-ink-2">
                    {n(b.moved)} mails {b.kind === "jeter" ? "mis en quarantaine" : "rangés"}
                  </div>
                </div>
                <Button kind="ghost" small onClick={() => props.onUndo(b)}>Annuler</Button>
              </li>
            ))}
            {props.history.length === 0 && <li className="text-sm text-ink-2">Rien n'a encore été rangé.</li>}
          </ul>
        </Card>
      </div>
    </>
  );
}
