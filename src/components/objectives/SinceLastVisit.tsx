// Sur l'accueil de l'Assistant : les objectifs, ce qu'ils ont fait depuis ta dernière visite,
// et l'arrêt d'urgence.
import { useState } from "react";
import { STATE_LABEL, objectivesApi, unseen, wakeLabel, when, type Objective } from "./objectivesApi";

/** Lignes nouvelles montrées par objectif. */
const SHOWN = 3;

export function SinceLastVisit({ objectives, onOpen }: { objectives: Objective[]; onOpen: (sessionId: string) => void }) {
  const [failure, setFailure] = useState<string | null>(null);
  if (objectives.length === 0) return null;
  const active = objectives.some((o) => o.state === "active");
  const stop = () => {
    setFailure(null);
    objectivesApi.stopAll().catch((e) => setFailure(String(e)));
  };
  return (
    <div className="w-full max-w-xl mt-8 text-left">
      <div className="flex items-center gap-2 mb-2">
        <span className="label flex-1">Objectifs</span>
        <button className="btn btn-sm" onClick={() => objectivesApi.openMemory().catch((e) => setFailure(String(e)))} title="Le dossier ~/memoire de Willy, ouvert dans le Finder">
          Sa mémoire
        </button>
        {active && (
          <button className="btn btn-sm text-bad" onClick={stop} title="Tous les objectifs en pause, les tours de l'Assistant arrêtés, la machine en pause">
            Arrêt d'urgence
          </button>
        )}
      </div>
      {failure && <p className="mb-2 text-xs text-bad selectable">{failure}</p>}
      <ul className="rounded-lg overflow-hidden border border-line divide-y divide-line">
        {objectives.map((o) => {
          const fresh = unseen(o);
          return (
            <li key={o.session_id}>
              <button className="w-full text-left px-3 py-2 hover:bg-hover" onClick={() => onOpen(o.session_id)}>
                <div className="flex items-center gap-2 text-sm">
                  <span className={`mark ${o.state === "active" ? "bg-ok" : "bg-faint"}`} aria-hidden="true" />
                  <span className="flex-1 min-w-0 truncate">{o.goal.split("\n")[0]}</span>
                  {fresh.length > 0 && <span className="text-xs text-fg">{fresh.length} nouveau{fresh.length > 1 ? "x" : ""}</span>}
                </div>
                <div className="pl-4 text-xs text-muted">{o.state === "active" ? wakeLabel(o) : STATE_LABEL[o.state]}</div>
                {fresh.slice(-SHOWN).map((e, i) => (
                  <div key={`${e.t} ${i}`} className="pl-4 flex gap-2 text-xs leading-5">
                    <span className="shrink-0 text-faint">{when(e.t)}</span>
                    <span className="min-w-0 truncate">{e.text}</span>
                  </div>
                ))}
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
