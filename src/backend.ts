// Le seul lien avec le cœur de Willy : appeler une de ses commandes, suivre ce qu'il annonce. Le
// reste de l'interface n'importe pas Tauri pour ça (backend.test.ts le vérifie) : ce qui parlera
// au cœur par un autre chemin, un téléphone par exemple, n'aura que ce fichier à remplacer.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** Appelle une commande du cœur (src-tauri/src/commands). */
export const call = <T>(command: string, args?: Record<string, unknown>) => invoke<T>(command, args);

/** Poses d'écouteurs pas encore confirmées. */
const asked = new Set<Promise<unknown>>();

/** Suit les événements `name` du cœur, jusqu'à l'appel de la fonction renvoyée. */
export function follow<T = string>(name: string, handler: (payload: T) => void): () => void {
  let stopped = false;
  const placed = listen<T>(name, ({ payload }) => {
    if (!stopped) handler(payload);
  });
  asked.add(placed);
  placed.finally(() => asked.delete(placed)).catch(() => {});
  return () => {
    stopped = true;
    placed.then((stop) => stop()).catch(() => {});
  };
}

/** Résolue quand les écouteurs déjà demandés sont en place : ce qu'on lit ensuite, ils en suivent la suite. */
export const listening = () => Promise.allSettled([...asked]);
