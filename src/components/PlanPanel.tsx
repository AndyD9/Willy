import { useState } from "react";
import type { TodoItem } from "../api";
import { Chevron, ListCheck } from "./icons";

interface Props {
  items: TodoItem[];
  usage?: { prompt: number; window: number } | null;
  /** "side" : colonne de droite (fenêtres larges) ; "inline" : au-dessus de la zone de saisie. */
  variant?: "side" | "inline";
}

function StatusIcon({ status }: { status: TodoItem["status"] }) {
  if (status === "completed")
    return (
      <svg viewBox="0 0 24 24" className="size-5 shrink-0" aria-hidden="true">
        <circle cx="12" cy="12" r="11" fill="#22c55e" />
        <path d="M7 12.5l3 3 7-7" fill="none" stroke="#0d2a17" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    );
  if (status === "in_progress")
    return (
      <svg viewBox="0 0 24 24" className="size-5 shrink-0" aria-hidden="true">
        <circle cx="12" cy="12" r="9.5" fill="none" stroke="var(--color-accent)" strokeWidth="3" />
        <circle cx="12" cy="12" r="3.5" fill="var(--color-accent)" className="dot-pulse" />
      </svg>
    );
  return (
    <svg viewBox="0 0 24 24" className="size-5 shrink-0" aria-hidden="true">
      <circle cx="12" cy="12" r="9.5" fill="none" stroke="#4a4a4a" strokeWidth="2" />
    </svg>
  );
}

function Steps({ items }: { items: TodoItem[] }) {
  return (
    <ul className="space-y-3">
      {items.map((it, i) => (
        <li key={i} className="flex items-start gap-3 text-sm">
          <StatusIcon status={it.status} />
          <span className={it.status === "in_progress" ? "text-fg" : "text-muted"}>{it.content}</span>
        </li>
      ))}
    </ul>
  );
}

function ContextMeter({ usage }: { usage: { prompt: number; window: number } }) {
  const ratio = Math.min(usage.prompt / usage.window, 1);
  return (
    <div className="space-y-2" title="Tokens envoyés au modèle lors du dernier appel / taille du contexte">
      <div className="flex items-center text-sm text-muted">
        Contexte
        <span className="ml-auto font-mono text-xs text-faint">
          {usage.prompt.toLocaleString("fr-FR")} / {usage.window.toLocaleString("fr-FR")}
        </span>
      </div>
      <div className="h-2 rounded bg-hover overflow-hidden">
        <div
          className={`h-full rounded ${ratio > 0.85 ? "bg-warn" : "bg-accent"}`}
          style={{ width: `${Math.max(ratio * 100, 1)}%` }}
        />
      </div>
    </div>
  );
}

export function PlanPanel({ items, usage, variant = "inline" }: Props) {
  const [open, setOpen] = useState(true);
  const done = items.filter((i) => i.status === "completed").length;

  if (variant === "side") {
    if (items.length === 0 && !usage) return null;
    return (
      <aside className="hidden lg:flex w-72 shrink-0 flex-col gap-5 border-l border-line px-5 py-6 overflow-y-auto">
        {items.length > 0 && (
          <>
            <div className="flex items-center gap-2">
              <span className="flex items-center gap-2 h-8 px-3 rounded border border-line text-sm text-fg">
                <ListCheck className="text-muted" />
                Plan
              </span>
              <span className="font-mono text-xs text-faint">
                {done}/{items.length}
              </span>
            </div>
            <Steps items={items} />
          </>
        )}
        {usage && (
          <div className={items.length > 0 ? "border-t border-line pt-5" : ""}>
            <ContextMeter usage={usage} />
          </div>
        )}
      </aside>
    );
  }

  if (items.length === 0) return null;
  const current = items.find((i) => i.status === "in_progress");
  return (
    <div className="rounded-lg border border-line bg-panel mb-2">
      <button className="w-full flex items-center gap-2 px-4 py-3 text-sm" onClick={() => setOpen(!open)}>
        <ListCheck className="text-muted" />
        <span className="font-medium">Plan</span>
        <span className="font-mono text-xs text-faint">
          {done}/{items.length}
        </span>
        {!open && current && <span className="text-muted truncate">· {current.content}</span>}
        <Chevron open={open} className="ml-auto text-faint" />
      </button>
      {open && (
        <div className="px-4 pb-4">
          <Steps items={items} />
        </div>
      )}
    </div>
  );
}
