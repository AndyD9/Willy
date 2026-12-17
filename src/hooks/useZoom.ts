import { useEffect } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { isMac } from "../components/Kbd";

const KEY = "willy.zoom";
/** Au-delà, la barre latérale ne laisse plus assez de place au fil dans la plus petite fenêtre. */
const STEPS = [0.8, 0.9, 1, 1.1, 1.25, 1.5];

/** Ce que demande cette touche, avec ⌘ (Ctrl hors Mac) : agrandir, rétrécir, ou la taille normale. */
export function zoomKey(e: Pick<KeyboardEvent, "key" | "code">): "in" | "out" | "reset" | null {
  if (e.key === "+" || e.key === "=") return "in";
  if (e.key === "-" || e.key === "_") return "out";
  // Par sa place : sur un clavier français, la touche 0 écrit « à ».
  return e.code === "Digit0" || e.code === "Numpad0" ? "reset" : null;
}

/** L'échelle suivante ; une valeur inconnue (réglage abîmé) revient à la taille normale. */
export function nextZoom(zoom: number, ask: "in" | "out" | "reset"): number {
  const at = STEPS.indexOf(zoom);
  if (ask === "reset" || at < 0) return 1;
  return STEPS[Math.min(STEPS.length - 1, Math.max(0, at + (ask === "in" ? 1 : -1)))];
}

function saved(): number {
  const zoom = Number(localStorage.getItem(KEY));
  return STEPS.includes(zoom) ? zoom : 1;
}

let applying = Promise.resolve();

/**
 * Applique l'échelle gardée, une demande après l'autre : envoyés ensemble, deux appuis rapides
 * pouvaient arriver dans le désordre. `--zoom` sert à ce qui doit suivre les boutons de la fenêtre,
 * que macOS ne grossit pas.
 */
function apply() {
  applying = applying
    .then(async () => {
      const zoom = saved();
      await getCurrentWebview().setZoom(zoom);
      document.documentElement.style.setProperty("--zoom", String(zoom));
    })
    .catch((e) => console.error("zoom", e));
}

/** ⌘+, ⌘− et ⌘0 changent la taille de toute l'interface, gardée d'un lancement à l'autre. */
export function useZoom() {
  useEffect(() => {
    if (saved() !== 1) apply();
    const onKey = (e: KeyboardEvent) => {
      if (!(isMac ? e.metaKey : e.ctrlKey) || e.altKey) return;
      const ask = zoomKey(e);
      if (!ask) return;
      e.preventDefault();
      e.stopPropagation();
      localStorage.setItem(KEY, String(nextZoom(saved(), ask)));
      apply();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);
}
