import { useEffect, useState } from "react";
import { api } from "../api";
import { approxTokens } from "../appHelpers";
import { Dialog } from "./Dialog";
import { Spinner } from "./icons";

/** Corriger le dernier résumé du contexte : c'est ce que le modèle lit à la place des messages résumés. */
export function SummaryDialog({ sessionId, onSaved, onClose }: { sessionId: string; onSaved: () => void; onClose: () => void }) {
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    api.summaryText(sessionId).then((t) => setText(t ?? ""), (e) => setError(String(e)));
  }, [sessionId]);

  async function save() {
    if (text === null) return;
    setSaving(true);
    try {
      await api.editSummary(sessionId, text);
      onSaved();
      onClose();
    } catch (e) {
      setError(String(e));
      setSaving(false);
    }
  }

  return (
    <Dialog
      title="Corriger le résumé"
      size="w-full max-w-3xl h-full max-h-[80vh]"
      onClose={onClose}
      footer={
        <>
          <span className="flex-1 min-w-0 pl-2 text-xs text-bad truncate">{error}</span>
          {text !== null && <span className="text-xs font-mono text-faint">{approxTokens(text.length)}</span>}
          <button className="btn btn-ghost" onClick={onClose}>
            Annuler
          </button>
          <button className="btn btn-primary" disabled={text === null || !text.trim() || saving} onClick={save}>
            Enregistrer
          </button>
        </>
      }
    >
      <div className="flex-1 min-h-0 flex flex-col gap-2 p-4">
        <p className="text-xs text-muted">
          Le modèle ne voit plus les messages résumés, seulement ce texte. Corrige ce qui est faux, ajoute ce qui manque. Le plan,
          les fichiers modifiés et les passages épinglés sont ajoutés à part par Willy.
        </p>
        {text === null ? (
          <div className="flex items-center gap-2 text-xs text-muted">{!error && <><Spinner /> Lecture du résumé…</>}</div>
        ) : (
          <textarea
            className="flex-1 min-h-0 w-full resize-none bg-bg rounded-lg border border-line p-3 text-xs font-mono selectable"
            aria-label="Texte du résumé"
            value={text}
            onChange={(e) => setText(e.target.value)}
            autoFocus
          />
        )}
      </div>
    </Dialog>
  );
}
