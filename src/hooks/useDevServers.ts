import { useEffect, useState } from "react";
import { follow } from "../backend";
import { api, type DevServer } from "../api";

/** Serveurs lancés par l'agent dans la session ouverte : relus à son ouverture et à chaque changement signalé. */
export function useDevServers(sessionId: string | undefined) {
  const [servers, setServers] = useState<DevServer[]>([]);
  useEffect(() => {
    setServers([]);
    if (!sessionId) return;
    let alive = true;
    // Seule la dernière lecture compte : une réponse plus ancienne arrivée après ne l'écrase pas.
    let asked = 0;
    const load = () => {
      const n = ++asked;
      api.listServers(sessionId).then((s) => alive && n === asked && setServers(s), () => {});
    };
    load();
    const stop = follow("servers", (id) => {
      if (id === sessionId) load();
    });
    return () => {
      alive = false;
      stop();
    };
  }, [sessionId]);
  return servers;
}
