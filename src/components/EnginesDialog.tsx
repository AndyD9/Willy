import { useState } from "react";
import type { AgentInfo, Engine } from "../api";
import { Dialog } from "./Dialog";

const LOCAL = "";
const key = (e: Engine) => e ?? LOCAL;

/**
 * Choix des moteurs d'une comparaison : la prochaine demande part chez chacun, dans sa session
 * isolée. `chosen` : la comparaison déjà préparée, s'il y en a une.
 */
export function EnginesDialog(p: {
  /** Modèle local des réglages ; vide s'il n'y en a pas. */
  localModel: string;
  /** Agents CLI installés qui conversent dans le fil. */
  agents: AgentInfo[];
  chosen: Engine[] | null;
  /** Les moteurs à comparer, ou null pour y renoncer. */
  onChoose: (engines: Engine[] | null) => void;
  onClose: () => void;
}) {
  const all: Engine[] = [...(p.localModel ? [null] : []), ...p.agents.map((a) => a.id)];
  const [picked, setPicked] = useState(() => new Set((p.chosen ?? all).map(key)));
  const engines = all.filter((e) => picked.has(key(e)));
  const toggle = (e: Engine) =>
    setPicked((cur) => {
      const next = new Set(cur);
      if (!next.delete(key(e))) next.add(key(e));
      return next;
    });
  return (
    <Dialog
      title="Comparer plusieurs moteurs"
      size="w-112"
      onClose={p.onClose}
      footer={
        <>
          {p.chosen && (
            <button className="btn mr-auto" onClick={() => p.onChoose(null)}>
              Ne plus comparer
            </button>
          )}
          <button className="btn" onClick={p.onClose}>
            Annuler
          </button>
          <button className="btn btn-primary" disabled={engines.length < 2} onClick={() => p.onChoose(engines)}>
            Comparer {engines.length >= 2 ? `${engines.length} moteurs` : ""}
          </button>
        </>
      }
    >
      <div className="px-4 py-4 flex flex-col gap-3">
        <p className="text-xs leading-5 text-muted">
          Ta prochaine demande partira en même temps chez chaque moteur coché. Chacun travaille dans sa session isolée, sur
          sa propre branche git, sans toucher à ton dossier. Tu compares ensuite, et tu gardes le meilleur travail.
        </p>
        {all.map((e) => {
          const agent = p.agents.find((a) => a.id === e);
          return (
            <label key={key(e)} className="flex items-start gap-2 text-xs cursor-pointer">
              <input type="checkbox" className="mt-1" checked={picked.has(key(e))} onChange={() => toggle(e)} />
              <span>
                {agent ? agent.name : "Willy"}
                <span className="block text-faint leading-5">
                  {agent ? "Agent CLI, sur ton abonnement" : <span className="font-mono">{p.localModel}</span>}
                </span>
              </span>
            </label>
          );
        })}
        {!p.localModel && <p className="text-xs leading-5 text-faint">Aucun modèle local choisi : ouvre les réglages pour l'ajouter.</p>}
      </div>
    </Dialog>
  );
}
