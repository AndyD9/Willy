import { useCallback, useEffect, useRef, useState } from "react";
import { follow } from "../backend";
import { api, type CanvasOverview } from "../api";

/** Relecture du canevas tant qu'il est affiché : un cadre modifié hors de Willy (éditeur, commande) apparaît aussi. */
const POLL_MS = 2000;

/**
 * Canevas de design de la session ouverte. Relus quand l'agent dessine (signal « canvas », qui
 * appelle aussi `onDrawn` pour ouvrir le panneau), et régulièrement tant que le panneau est affiché.
 */
export function useCanvas(sessionId: string | undefined, open: boolean, onDrawn: () => void) {
  const [overview, setOverview] = useState<CanvasOverview | null>(null);
  const last = useRef("");
  const drawn = useRef(onDrawn);
  drawn.current = onDrawn;

  const shown = useRef(sessionId);
  shown.current = sessionId;

  const reload = useCallback(() => {
    if (!sessionId) return;
    api.canvasList(sessionId).then(
      (o) => {
        // Une autre session s'est ouverte pendant la lecture.
        if (shown.current !== sessionId) return;
        // Rien de changé : pas de nouvel objet, qui ferait tout redessiner (et oublier un glissé en cours).
        const text = JSON.stringify(o);
        if (text === last.current) return;
        last.current = text;
        setOverview(o);
      },
      () => {},
    );
  }, [sessionId]);

  useEffect(() => {
    last.current = "";
    setOverview(null);
    reload();
    return follow("canvas", (id) => {
      if (id !== sessionId) return;
      reload();
      drawn.current();
    });
  }, [sessionId, reload]);

  useEffect(() => {
    if (!open) return;
    const timer = setInterval(reload, POLL_MS);
    return () => clearInterval(timer);
  }, [open, reload]);

  return { overview, reload };
}
