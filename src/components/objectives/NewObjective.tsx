// Fenêtre « Nouvel objectif » : le but, et le temps que Willy peut y passer seul chaque jour.
import { useState } from "react";
import type { Session } from "../../api";
import { Dialog } from "../Dialog";
import { field } from "../settings/fields";
import { BUDGETS, objectivesApi } from "./objectivesApi";

export function NewObjective({ onClose, onCreated }: { onClose: () => void; onCreated: (s: Session) => void }) {
  const [goal, setGoal] = useState("");
  const [budget, setBudget] = useState(60);
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const create = () => {
    setBusy(true);
    setFailure(null);
    objectivesApi.create(goal, budget).then(onCreated, (e) => {
      setFailure(String(e));
      setBusy(false);
    });
  };
  return (
    <Dialog
      title="Nouvel objectif"
      size="w-128"
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose}>
            Annuler
          </button>
          <button className="btn btn-primary" disabled={busy || !goal.trim()} onClick={create}>
            Lancer
          </button>
        </>
      }
    >
      <div className="p-4 space-y-3">
        <p className="text-xs text-muted leading-5">
          Un travail que Willy mène seul, dans sa machine, sur la durée : il se programme ses prochains passages et tient
          un journal de bord. Il te demande avant tout ce qui sortirait en ton nom.
        </p>
        <textarea
          autoFocus
          className={`${field} h-24 py-2 resize-none`}
          placeholder="Ex. : surveille les annonces de vélos cargo d'occasion près de Lyon et fais-m'en un résumé chaque lundi."
          value={goal}
          onChange={(e) => setGoal(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && goal.trim()) create();
          }}
        />
        <label className="flex items-center gap-2 text-xs text-muted">
          Temps de travail seul, au plus, par jour :
          <select className={`${field} w-auto`} value={budget} onChange={(e) => setBudget(Number(e.target.value))}>
            {BUDGETS.map((m) => (
              <option key={m} value={m}>
                {m} min
              </option>
            ))}
          </select>
        </label>
        {failure && <p className="text-xs text-bad selectable">{failure}</p>}
      </div>
    </Dialog>
  );
}
