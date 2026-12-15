import { useEffect, useRef, useState } from "react";
import { replayLoss } from "../appHelpers";
import type { Replay } from "../hooks/useReplay";
import { Dialog } from "./Dialog";
import { RestoreChoice } from "./RestoreChoice";
import { RestoreDialog } from "./RestoreDialog";

/**
 * Avant de rejouer un message : ce qui sera retiré du fil, les fichiers à remettre ou non dans
 * leur état d'avant, et la variante dans une nouvelle session qui garde celle-ci entière.
 */
export function ReplayDialog(p: {
  replay: Replay;
  onConfirm: (restore: boolean) => void;
  /** Absent quand la session ne se reprend pas ailleurs (session isolée). */
  onFork?: () => void;
  onClose: () => void;
}) {
  const { block, back, restorable, sessionId } = p.replay;
  const [restore, setRestore] = useState(false);
  const [preview, setPreview] = useState(false);
  const ok = useRef<HTMLButtonElement>(null);
  // Entrée confirme : le bouton principal a le focus, à l'ouverture comme au retour de l'aperçu.
  useEffect(() => {
    if (!preview) ok.current?.focus();
  }, [preview]);

  if (preview) return <RestoreDialog sessionId={sessionId} expected={block.text} back={back} onClose={() => setPreview(false)} />;

  return (
    <Dialog
      title={back === 0 ? "Rejouer ton dernier message ?" : "Rejouer ce message ?"}
      size="w-128"
      onClose={p.onClose}
      footer={
        <>
          <button className="btn" onClick={p.onClose}>
            Annuler
          </button>
          {p.onFork && (
            <button
              className="btn"
              title="Ouvre une session neuve qui reprend la conversation jusqu'à ce message et l'y renvoie. Celle-ci reste entière ; les fichiers ne bougent pas."
              onClick={p.onFork}
            >
              Dans une nouvelle session
            </button>
          )}
          <button ref={ok} className="btn btn-danger" onClick={() => p.onConfirm(restore)}>
            Rejouer ici
          </button>
        </>
      }
    >
      <div className="px-4 py-4 space-y-3 text-xs leading-5 text-muted">
        <div className="rounded-lg border border-line bg-raised px-3 py-2 text-fg whitespace-pre-wrap line-clamp-4 selectable">
          {block.text || block.attachments.join(", ")}
        </div>
        <p>
          {replayLoss(back)} Le message repart tel quel{block.attachments.length > 0 && ", avec ses pièces jointes"}.
          {restorable.length === 0 && " Les fichiers déjà modifiés restent tels quels."}
        </p>
        {restorable.length > 0 && (
          <RestoreChoice restorable={restorable} restore={restore} onRestore={setRestore} onPreview={() => setPreview(true)} />
        )}
      </div>
    </Dialog>
  );
}
