import { useCallback, useRef, useState } from "react";
import type { SessionView } from "../blocks";

/**
 * Vues des sessions, modifiées sur place par les événements (rapide pendant le streaming) ;
 * `rerender` force le rendu, au plus une fois par image.
 */
export function useSessionViews() {
  const [, setTick] = useState(0);
  const views = useRef(new Map<string, SessionView>());
  const frame = useRef<number | null>(null);
  const rerender = useCallback(() => {
    if (frame.current != null) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = null;
      setTick((t) => t + 1);
    });
  }, []);
  return { views, rerender };
}
