import { useEffect, useId, useRef, useState, type ReactNode } from "react";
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

/** Les fenêtres ouvertes, la dernière au-dessus : elle seule entend le clavier. */
const stack: HTMLElement[] = [];

const FOCUSABLE = 'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex="0"]';

/** Tab tourne dans la fenêtre : ce qui est dessous ne s'atteint pas. */
function keepInside(box: HTMLElement, e: KeyboardEvent) {
  const all = [...box.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => el.offsetParent);
  const [first, last] = [all[0], all.at(-1)];
  const at = document.activeElement;
  const out = !box.contains(at) || at === (e.shiftKey ? first : last) || (e.shiftKey && at === box);
  if (!out || !first) return;
  e.preventDefault();
  (e.shiftKey ? last : first)?.focus();
}

/**
 * Fenêtre modale commune : fond assombri, Échap ou clic à côté pour fermer,
 * en-tête de 40 px avec la croix, pied facultatif.
 */
export function Dialog({ title, icon, actions, size = "w-160 max-h-[88vh]", footer, onClose, children }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  const name = useId();
  /** Ce qui avait le focus avant elle, et le reprend après. Lu avant qu'un champ de la fenêtre ne le prenne. */
  const [before] = useState(() => document.activeElement);

  useEffect(() => {
    const own = box.current!;
    stack.push(own);
    const onKey = (e: KeyboardEvent) => {
      if (stack.at(-1) !== own) return;
      if (e.key === "Tab") return keepInside(own, e);
      if (e.key !== "Escape" || e.isComposing) return;
      e.preventDefault();
      e.stopPropagation();
      close.current();
    };
    // Phase de capture, avant les raccourcis de l'application.
    window.addEventListener("keydown", onKey, true);
    // Le focus entre dans la fenêtre, sauf si un champ l'a déjà pris.
    if (!box.current?.contains(document.activeElement)) box.current?.focus();
    return () => {
      window.removeEventListener("keydown", onKey, true);
      stack.splice(stack.indexOf(own), 1);
      if (before instanceof HTMLElement && before.isConnected && document.activeElement === document.body) before.focus();
    };
  }, []);

  return (
    <div className="fixed inset-0 z-50 bg-black/60 flex items-center justify-center p-8" onMouseDown={onClose}>
      <div
        ref={box}
        role="dialog"
        aria-modal="true"
        aria-labelledby={name}
        tabIndex={-1}
        className={`${size} flex flex-col rounded-xl bg-bg ring ring-edge shadow-2xl overflow-hidden outline-none`}
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div className="h-12 shrink-0 flex items-center gap-2 pl-4 pr-2 rule-b">
          {icon && <span className="text-muted">{icon}</span>}
          <h2 id={name} className="text-sm font-medium tracking-tight min-w-0 truncate">{title}</h2>
          <div className="ml-auto flex items-center gap-1">
            {actions}
            <button className="btn-icon rounded-md" title="Fermer (Échap)" aria-label="Fermer" onClick={onClose}>
              <Cross />
            </button>
          </div>
        </div>
        {children}
        {footer && (
          <div className="shrink-0 flex items-center justify-end gap-2 p-2 rule-t">{footer}</div>
        )}
      </div>
    </div>
  );
}
