import type { ReactNode } from "react";

/** A centred dialog with a title, a body and its buttons. */
export function Modal({ title, children, actions, onClose }: { title: string; children: ReactNode; actions: ReactNode; onClose: () => void }) {
  return (
    <div
      className="fixed inset-0 z-50 grid place-items-center bg-black/30 p-6 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div className="flex max-h-[85vh] w-[min(640px,92vw)] flex-col rounded-2xl bg-window shadow-xl ring-1 ring-line">
        <h2 className="border-b border-line px-6 py-4 text-lg font-semibold">{title}</h2>
        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-4 text-sm">{children}</div>
        <div className="flex justify-end gap-2 border-t border-line px-6 py-3">{actions}</div>
      </div>
    </div>
  );
}
