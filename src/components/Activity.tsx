import { useEffect, useState } from "react";
import type { Activity } from "../blocks";
import { Dots } from "./Dots";
import { toolLabel } from "./transcript/tools";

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
      label = activity.tool ? toolLabel(activity.tool) : "Outil";
      break;
    case "compacting":
      label = "Résumé du contexte";
      break;
  }

  // L'avancement ne s'affiche que s'il reste à lire ; les chiffres sont au survol.
  const reading = activity.phase === "prompt" && p != null && p.total > 0;
  const detail = [
    reading && `${k(read)} / ${k(toRead)} tokens à lire`,
    reading && p.cache > 0 && `${k(p.cache)} repris du cache`,
    (activity.phase === "thinking" || activity.phase === "writing") && speed != null && `≈ ${speed} tokens par seconde, d'après le texte reçu`,
  ].filter(Boolean);

  return (
    <div className="mt-4 pl-10 flex items-center gap-3 h-6 text-xs text-muted whitespace-nowrap" role="status" aria-live="polite" title={detail.join(" · ") || undefined}>
      <Dots />
      <span className="truncate">
        {activity.sub && "Sous-agent · "}
        {label}
        {reading && ratio < 1 && ` ${Math.round(ratio * 100)} %`}
      </span>
      <span className="font-mono text-faint">{duration(elapsed)}</span>
    </div>
  );
}
