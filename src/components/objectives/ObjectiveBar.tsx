// En tête d'une conversation qui porte un objectif : son état, son prochain réveil, son budget
// du jour, et son journal de bord.
import { useEffect, useState } from "react";
import { SelectBox } from "../SelectBox";
import { BUDGETS, STATE_LABEL, objectivesApi, usedToday, wakeLabel, when, type Objective } from "./objectivesApi";

const KIND: Record<string, string> = { agent: "", reveil: "Réveil", systeme: "App", fin: "Fini" };

export function ObjectiveBar({ objective: o }: { objective: Objective }) {
  const [open, setOpen] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const run = (action: () => Promise<unknown>) => {
    setFailure(null);
    action().catch((e) => setFailure(String(e)));
  };
  // Ouvrir la conversation, c'est avoir vu son journal.
  const newest = o.log.at(-1)?.t ?? 0;
  useEffect(() => {
    if (newest > o.seen) objectivesApi.seen(o.session_id).catch(() => {});
  }, [o.session_id, newest, o.seen]);

  const budgets = BUDGETS.includes(o.budget_minutes) ? BUDGETS : [...BUDGETS, o.budget_minutes].sort((a, b) => a - b);
  return (
    <div className="shrink-0 rule-b bg-panel">
      <div className="flex items-center gap-3 px-4 h-10 text-xs">
        <span className="label">Objectif</span>
        <span className={o.state === "active" ? "text-fg" : "text-muted"}>{STATE_LABEL[o.state]}</span>
        <span className="text-muted truncate min-w-0 flex-1">{o.state === "active" ? wakeLabel(o) : ""}</span>
        <label className="flex items-center gap-1 text-muted" title="Temps de travail seul permis par jour (réveils)">
          {usedToday(o)} /
          <SelectBox
            compact
            className="h-8 rounded-sm bg-transparent text-fg hover:bg-hover"
            value={o.budget_minutes}
            onChange={(e) => run(() => objectivesApi.setBudget(o.session_id, Number(e.target.value)))}
            aria-label="Budget par jour"
          >
            {budgets.map((m) => (
              <option key={m} value={m}>
                {m} min
              </option>
            ))}
          </SelectBox>
          par jour
        </label>
        <button className="btn btn-sm" onClick={() => run(() => objectivesApi.wakeNow(o.session_id))} title="Le relancer tout de suite">
          Réveiller
        </button>
        {o.state === "active" ? (
          <button className="btn btn-sm" onClick={() => run(() => objectivesApi.setState(o.session_id, "paused"))} title="Plus de réveil tant qu'il est en pause">
            Pause
          </button>
        ) : (
          <button className="btn btn-sm" onClick={() => run(() => objectivesApi.setState(o.session_id, "active"))}>
            Reprendre
          </button>
        )}
        <button className="btn btn-sm" aria-expanded={open} onClick={() => setOpen(!open)}>
          Journal{o.log.length > 0 ? ` (${o.log.length})` : ""}
        </button>
      </div>
      {failure && <p className="px-4 pb-2 text-xs text-bad selectable">{failure}</p>}
      {open && (
        <div className="max-h-64 overflow-y-auto rule-t px-4 py-2 space-y-1">
          <p className="text-xs text-muted leading-5 selectable">{o.goal}</p>
          {o.log.length === 0 ? (
            <p className="text-xs text-faint">Rien d'écrit pour l'instant.</p>
          ) : (
            [...o.log].reverse().map((e, i) => (
              <div key={`${e.t} ${i}`} className="flex gap-3 text-xs leading-5">
                <span className="w-32 shrink-0 text-faint">{when(e.t)}</span>
                <span className="w-12 shrink-0 text-muted">{KIND[e.kind] ?? ""}</span>
                <span className="flex-1 min-w-0 selectable">{e.text}</span>
              </div>
            ))
          )}
        </div>
      )}
    </div>
  );
}
