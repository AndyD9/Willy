// Classes et petits éléments partagés par les sections des réglages.
import type { ReactNode } from "react";

export const field = "field";
export const label = "block text-xs text-muted mb-2";
export const pill = "inline-flex items-center gap-2 h-7 pl-1 pr-3 border border-ok/40 bg-ok/5 text-fg";

/** Carré vert coché. */
export function CheckDot() {
  return (
    <svg viewBox="0 0 24 24" className="size-5 shrink-0" aria-hidden="true">
      <rect x="2" y="2" width="20" height="20" fill="var(--color-ok)" />
      <path d="M7.5 12.5l3 3 6-6.5" fill="none" stroke="var(--color-bg)" strokeWidth="2.4" strokeLinecap="square" />
    </svg>
  );
}

/** Titre de section : plus marqué que les libellés de champ. */
export function SectionTitle({ children, hint }: { children: ReactNode; hint?: ReactNode }) {
  return (
    <div>
      <h3 className="label">{children}</h3>
      {hint && <p className="mt-1 text-xs text-faint leading-5">{hint}</p>}
    </div>
  );
}

/** Où ranger ce qu'on ajoute (skill, connecteur) : pour tous les projets, ou pour celui qui est ouvert. */
export function ScopeToggle({ global, onChange }: { global: boolean; onChange: (global: boolean) => void }) {
  return (
    <div className="flex items-center gap-2 text-xs text-muted">
      Pour
      <div className="flex">
        <button className={`btn btn-sm ${global ? "btn-on" : ""}`} aria-pressed={global} onClick={() => onChange(true)}>
          tous les projets
        </button>
        <button className={`btn btn-sm -ml-px ${global ? "" : "btn-on"}`} aria-pressed={!global} onClick={() => onChange(false)}>
          ce projet
        </button>
      </div>
    </div>
  );
}
