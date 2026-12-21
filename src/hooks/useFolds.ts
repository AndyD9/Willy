import { useEffect, useState } from "react";
import type { Session } from "../api";

const KEY = "willy.folds";
/** Ce qui déplie la ligne « Sans dossier » : ses sessions n'ont chacune que leur projet caché. */
export const LOOSE_FOLD = "loose";

export type Folds = ReturnType<typeof useFolds>;

function read(): Record<string, boolean> {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "{}") ?? {};
  } catch {
    return {};
  }
}

/**
 * Ce qui est déplié dans la barre latérale (dossiers, salons, Assistant, sessions sans dossier), par id,
 * gardé d'un lancement à l'autre. Ouvrir une session déplie ce qui la contient ; on peut ensuite le
 * replier. `loose` : la session ouverte n'a pas de dossier.
 */
export function useFolds(active: Session | null, loose = false) {
  const [folds, setFolds] = useState(read);
  const unfold = (...ids: string[]) => setFolds((cur) => (ids.every((id) => cur[id]) ? cur : { ...cur, ...Object.fromEntries(ids.map((id) => [id, true])) }));
  useEffect(() => localStorage.setItem(KEY, JSON.stringify(folds)), [folds]);
  useEffect(() => {
    if (active) unfold(loose ? LOOSE_FOLD : active.project_id, ...(active.asked_in ? [active.asked_in] : []));
  }, [active?.id]);
  return {
    isOpen: (id: string) => !!folds[id],
    toggle: (id: string) => setFolds((cur) => ({ ...cur, [id]: !cur[id] })),
    unfold,
  };
}
