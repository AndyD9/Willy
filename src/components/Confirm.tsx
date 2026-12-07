import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Dialog } from "./Dialog";

export interface ConfirmOptions {
  title: string;
  message: ReactNode;
  /** Libellé du bouton de confirmation (« OK » pour un simple message). */
  confirmLabel?: string;
  /** Action destructrice : bouton rouge. */
  danger?: boolean;
  /** Simple message, sans bouton Annuler. */
  alert?: boolean;
}

function ConfirmDialog({ opts, onDone }: { opts: ConfirmOptions; onDone: (ok: boolean) => void }) {
  const ok = useRef<HTMLButtonElement>(null);
  // Entrée confirme : le bouton principal a le focus.
  useEffect(() => ok.current?.focus(), []);
  return (
    <Dialog
      title={opts.title}
      size="w-112"
      onClose={() => onDone(false)}
      footer={
        <>
          {!opts.alert && (
            <button className="btn" onClick={() => onDone(false)}>
              Annuler
            </button>
          )}
          <button
            ref={ok}
            className={opts.danger ? "btn border-bad/60 text-bad hover:text-bad hover:bg-bad/10" : "btn btn-primary"}
            onClick={() => onDone(true)}
          >
            {opts.confirmLabel ?? (opts.alert ? "OK" : "Confirmer")}
          </button>
        </>
      }
    >
      <div className="px-4 py-4 text-xs leading-5 text-muted selectable">{opts.message}</div>
    </Dialog>
  );
}

/**
 * Confirmation et messages dans le style de l'app, à la place de confirm() et alert().
 * Renvoie la fonction qui ouvre la fenêtre (une promesse du choix) et l'élément à afficher.
 */
export function useConfirm(): [(o: ConfirmOptions) => Promise<boolean>, ReactNode] {
  const [state, setState] = useState<{ opts: ConfirmOptions; resolve: (ok: boolean) => void } | null>(null);
  const ask = useCallback(
    (opts: ConfirmOptions) => new Promise<boolean>((resolve) => setState({ opts, resolve })),
    [],
  );
  const node = state && (
    <ConfirmDialog
      opts={state.opts}
      onDone={(ok) => {
        state.resolve(ok);
        setState(null);
      }}
    />
  );
  return [ask, node];
}
