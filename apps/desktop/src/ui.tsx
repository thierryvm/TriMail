// Small building blocks shared by every screen (tokens of ADR 0002).
import type { ReactNode } from "react";
import { n, type Progress } from "./api";

export function Logo({ size = 28 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 48 48" aria-hidden="true">
      <rect width="48" height="48" rx="11" fill="var(--accent)" />
      <path d="M11 16h26v18H11z" fill="none" stroke="#fff" strokeWidth="3" strokeLinejoin="round" />
      <path d="M11 16l13 9 13-9" fill="none" stroke="#fff" strokeWidth="3" strokeLinejoin="round" />
    </svg>
  );
}

const PATHS: Record<string, string> = {
  home: "M3 10.5 12 3l9 7.5V20a1 1 0 0 1-1 1h-5v-6h-6v6H4a1 1 0 0 1-1-1z",
  tree: "M4 4h6v4H4zM4 16h6v4H4zM14 10h6v4h-6zM7 8v8M7 12h7",
  shield: "M12 3 4 6v6c0 5 3.5 8 8 9 4.5-1 8-4 8-9V6z M9 12l2 2 4-4",
  sort: "M4 6h16M4 12h10M4 18h6M17 14l3 3-3 3",
  trash: "M5 7h14M10 7V4h4v3M6 7l1 13h10l1-13",
  gear: "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19 12a7 7 0 0 0-.1-1.2l2-1.6-2-3.4-2.4 1a7 7 0 0 0-2-1.2L14 3h-4l-.5 2.6a7 7 0 0 0-2 1.2l-2.4-1-2 3.4 2 1.6A7 7 0 0 0 5 12c0 .4 0 .8.1 1.2l-2 1.6 2 3.4 2.4-1a7 7 0 0 0 2 1.2L10 21h4l.5-2.6a7 7 0 0 0 2-1.2l2.4 1 2-3.4-2-1.6c.1-.4.1-.8.1-1.2z",
  folder: "M3 6a1 1 0 0 1 1-1h5l2 2h9a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z",
  mail: "M3 6h18v12H3zM3 6l9 7 9-7",
  close: "M6 6l12 12M18 6 6 18",
  check: "M5 12l5 5 9-10",
  chevron: "M9 6l6 6-6 6",
  search: "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM20 20l-4-4",
  box: "M3 7l9-4 9 4v10l-9 4-9-4zM3 7l9 4 9-4M12 11v10",
  undo: "M9 14 4 9l5-5M4 9h11a5 5 0 0 1 0 10h-3",
  eye: "M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12zM12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
  lock: "M6 11h12v9H6zM8 11V8a4 4 0 0 1 8 0v3",
  external: "M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5",
  clip: "M20 11.5 12 19.5a5 5 0 0 1-7-7l8.5-8.5a3.3 3.3 0 0 1 4.7 4.7L9.7 17.2a1.7 1.7 0 0 1-2.4-2.4L15 7",
  left: "M15 6l-6 6 6 6",
};

export function Icon({ name, className = "size-5" }: { name: keyof typeof PATHS | string; className?: string }) {
  return (
    <svg
      viewBox="0 0 24 24"
      className={className}
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={PATHS[name] ?? ""} />
    </svg>
  );
}

type ButtonProps = {
  onClick?: () => void;
  children: ReactNode;
  disabled?: boolean;
  title?: string;
  kind?: "primary" | "secondary" | "ghost" | "danger";
  small?: boolean;
};

export function Button({ onClick, children, disabled, title, kind = "primary", small }: ButtonProps) {
  const look = {
    primary: "bg-accent text-white shadow-sm hover:brightness-110",
    secondary: "bg-field text-ink hover:bg-selected",
    ghost: "text-accent-text hover:bg-accent-soft",
    danger: "bg-danger text-white shadow-sm hover:brightness-110",
  }[kind];
  return (
    <button
      onClick={onClick}
      disabled={disabled}
      title={title}
      className={`inline-flex items-center justify-center gap-2 rounded-xl font-semibold transition disabled:cursor-not-allowed disabled:opacity-40 ${
        small ? "min-h-8 px-3 text-sm" : "min-h-10 px-4"
      } ${look}`}
    >
      {children}
    </button>
  );
}

export function Card({ children, className = "", flush }: { children: ReactNode; className?: string; flush?: boolean }) {
  return (
    <section className={`rounded-2xl bg-window ring-1 ring-line ${flush ? "" : "p-5"} ${className}`}>{children}</section>
  );
}

export function PageTitle({ title, subtitle, actions }: { title: string; subtitle?: ReactNode; actions?: ReactNode }) {
  return (
    <header className="mb-5 flex flex-wrap items-end gap-4">
      <div className="min-w-0 flex-1">
        <h1 className="text-2xl font-bold tracking-tight">{title}</h1>
        {subtitle && <p className="mt-1 max-w-3xl text-sm text-ink-2">{subtitle}</p>}
      </div>
      {actions && <div className="flex shrink-0 gap-2">{actions}</div>}
    </header>
  );
}

export function Badge({ tone = "neutral", children }: { tone?: "neutral" | "mint" | "accent" | "danger" | "warn"; children: ReactNode }) {
  const look = {
    neutral: "bg-field text-ink-2",
    mint: "bg-mint-soft text-mint-text",
    accent: "bg-accent-soft text-accent-text",
    danger: "bg-danger/10 text-danger",
    warn: "bg-amber-500/15 text-amber-700 dark:text-amber-300",
  }[tone];
  return <span className={`inline-flex items-center gap-1 rounded-md px-2 py-0.5 text-xs font-medium ${look}`}>{children}</span>;
}

export function Bar({ progress }: { progress: Progress | null }) {
  const pct = progress && progress.total > 0 ? Math.min(100, Math.round((progress.done / progress.total) * 100)) : null;
  return (
    <div>
      <div className="h-2 overflow-hidden rounded-full bg-field">
        <div
          className={`h-full rounded-full bg-accent transition-all ${pct === null ? "w-1/3 animate-pulse" : ""}`}
          style={pct === null ? undefined : { width: `${pct}%` }}
        />
      </div>
      <div className="mt-2 flex justify-between text-xs text-ink-2">
        <span className="truncate">{progress?.step || "Ça démarre…"}</span>
        {pct !== null && progress && (
          <span className="tabular shrink-0 pl-3">
            {n(progress.done)} / {n(progress.total)} · {pct} %
          </span>
        )}
      </div>
    </div>
  );
}

export function Empty({ icon, title, children }: { icon: string; title: string; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-center px-6 py-16 text-center">
      <div className="grid size-14 place-items-center rounded-2xl bg-accent-soft text-accent-text">
        <Icon name={icon} className="size-7" />
      </div>
      <h2 className="mt-4 text-lg font-semibold">{title}</h2>
      {children && <div className="mt-2 max-w-md text-sm text-ink-2">{children}</div>}
    </div>
  );
}

export function Checkbox({ checked, onChange, label, disabled }: { checked: boolean; onChange: () => void; label: string; disabled?: boolean }) {
  return (
    <input
      type="checkbox"
      aria-label={label}
      className="size-[18px] shrink-0 cursor-pointer accent-[var(--accent)] disabled:cursor-default disabled:opacity-30"
      checked={checked}
      disabled={disabled}
      onChange={onChange}
    />
  );
}
