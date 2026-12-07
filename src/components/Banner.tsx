import type { ReactNode } from "react";

/** Bandeau au-dessus de la zone de saisie. */
export function Banner({ tone, children }: { tone: "ask" | "bad" | "plain"; children: ReactNode }) {
  const cls =
    tone === "ask" ? "border-ask-line bg-ask" : tone === "bad" ? "border-bad/40 bg-bad/5" : "border-line bg-panel";
  return (
    <div role={tone === "bad" ? "alert" : "status"} className={`mb-2 rounded-lg border px-3 py-2 text-xs flex flex-wrap items-center gap-3 ${cls}`}>
      {children}
    </div>
  );
}
