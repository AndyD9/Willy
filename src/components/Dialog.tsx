import { useEffect, useRef, type ReactNode } from "react";
import { Cross } from "./icons";

interface Props {
  title: ReactNode;
  /** Icône ou actions à gauche du titre / à droite avant la croix. */
  icon?: ReactNode;
  actions?: ReactNode;
  /** Classes de taille de la fenêtre (largeur, hauteur). */
  size?: string;
  footer?: ReactNode;
  onClose: () => void;
  children: ReactNode;
}

/**
 * Fenêtre modale commune : fond assombri, Échap ou clic à côté pour fermer,
 * en-tête de 40 px avec la croix, pied facultatif.
 */
export function Dialog({ title, icon, actions, size = "w-160 max-h-[88vh]", footer, onClose, children }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.isComposing) return;
      e.preventDefault();
      e.stopPropagation();
      close.current();
    };
    // Phase de capture, avant les raccourcis de l'application.
    window.addEventListener("keydown", onKey, true);
    // Le focus entre dans la fenêtre, sauf si un champ l'a déjà pris.
    if (!box.current?.contains(document.activeElement)) box.current?.focus();
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  return (
    <div className="fixed inset-0 z-50 bg-black/60 flex items-center justify-center p-8" onMouseDown={onClose}>
      <div
        ref={box}
        role="dialog"
        aria-modal="true"
        tabIndex={-1}
        className={`${size} flex flex-col rounded-xl bg-bg border border-edge shadow-2xl overflow-hidden outline-none`}
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div className="h-12 shrink-0 flex items-center gap-2 pl-4 pr-2 border-b border-line">
          {icon && <span className="text-muted">{icon}</span>}
          <h2 className="text-sm font-medium tracking-tight min-w-0 truncate">{title}</h2>
          <div className="ml-auto flex items-center gap-1">
            {actions}
            <button className="btn-icon rounded-md" title="Fermer (Échap)" aria-label="Fermer" onClick={onClose}>
              <Cross />
            </button>
          </div>
        </div>
        {children}
        {footer && (
          <div className="shrink-0 flex items-center justify-end gap-2 p-2 border-t border-line">{footer}</div>
        )}
      </div>
    </div>
  );
}
