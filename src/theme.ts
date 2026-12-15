/**
 * Thème clair ou sombre. Le choix (Clair, Sombre, Système) est gardé dans le navigateur de
 * l'application ; `data-theme` sur <html> porte toujours le thème effectif, « light » ou « dark »,
 * et index.css ne connaît que ces deux valeurs.
 */

export type ThemeChoice = "system" | "light" | "dark";

const KEY = "willy.theme";
const dark = window.matchMedia("(prefers-color-scheme: dark)");
const listeners = new Set<() => void>();

export function themeChoice(): ThemeChoice {
  const v = localStorage.getItem(KEY);
  return v === "light" || v === "dark" ? v : "system";
}

/** Thème affiché pour ce choix. */
function resolve(choice: ThemeChoice): "light" | "dark" {
  return choice === "system" ? (dark.matches ? "dark" : "light") : choice;
}

function apply() {
  const theme = resolve(themeChoice());
  if (document.documentElement.dataset.theme === theme) return;
  document.documentElement.dataset.theme = theme;
  listeners.forEach((f) => f());
}

export function setThemeChoice(choice: ThemeChoice) {
  if (choice === "system") localStorage.removeItem(KEY);
  else localStorage.setItem(KEY, choice);
  apply();
}

/** Appelé à chaque changement du thème effectif (pour ce qui lit les couleurs depuis le JS). */
export function onThemeChange(f: () => void): () => void {
  listeners.add(f);
  return () => listeners.delete(f);
}

apply();
dark.addEventListener("change", apply);
