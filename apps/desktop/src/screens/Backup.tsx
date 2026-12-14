import { n, when, type BackupState } from "../api";
import { Badge, Button, Card, Icon, PageTitle } from "../ui";

type Props = {
  backup: BackupState | null;
  onPick: () => void;
  onBackup: () => void;
  onOpen: () => void;
};

export function BackupScreen({ backup, onPick, onBackup, onOpen }: Props) {
  const last = backup?.last ?? null;
  const location = backup?.location ?? null;
  const complete = last && last.failed === 0 && last.incomplete_folders === 0;
  return (
    <>
      <PageTitle
        title="Sauvegarde"
        subtitle="Avant de ranger quoi que ce soit, TriMail copie toute ta boîte sur ton PC. Chaque mail devient un fichier .eml (pièces jointes comprises), rangé dans les mêmes dossiers que dans Outlook. Un double-clic sur un .eml l'ouvre dans Outlook."
      />
      <div className="grid gap-4 lg:grid-cols-2">
        <Card>
          <div className="flex items-center gap-2">
            <Icon name="folder" />
            <h2 className="font-semibold">Où sont rangées les sauvegardes</h2>
          </div>
          {location ? (
            <>
              <p className="mt-3 break-all rounded-lg bg-card px-3 py-2 font-mono text-xs">{location}</p>
              <div className="mt-4 flex gap-2">
                <Button kind="secondary" small onClick={onOpen}>Ouvrir le dossier</Button>
                <Button kind="ghost" small onClick={onPick}>Choisir un autre dossier</Button>
              </div>
            </>
          ) : (
            <>
              <p className="mt-3 text-sm text-ink-2">
                Choisis un dossier sur ton PC, ou mieux, sur un disque externe. TriMail y crée un sous-dossier « TriMail - Sauvegardes ».
              </p>
              <div className="mt-4">
                <Button onClick={onPick}>Choisir le dossier</Button>
              </div>
            </>
          )}
        </Card>

        <Card>
          <div className="flex items-center gap-2">
            <Icon name="shield" />
            <h2 className="font-semibold">Dernière sauvegarde</h2>
            {last && (complete ? <Badge tone="mint">Complète</Badge> : <Badge tone="warn">Incomplète</Badge>)}
          </div>
          {last ? (
            <div className="mt-3 space-y-1 text-sm">
              <p>
                Le <b>{when(last.at)}</b> : <b className="tabular">{n(last.in_backup)}</b> mails à l'abri.
              </p>
              {last.saved > 0 && <p className="text-ink-2">{n(last.saved)} nouveaux mails copiés lors de ce passage.</p>}
              {!complete && (
                <p className="text-ink-2">
                  {n(last.failed)} mails et {n(last.incomplete_folders)} dossiers n'ont pas pu être copiés.
                  TriMail ne touchera pas à ces mails ; relance la sauvegarde pour les rattraper.
                </p>
              )}
            </div>
          ) : (
            <p className="mt-3 text-sm text-ink-2">Aucune sauvegarde pour l'instant. Tant qu'il n'y en a pas, TriMail ne range rien.</p>
          )}
          <div className="mt-4">
            <Button onClick={onBackup} disabled={!location}>
              {last ? "Mettre la sauvegarde à jour" : "Sauvegarder ma boîte"}
            </Button>
          </div>
        </Card>
      </div>

      <Card className="mt-4">
        <h2 className="font-semibold">Comment ça marche</h2>
        <ul className="mt-2 space-y-1.5 text-sm text-ink-2">
          <li>• La sauvegarde lit ta boîte sans rien y changer.</li>
          <li>• La première fois, elle copie tout : compte quelques minutes par millier de mails. Ensuite, elle n'ajoute que les nouveaux.</li>
          <li>• Tu peux fermer TriMail en cours de route : la prochaine fois, elle reprend où elle s'est arrêtée.</li>
          <li>• TriMail ne déplace jamais un mail qui n'est pas dans la sauvegarde.</li>
          <li>• Restaurer depuis TriMail arrive dans la prochaine version ; en attendant, un double-clic sur un .eml l'ouvre dans Outlook.</li>
        </ul>
      </Card>
    </>
  );
}
