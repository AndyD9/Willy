import { useCallback, useEffect, useState, type RefObject } from "react";
import { api, type Changes, type Session } from "../api";

/** Modifications de la session ouverte : relues à son ouverture, puis à la demande. */
export function useChanges(activeId: string | undefined, activeRef: RefObject<Session | null>) {
  const [changes, setChanges] = useState<Changes | null>(null);

  const refreshChanges = useCallback(
    (sessionId: string) => {
      // Seulement si c'est encore elle qui est ouverte.
      const show = (c: Changes | null) => activeRef.current?.id === sessionId && setChanges(c);
      api.sessionChanges(sessionId).then(show, () => show(null));
    },
    [activeRef],
  );

  useEffect(() => {
    setChanges(null);
    if (activeId) refreshChanges(activeId);
  }, [activeId, refreshChanges]);

  return { changes, refreshChanges };
}
