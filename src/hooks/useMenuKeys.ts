import { useEffect, type RefObject } from "react";

/**
 * Un menu au clavier : flèches, Début et Fin passent d'une ligne à l'autre. Ouvert au clavier, la
 * première est choisie ; fermé, le bouton qui l'avait ouvert reprend le focus.
 */
export function useMenuKeys(open: boolean, menu: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const el = menu.current;
    if (!open || !el) return;
    const opener = document.activeElement as HTMLElement | null;
    const items = () => [...el.querySelectorAll<HTMLElement>('[role^="menuitem"]:not(:disabled)')];
    if (opener?.matches(":focus-visible")) items()[0]?.focus();
    const onKey = (e: KeyboardEvent) => {
      const list = items();
      const at = list.indexOf(document.activeElement as HTMLElement);
      const to = { ArrowDown: at + 1, ArrowUp: at < 0 ? -1 : at - 1, Home: 0, End: -1 }[e.key];
      if (to === undefined || !list.length) return;
      e.preventDefault();
      list.at(to % list.length)?.focus();
    };
    el.addEventListener("keydown", onKey);
    return () => {
      el.removeEventListener("keydown", onKey);
      if (document.activeElement === document.body) opener?.focus();
    };
  }, [open, menu]);
}
