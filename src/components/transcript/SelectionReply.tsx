// « Répondre » au-dessus d'un passage sélectionné dans une réponse : il part en citation dans la
// zone de saisie, pour que le modèle sache de quel point on parle.
import { useEffect, useState } from "react";
import { Reply } from "../icons";

/** Marque, dans le fil, le texte qu'on peut citer. */
export const QUOTABLE = "data-quotable";

const quotable = (n: Node | null) => (n instanceof Element ? n : n?.parentElement)?.closest(`[${QUOTABLE}]`) ?? null;

export function SelectionReply({ onQuote }: { onQuote: (text: string) => void }) {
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
  return (
    <button
      className="btn btn-sm fixed z-30 -translate-x-1/2 -translate-y-full -mt-2 bg-raised text-fg shadow-2xl"
      style={{ left: at.x, top: at.y }}
      title="Citer ce passage dans ton prochain message"
      // La sélection doit survivre au clic.
      onMouseDown={(e) => e.preventDefault()}
      onClick={() => {
        onQuote(at.text);
        document.getSelection()?.removeAllRanges();
        setAt(null);
      }}
    >
      <Reply className="w-3 h-3" /> Répondre
    </button>
  );
}
