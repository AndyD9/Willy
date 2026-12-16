import type { MouseEvent as ReactMouseEvent } from "react";

/** 1rem en px. */
export const rem = () => parseFloat(getComputedStyle(document.documentElement).fontSize);

/** Une longueur en px, en rem et sur la grille de 4px. */
export const toRem = (px: number) => Math.round((px / rem()) * 4) / 4;

/**
 * Glisser le bord gauche (`x`) ou haut (`y`) d'un panneau : `onResize` reçoit sa nouvelle taille en
 * rem. On part de la taille affichée, que le CSS borne, et non de celle demandée.
 */
export function dragEdge(ev: ReactMouseEvent, axis: "x" | "y", onResize: (rem: number) => void) {
  ev.preventDefault();
  const at = (e: { clientX: number; clientY: number }) => (axis === "x" ? e.clientX : e.clientY);
  const from = at(ev);
  const panel = ev.currentTarget.parentElement!.getBoundingClientRect();
  const size = axis === "x" ? panel.width : panel.height;
  const move = (m: MouseEvent) => onResize(toRem(size + from - at(m)));
  const up = () => {
    window.removeEventListener("mousemove", move);
    window.removeEventListener("mouseup", up);
  };
  window.addEventListener("mousemove", move);
  window.addEventListener("mouseup", up);
}
