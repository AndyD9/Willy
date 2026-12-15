import type { ReactNode } from "react";

export const isMac = /Mac/.test(navigator.userAgent);
/** Touche de commande affichée : ⌘ sur macOS, Ctrl ailleurs. */
export const MOD = isMac ? "⌘" : "Ctrl+";

/** Touche affichée. `className` ajuste sa taille quand elle est posée dans un bouton ou un champ (arrondis imbriqués). */
export function Kbd({ children, className }: { children: ReactNode; className?: string }) {
  return <kbd className={className ? `kbd ${className}` : "kbd"}>{children}</kbd>;
}
