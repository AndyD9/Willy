import { useState } from "react";
import type { TodoItem } from "../api";
import { Chevron, ListCheck } from "./icons";

interface Props {
  items: TodoItem[];
}

function StatusIcon({ status }: { status: TodoItem["status"] }) {
  if (status === "completed")
    return (
      <svg viewBox="0 0 24 24" className="size-4 shrink-0" aria-hidden="true">
        <circle cx="12" cy="12" r="11" fill="var(--color-ok-strong)" />
        <path d="M7 12.5l3 3 7-7" fill="none" stroke="var(--color-ok-ink)" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    );
  if (status === "in_progress")
    return (
      <svg viewBox="0 0 24 24" className="size-4 shrink-0" aria-hidden="true">
        <circle cx="12" cy="12" r="9.5" fill="none" stroke="var(--color-accent)" strokeWidth="3" />
        <circle cx="12" cy="12" r="3.5" fill="var(--color-accent)" className="dot-pulse" />
      </svg>
    );
  return (
    <svg viewBox="0 0 24 24" className="size-4 shrink-0" aria-hidden="true">
      <circle cx="12" cy="12" r="9.5" fill="none" stroke="var(--color-ring)" strokeWidth="2" />
    </svg>
  );
}

export function Steps({ items, onSkip }: { items: TodoItem[]; onSkip?: (index: number) => void }) {
  const [asked, setAsked] = useState<Set<number>>(new Set());
  return (
    <ul className="space-y-2">
      {items.map((it, i) => (
        <li key={i} className="group flex items-start gap-2 text-xs leading-5">
          <span className="h-5 flex items-center">
            <StatusIcon status={it.status} />
          </span>
          <span
            className={
              it.status === "in_progress" ? "text-fg" : it.status === "skipped" ? "text-faint line-through" : "text-muted"
            }
          >
            {it.content}
          </span>
          {onSkip && it.status === "pending" && (
            <button
              className={`btn btn-sm btn-ghost ml-auto shrink-0 ${asked.has(i) ? "" : "hidden group-hover:inline-flex focus-visible:inline-flex"}`}
              disabled={asked.has(i)}
              title="L'orchestrateur ne lancera pas cette étape"
              onClick={() => {
                onSkip(i);
                setAsked(new Set(asked).add(i));
              }}
            >
              {asked.has(i) ? "Passée" : "Passer"}
            </button>
          )}
        </li>
      ))}
    </ul>
  );
}

/** Plan au-dessus de la zone de saisie, quand la fenêtre est trop étroite pour la barre de droite. */
export function PlanPanel({ items }: Props) {
  const [open, setOpen] = useState(true);
  const done = items.filter((i) => i.status === "completed").length;

  if (items.length === 0) return null;
  const current = items.find((i) => i.status === "in_progress");
  return (
    <div className="rounded-lg border border-line bg-panel mb-2">
      <button className="w-full flex items-center gap-2 px-3 h-8 text-xs rounded-lg" aria-expanded={open} onClick={() => setOpen(!open)}>
        <ListCheck className="text-muted" />
        <span className="font-medium">Plan</span>
        <span className="font-mono text-faint">
          {done}/{items.length}
        </span>
        {!open && current && <span className="text-muted truncate">· {current.content}</span>}
        <Chevron open={open} className="ml-auto text-faint" />
      </button>
      {open && (
        <div className="px-3 pb-3">
          <Steps items={items} />
        </div>
      )}
    </div>
  );
}
