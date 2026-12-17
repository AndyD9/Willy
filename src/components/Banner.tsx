import type { ReactNode } from "react";

/** Bandeau au-dessus de la zone de saisie. Arrondis imbriqués : boutons `btn-sm` (`sm`) à 8 px du bord, d'où `lg` ;
 *  les textes (span) prennent 4 px de plus. */
export function Banner({ tone, children }: { tone: "ask" | "bad" | "plain"; children: ReactNode }) {
  const cls =
    tone === "ask" ? "frame-line-strong bg-panel" : tone === "bad" ? "frame-bad/40 bg-bad/5" : "frame-line bg-panel";
  return (
    <div role={tone === "bad" ? "alert" : "status"} className={`mb-2 rounded-lg frame p-2 text-xs flex flex-wrap items-center gap-3 [&>span]:px-1 ${cls}`}>
      {children}
    </div>
  );
}
