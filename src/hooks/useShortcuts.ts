import { useEffect, useRef } from "react";
import { api, type Session } from "../api";
import { pendingPermission, type SessionView } from "../blocks";
import { isMac } from "../components/Kbd";

interface Options {
  /** Une fenêtre, une confirmation ou un renommage a la main : seul le terminal reste au clavier. */
  blocked: boolean;
  palette: boolean;
  active: Session | null;
  view: SessionView | undefined;
  editing: boolean;
  toggleTerminal: () => void;
  togglePalette: () => void;
  openSettings: () => void;
  openNewSession: () => void;
}

/** Ce qui arrive sous la touche ou sous le pointeur n'a pas été lu : répondre ne compte qu'après ce délai. */
export const READ_MS = 500;

/** Raccourcis clavier globaux (phase de capture, avant la zone de saisie). */
export function useShortcuts(o: Options) {
  // Remplacé à chaque rendu : l'écouteur, posé une seule fois, voit toujours l'état courant.
  const onKey = useRef<(e: KeyboardEvent) => void>(() => {});
  const perm = o.view && pendingPermission(o.view.blocks);
  const asked = useRef({ id: "", at: 0 });
  const id = perm?.permission?.requestId ?? "";
  if (asked.current.id !== id) asked.current = { id, at: performance.now() };
  onKey.current = (e: KeyboardEvent) => {
    const { active, view } = o;
    const mod = isMac ? e.metaKey : e.ctrlKey;
    if (e.ctrlKey && e.key === "`") {
      e.preventDefault();
      o.toggleTerminal();
      return;
    }
    if (o.blocked) return;
    if (mod && e.key.toLowerCase() === "k") {
      e.preventDefault();
      o.togglePalette();
      return;
    }
    if (o.palette) return;
    if (mod && e.key === ",") {
      e.preventDefault();
      o.openSettings();
      return;
    }
    if (mod && e.key.toLowerCase() === "n" && !e.shiftKey) {
      e.preventDefault();
      o.openNewSession();
      return;
    }
    if (!active || !view || e.isComposing) return;
    // Seulement depuis la zone de saisie vide (ou sans élément actif) : ailleurs, Entrée et Échap
    // gardent leur sens habituel.
    const t = e.target as HTMLElement;
    const free =
      t === document.body || (t instanceof HTMLTextAreaElement && t.dataset.composer !== undefined && t.value === "");
    if (!free) return;
    // Une touche restée enfoncée a déjà servi (envoyer le message, répondre à la demande d'avant).
    if (e.repeat) return;
    if (perm?.permission && (e.key === "Enter" || e.key === "Escape") && !e.shiftKey) {
      e.preventDefault();
      e.stopPropagation();
      if (performance.now() - asked.current.at < READ_MS) return;
      api.respondPermission(perm.permission.requestId, e.key === "Escape" ? "deny" : mod ? "always" : "allow");
      return;
    }
    if (e.key === "Escape" && view.running && !o.editing) {
      e.preventDefault();
      e.stopPropagation();
      api.cancelTurn(active.id);
    }
  };
  useEffect(() => {
    const h = (e: KeyboardEvent) => onKey.current(e);
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  }, []);
}
