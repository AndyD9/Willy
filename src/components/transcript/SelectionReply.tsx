// Au-dessus d'un passage sélectionné dans le fil : « Répondre » le cite dans la zone de saisie,
// pour que le modèle sache de quel point on parle ; « Épingler » le garde mot pour mot dans chaque
// résumé du contexte.
import { useEffect, useState } from "react";
import { Pin, Reply } from "../icons";

/** Marque, dans le fil, le texte qu'on peut citer ou épingler. */
export const QUOTABLE = "data-quotable";

const quotable = (n: Node | null) => (n instanceof Element ? n : n?.parentElement)?.closest(`[${QUOTABLE}]`) ?? null;

/** `onPin` absent : la session n'a pas de résumés où garder le passage (agent CLI). */
export function SelectionReply({ onQuote, onPin }: { onQuote: (text: string) => void; onPin?: (text: string) => void }) {
  const [at, setAt] = useState<{ x: number; y: number; text: string } | null>(null);

  useEffect(() => {
    // Affiché une fois la sélection posée (souris relâchée, ou clavier), pas pendant qu'elle bouge.
    function show() {
      const sel = document.getSelection();
      const text = sel?.toString().trim() ?? "";
      const from = quotable(sel?.anchorNode ?? null);
      if (!sel || sel.isCollapsed || !text || !from || from !== quotable(sel.focusNode)) return setAt(null);
      const r = sel.getRangeAt(0).getBoundingClientRect();
      setAt({ x: r.left + r.width / 2, y: r.top, text });
    }
    const hide = () => setAt(null);
    const hideIfEmpty = () => document.getSelection()?.isCollapsed !== false && hide();
    document.addEventListener("mouseup", show);
    document.addEventListener("keyup", show);
    document.addEventListener("selectionchange", hideIfEmpty);
    // Le bouton est en position fixe : il ne suivrait pas le texte qui défile.
    window.addEventListener("scroll", hide, true);
    return () => {
      document.removeEventListener("mouseup", show);
      document.removeEventListener("keyup", show);
      document.removeEventListener("selectionchange", hideIfEmpty);
      window.removeEventListener("scroll", hide, true);
    };
  }, []);

  if (!at) return null;
  const run = (act: (text: string) => void) => () => {
    act(at.text);
    document.getSelection()?.removeAllRanges();
    setAt(null);
  };
  return (
    <div
      className="fixed z-30 flex -translate-x-1/2 -translate-y-full -mt-2 bg-raised shadow-2xl"
      style={{ left: at.x, top: at.y }}
      // La sélection doit survivre au clic.
      onMouseDown={(e) => e.preventDefault()}
    >
      <button className="btn btn-sm text-fg" title="Citer ce passage dans ton prochain message" onClick={run(onQuote)}>
        <Reply className="w-3 h-3" /> Répondre
      </button>
      {onPin && (
        <button
          className="btn btn-sm text-fg -ml-px"
          title="Garder ce passage mot pour mot dans chaque résumé du contexte"
          onClick={run(onPin)}
        >
          <Pin className="w-3 h-3" /> Épingler
        </button>
      )}
    </div>
  );
}
