import { useEffect, useState } from "react";
import type { ContextUsage, Spent } from "../api";
import { formatTokens } from "../appHelpers";
import { Shrink } from "./icons";

/** Une décimale toujours : la carte montre la part qui grandit. */
const fmt = (n: number) => formatTokens(n, 1);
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
 * Le contexte de la session ouverte, en bas de la barre latérale : la part utilisée et sa jauge par
 * poste (le détail au survol), la distance au résumé automatique, et les deux façons de faire de la
 * place. Arrondi `xl` ; le bouton Compacter, `md`, à 8 px du coin.
 */
export function ContextCard({
  usage,
  agent,
  paid,
  lastCompaction,
  busy,
  onCompact,
  onContinue,
}: {
  /** null : pas encore mesuré. */
  usage: ContextUsage | null;
  /** La session est menée par cet agent CLI : il gère son contexte lui-même. */
  agent?: string;
  /** Ce que des fournisseurs en ligne ont lu et écrit dans la session (voir `paidUse`). */
  paid: Spent[];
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

  const box = "relative flex flex-col gap-2 pl-4 pr-2 pt-2 pb-4 rounded-xl frame frame-edge bg-bg";
  const title = <h2 className="flex-1 text-sm font-semibold">Contexte</h2>;
  const total = (key: "read" | "written") => fmt(paid.reduce((n, x) => n + x[key], 0));
  const cost = paid.length > 0 && (
    <p className="pr-2 text-xs text-faint" title={paid.map((x) => `${x.model} : ${fmt(x.read)} tokens lus, ${fmt(x.written)} écrits`).join("\n")}>
      Payé à l'usage : {total("read")} lus, {total("written")} écrits
    </p>
  );
  if (agent || !usage)
    return (
      <section className={box}>
        <div className="flex items-center h-8">{title}</div>
        <p className="pr-2 text-xs text-faint">{agent ? `Géré par ${agent}.` : "Pas encore mesuré."}</p>
        {cost}
      </section>
    );

  const win = usage.context_window;
  const used = usage.prompt_tokens;
  const free = Math.max(win - used, 0);
  const before = Math.max(Math.round(win * usage.threshold) - used, 0);
  const ratio = used / Math.max(win, 1);
  const detail = [...PARTS.filter((p) => usage[p.key] > 0).map((p) => `${p.label} ${fmt(usage[p.key])} (${pct(usage[p.key], win)})`), `Espace libre ${fmt(free)}`].join("\n");

  return (
    <section className={box}>
      <div className="flex items-center gap-2 h-8">
        {title}
        <span
          className={`font-mono text-xs ${ratio > usage.threshold ? "text-warn" : "text-faint"}`}
          title={usage.estimated ? "Estimé : le serveur n'a pas encore répondu" : undefined}
        >
          {usage.estimated && "≈ "}
          {fmt(used)} / {fmt(win)}
        </span>
        <button disabled={busy} onClick={onCompact} className="btn-icon rounded-md" aria-label="Compacter" title="Résumer l'historique maintenant">
          <Shrink />
        </button>
      </div>
      <div
        className="relative flex h-1 mr-2 rounded-full bg-raised"
        role="meter"
        aria-label="Contexte utilisé"
        aria-valuemin={0}
        aria-valuemax={win}
        aria-valuenow={used}
        title={detail}
      >
        <div className="flex w-full rounded-full overflow-hidden">
          {PARTS.map((p) => (
            <span key={p.key} style={{ width: `${(usage[p.key] / Math.max(win, 1)) * 100}%`, background: p.color }} />
          ))}
        </div>
        <span
          className="absolute -top-1 -bottom-1 w-px bg-faint"
          style={{ left: `${usage.threshold * 100}%` }}
          title={`Résumé automatique à ${Math.round(usage.threshold * 100)} %`}
        />
      </div>
      <p className="pr-2 text-xs text-faint" title={`Willy résume l'historique à ${Math.round(usage.threshold * 100)} % du contexte`}>
        {before > 0 ? `Résumé automatique dans ${fmt(before)} tokens` : "Résumé au prochain appel"}
        {lastCompaction && ` · dernier ${ago(lastCompaction)}`}
      </p>
      {cost}
      {onContinue && (
        <button
          disabled={busy}
          onClick={onContinue}
          className="self-start text-xs text-muted underline underline-offset-4 hover:text-fg disabled:opacity-50"
          title="Résume cette session et ouvre une session neuve qui part de ce résumé, du plan et des passages épinglés : un contexte propre au lieu de résumés empilés"
        >
          Continuer dans une nouvelle session
        </button>
      )}
    </section>
  );
}
