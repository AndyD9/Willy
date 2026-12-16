import { useCallback, useRef, useState } from "react";
import { api } from "../api";
import { listening } from "../backend";
import { SessionViews } from "../sessionViews";

/**
 * Vues des sessions, modifiées sur place par les événements (rapide pendant le streaming) ;
 * `rerender` force le rendu, au plus une fois par image.
 */
export function useSessionViews() {
  const [, setTick] = useState(0);
  const frame = useRef<number | null>(null);
  const rerender = useCallback(() => {
    if (frame.current != null) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = null;
      setTick((t) => t + 1);
    });
  }, []);
  const [threads] = useState(
    () =>
      new SessionViews(async (id) => {
        // Les événements d'abord : ce qui arrive pendant la lecture n'est pas perdu.
        await listening();
        return api.getSessionData(id);
      }, rerender),
  );
  const views = useRef(threads.map);
  return { views, threads, rerender };
}
