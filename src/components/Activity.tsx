import { useEffect, useState } from "react";
import type { Activity } from "../blocks";
import { TOOL_LABELS } from "./transcript/tools";

const k = (n: number) =>
  n >= 1000 ? `${(n / 1000).toLocaleString("fr-FR", { maximumFractionDigits: 1 })} k` : String(n);

function duration(ms: number) {
  const s = Math.floor(ms / 1000);
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, "0")}`;
}

/**
 * Ce que fait le modèle en ce moment : lecture du prompt (avec l'avancement que donne
 * llama.cpp), réflexion, rédaction ou outil, et depuis combien de temps.
 */
export function ActivityLine({ activity }: { activity: Activity }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, []);

  const elapsed = Math.max(now - activity.since, 0);
  const p = activity.progress;
  // Part du prompt à calculer (sans ce qui vient du cache).
  const toRead = p ? Math.max(p.total - p.cache, 1) : 0;
  const read = p ? Math.min(Math.max(p.processed - p.cache, 0), toRead) : 0;
  const ratio = p ? read / toRead : 0;
  // Vitesse estimée : ~4 caractères par token.
  const speed = elapsed > 1500 && activity.chars > 0 ? Math.round(activity.chars / 4 / (elapsed / 1000)) : null;

  let label: string;
  switch (activity.phase) {
    case "prompt":
      label = "Lecture du prompt";
      break;
    case "thinking":
      label = "Réflexion";
      break;
    case "writing":
      label = "Rédaction";
      break;
    case "tool":
      label = TOOL_LABELS[activity.tool ?? ""] ?? activity.tool ?? "Outil";
      break;
    case "compacting":
      label = "Résumé du contexte";
      break;
  }

  return (
    <div className="mt-4 pl-8 flex items-center gap-3 h-6 text-xs text-muted" role="status" aria-live="polite">
      <span className="flex gap-1 shrink-0">
        {[0, 1, 2].map((i) => (
          <span
            key={i}
            className="size-2 rounded-full bg-accent dot-pulse"
            style={{ animationDelay: `${i * 0.18}s` }}
          />
        ))}
      </span>
      <span className="text-fg">
        {activity.sub && <span className="text-faint">Sous-agent · </span>}
        {label}
      </span>
      {activity.phase === "prompt" && p && p.total > 0 && (
        <>
          <span className="w-24 h-1 rounded bg-hover overflow-hidden shrink-0">
            <span className="block h-full bg-accent" style={{ width: `${Math.round(ratio * 100)}%` }} />
          </span>
          <span className="font-mono text-faint">
            {Math.round(ratio * 100)} % · {k(read)} / {k(toRead)} tokens à lire
            {p.cache > 0 && ` · ${k(p.cache)} repris du cache`}
          </span>
        </>
      )}
      {(activity.phase === "thinking" || activity.phase === "writing") && speed != null && (
        <span className="font-mono text-faint" title="Estimation d'après le texte reçu">
          ≈ {speed} tok/s
        </span>
      )}
      <span className="font-mono text-faint">{duration(elapsed)}</span>
    </div>
  );
}
