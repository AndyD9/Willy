import { useEffect, useRef, type RefObject } from "react";

/** Ferme un menu ouvert : Échap, ou un clic en dehors de `box`, qui contient aussi le bouton qui l'ouvre. */
export function useDismiss(open: boolean, box: RefObject<HTMLElement | null>, onClose: () => void) {
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // Sinon Échap interromprait aussi le tour en cours.
      e.preventDefault();
      e.stopPropagation();
      close.current();
    };
    const onPointer = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) close.current();
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onPointer, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", onPointer, true);
    };
  }, [open, box]);
}
