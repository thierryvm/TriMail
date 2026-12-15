import { useEffect, useState } from "react";
import { api, dateTime, errorText, n, size, type Account, type MailView, type MessageText } from "../api";
import { Button, Icon } from "../ui";

type Props = {
  account: Account;
  id: string;
  /** "3 / 12" when the reader walks through a list. */
  position?: { index: number; total: number };
  onPrev?: () => void;
  onNext?: () => void;
  onBack: () => void;
  backLabel?: string;
};

// The mail lives in a frame with no script and no network (ADR 0015):
// the Rust side already removed scripts, links and remote pictures, and
// this policy refuses any load the cleaning might have missed.
const FRAME_HEAD =
  `<meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'">` +
  `<style>html{background:#fff}body{margin:16px;color:#1f2328;font:14px/1.55 "Segoe UI",system-ui,sans-serif;overflow-wrap:anywhere}` +
  `img{max-width:100%;height:auto}table{max-width:100%!important}a{color:#1d4ed8;text-decoration:underline dotted;cursor:default}</style>`;

const frameDoc = (html: string) => `<!doctype html><html><head>${FRAME_HEAD}</head><body>${html}</body></html>`;

/** One mail, read inside TriMail: layout kept, nothing loaded from outside. */
export function MailReader({ account, id, position, onPrev, onNext, onBack, backLabel = "Retour à la liste" }: Props) {
  const [mail, setMail] = useState<MailView | null>(null);
  const [text, setText] = useState<MessageText | null>(null);
  const [plain, setPlain] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setMail(null);
    setText(null);
    setError(null);
    api
      .readMail(account.id, id)
      .then((m) => live && setMail(m))
      .catch(async (e) => {
        // A mail too big for the reader still opens as plain text.
        try {
          const t = await api.openMessage(account.id, id);
          if (live) {
            setText(t);
            setPlain(true);
          }
        } catch {
          if (live) setError(errorText(e));
        }
      });
    return () => {
      live = false;
    };
  }, [account.id, id]);

  useEffect(() => {
    if (!plain || text) return;
    api.openMessage(account.id, id).then(setText).catch((e) => setError(errorText(e)));
  }, [plain, text, account.id, id]);

  useEffect(() => {
    const keys = (e: KeyboardEvent) => {
      if (e.key === "ArrowLeft" && onPrev) onPrev();
      if (e.key === "ArrowRight" && onNext) onNext();
    };
    document.addEventListener("keydown", keys);
    return () => document.removeEventListener("keydown", keys);
  }, [onPrev, onNext]);

  const head = mail ?? text;
  const outlook = async () => {
    if (!mail?.web_link) return;
    try {
      await api.openInOutlook(mail.web_link);
    } catch (e) {
      setError(errorText(e));
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="border-b border-line px-5 py-3">
        <div className="flex flex-wrap items-center gap-2">
          <Button kind="ghost" small onClick={onBack}>
            <Icon name="left" className="size-4" /> {backLabel}
          </Button>
          {position && (
            <div className="flex items-center gap-1">
              <Button kind="ghost" small onClick={onPrev} disabled={!onPrev} title="Mail précédent (←)">
                ‹
              </Button>
              <span className="tabular text-xs text-ink-2">
                {n(position.index + 1)} / {n(position.total)}
              </span>
              <Button kind="ghost" small onClick={onNext} disabled={!onNext} title="Mail suivant (→)">
                ›
              </Button>
            </div>
          )}
          <div className="ml-auto flex items-center gap-2">
            <Button kind="secondary" small onClick={() => setPlain(!plain)} disabled={!mail} title="Basculer entre la mise en page et le texte seul">
              {plain ? "Mise en page" : "Texte seul"}
            </Button>
            {mail?.web_link && (
              <Button kind="secondary" small onClick={outlook} title="Ouvre ce mail dans Outlook, dans ton navigateur">
                <Icon name="external" className="size-4" /> Ouvrir dans Outlook
              </Button>
            )}
          </div>
        </div>
        {head && (
          <>
            <h3 className="mt-3 text-base font-semibold">{head.subject || "(sans objet)"}</h3>
            <p className="mt-1 text-sm">
              <span className="font-medium">{head.from_name || head.from}</span>{" "}
              <span className="font-mono text-xs text-ink-2">&lt;{head.from}&gt;</span>
            </p>
            <p className="text-xs text-ink-2">
              {dateTime(head.received)}
              {head.to.length > 0 && <> · à {head.to.join(", ")}</>}
              {mail && mail.cc.length > 0 && <> · copie {mail.cc.join(", ")}</>}
            </p>
            {mail && mail.attachments.length > 0 && (
              <div className="mt-2 flex flex-wrap gap-1.5">
                {mail.attachments.map((a, i) => (
                  <span key={i} className="inline-flex items-center gap-1 rounded-md bg-field px-2 py-0.5 text-xs text-ink-2" title="Pièce jointe : ouvre le mail dans Outlook pour la télécharger">
                    <Icon name="clip" className="size-3.5" /> {a.name} · {size(a.size)}
                  </span>
                ))}
              </div>
            )}
          </>
        )}
      </div>
      {mail && !plain && (
        <p className="flex items-center gap-2 border-b border-line bg-field/60 px-5 py-1.5 text-xs text-ink-2">
          <Icon name="lock" className="size-3.5 shrink-0" />
          <span>
            Aperçu protégé : rien n'est chargé depuis internet
            {mail.blocked.images > 0 && <>, {n(mail.blocked.images)} image{mail.blocked.images > 1 ? "s" : ""} bloquée{mail.blocked.images > 1 ? "s" : ""}</>}
            {mail.blocked.links > 0 && <>, {n(mail.blocked.links)} lien{mail.blocked.links > 1 ? "s" : ""} désactivé{mail.blocked.links > 1 ? "s" : ""}</>}
            . {mail.web_link ? "Pour cliquer ou voir les images, ouvre-le dans Outlook." : ""}
          </span>
        </p>
      )}
      {error && <p className="border-b border-line px-5 py-2 text-sm text-danger">{error}</p>}
      {!head && !error && <p className="px-5 py-6 text-sm text-ink-2">Ouverture du mail…</p>}
      {mail && !plain && (
        <iframe
          title="Contenu du mail"
          sandbox=""
          referrerPolicy="no-referrer"
          srcDoc={frameDoc(mail.html)}
          className="min-h-0 w-full flex-1 bg-white"
        />
      )}
      {plain && text && (
        <pre className="min-h-0 flex-1 overflow-y-auto whitespace-pre-wrap break-words px-5 py-4 font-sans text-sm leading-relaxed">
          {text.body || "(message vide)"}
        </pre>
      )}
      {plain && !text && !error && <p className="px-5 py-6 text-sm text-ink-2">Chargement du texte…</p>}
    </div>
  );
}
