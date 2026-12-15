import { useEffect, useState } from "react";
import type { ContextUsage } from "../api";
import { Shrink } from "./icons";

const fmt = (n: number) =>
  n >= 1000 ? `${(n / 1000).toLocaleString("fr-FR", { maximumFractionDigits: 1 })}k` : n.toLocaleString("fr-FR");
const pct = (n: number, total: number) =>
  `${((n / Math.max(total, 1)) * 100).toLocaleString("fr-FR", { maximumFractionDigits: 1, minimumFractionDigits: 1 })} %`;

const PARTS: { key: keyof Pick<ContextUsage, "messages" | "summary" | "tools" | "system">; label: string; color: string }[] = [
  { key: "messages", label: "Messages", color: "var(--color-part-messages)" },
  { key: "summary", label: "Résumé", color: "var(--color-part-summary)" },
  { key: "tools", label: "Outils", color: "var(--color-part-tools)" },
  { key: "system", label: "Invite système", color: "var(--color-part-system)" },
];

function ago(t: number) {
  const min = Math.round((Date.now() - t) / 60000);
  return min < 1 ? "à l'instant" : min === 1 ? "il y a 1 minute" : `il y a ${min} minutes`;
}

/**
 * Le contexte de la session ouverte, sous la liste des sessions : la part utilisée, la jauge par
 * poste, la distance au résumé automatique, et les deux façons de faire de la place.
 */
export function ContextCard({
  usage,
  agent,
  lastCompaction,
  busy,
  onCompact,
  onContinue,
}: {
  /** null : pas encore mesuré. */
  usage: ContextUsage | null;
  /** La session est menée par cet agent CLI : il gère son contexte lui-même. */
  agent?: string;
  lastCompaction: number | null;
  busy: boolean;
  onCompact: () => void;
  /** Absent quand la session ne peut pas se continuer ailleurs (vide, ou isolée sur sa branche). */
  onContinue?: () => void;
}) {
  // Rafraîchit « il y a N minutes ».
  const [, tick] = useState(0);
  useEffect(() => {
    const id = setInterval(() => tick((n) => n + 1), 60000);
    return () => clearInterval(id);
  }, []);

  const head = (
    <div className="flex items-center justify-between">
      <h2 className="text-base font-semibold">Contexte</h2>
      {usage && !agent && (
        <button disabled={busy} onClick={onCompact} className="btn btn-sm btn-ghost absolute top-3 right-3 text-fg" title="Résumer l'historique maintenant">
          <Shrink /> Compacter
        </button>
      )}
    </div>
  );
  if (agent || !usage)
    return (
      <div className="relative card mt-3 p-5 flex flex-col gap-2">
        {head}
        <div className="text-sm text-faint">{agent ? `Géré par ${agent}.` : "Pas encore mesuré."}</div>
      </div>
    );

  const win = usage.context_window;
  const used = usage.prompt_tokens;
  const free = Math.max(win - used, 0);
  const before = Math.max(Math.round(win * usage.threshold) - used, 0);
  const ratio = used / Math.max(win, 1);
  const rows: [string, number][] = [...PARTS.filter((p) => usage[p.key] > 0).map((p): [string, number] => [p.label, usage[p.key]]), ["Espace libre", free]];

  return (
    <div className="relative card mt-3 p-5 flex flex-col gap-3">
      {head}
      <div className="flex items-baseline justify-between">
        <span className={`text-2xl font-semibold tracking-tight ${ratio > usage.threshold ? "text-warn" : ""}`}>
          {Math.round(ratio * 100)} %
        </span>
        <span className="font-mono text-xs text-muted" title={usage.estimated ? "Estimé : le serveur n'a pas encore répondu" : undefined}>
          {usage.estimated && "≈ "}
          {fmt(used)} / {fmt(win)}
        </span>
      </div>
      <div
        className="relative flex h-2 rounded-full bg-raised"
        role="meter"
        aria-label="Contexte utilisé"
        aria-valuemin={0}
        aria-valuemax={win}
        aria-valuenow={used}
      >
        <div className="flex w-full rounded-full overflow-hidden">
          {PARTS.map((p) => (
            <span key={p.key} title={p.label} style={{ width: `${(usage[p.key] / Math.max(win, 1)) * 100}%`, background: p.color }} />
          ))}
        </div>
        <span
          className="absolute -top-1 -bottom-1 w-px bg-faint"
          style={{ left: `${usage.threshold * 100}%` }}
          title={`Résumé automatique à ${Math.round(usage.threshold * 100)} %`}
        />
      </div>
      <table className="w-full text-xs">
        <thead>
          <tr className="text-faint">
            <th scope="col" className="py-1 text-left font-medium">Poste</th>
            <th scope="col" className="py-1 text-right font-medium">Tokens</th>
            <th scope="col" className="py-1 text-right font-medium w-16">Part</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(([label, n]) => (
            <tr key={label}>
              <th scope="row" className="py-1 text-left font-normal">{label}</th>
              <td className="py-1 text-right font-mono">{fmt(n)}</td>
              <td className="py-1 text-right font-mono text-muted">{pct(n, win)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <span className="text-xs text-faint" title={`Willy résume l'historique à ${Math.round(usage.threshold * 100)} % du contexte`}>
        {before > 0 ? `Résumé automatique dans ${fmt(before)} tokens` : "Résumé au prochain appel"}
        {lastCompaction && ` · dernier ${ago(lastCompaction)}`}
      </span>
      {onContinue && (
        <button
          disabled={busy}
          onClick={onContinue}
          className="btn btn-sm -mx-2 -mb-2"
          title="Résume cette session et ouvre une session neuve qui part de ce résumé, du plan et des passages épinglés : un contexte propre au lieu de résumés empilés"
        >
          Continuer dans une nouvelle session
        </button>
      )}
    </div>
  );
}
