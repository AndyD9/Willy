// Classes et petits éléments partagés par les sections des réglages.
import type { ReactNode } from "react";

export const field = "field";
export const label = "block text-xs text-muted mb-2";
export const pill = "inline-flex items-center gap-2 h-7 pl-1 pr-3 rounded border border-ok-line bg-ok/5 text-fg";

/** Pastille verte cochée, comme dans la maquette. */
export function CheckDot() {
  return (
    <svg viewBox="0 0 24 24" className="size-5 shrink-0" aria-hidden="true">
      <circle cx="12" cy="12" r="10" fill="var(--color-ok-strong)" />
      <path d="M7.5 12.5l3 3 6-6.5" fill="none" stroke="var(--color-ok-ink)" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

/** Titre de section : plus marqué que les libellés de champ. */
export function SectionTitle({ children, hint }: { children: ReactNode; hint?: ReactNode }) {
  return (
    <div>
      <h3 className="section-title">{children}</h3>
      {hint && <p className="mt-1 text-xs text-faint leading-5">{hint}</p>}
    </div>
  );
}
