import { Button, Icon } from "../ui";

/** Shown when no backup exists: the apply buttons stay disabled. */
export function BackupGate({ onGo }: { onGo: () => void }) {
  return (
    <div className="mb-4 flex items-center gap-3 rounded-xl bg-amber-500/10 px-4 py-3 text-sm ring-1 ring-amber-500/30">
      <Icon name="shield" className="size-5 shrink-0 text-amber-600" />
      <span className="flex-1">
        Fais d'abord une sauvegarde de ta boîte : tant qu'elle n'existe pas, TriMail ne déplace rien.
      </span>
      <Button small onClick={onGo}>Aller à la sauvegarde</Button>
    </div>
  );
}
