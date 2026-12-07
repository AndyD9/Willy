import type { ReactNode } from "react";

export const isMac = /Mac/.test(navigator.userAgent);
/** Touche de commande affichée : ⌘ sur macOS, Ctrl ailleurs. */
export const MOD = isMac ? "⌘" : "Ctrl+";

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="kbd">{children}</kbd>;
}
