import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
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
    const un = listen<string>("servers", ({ payload }) => {
      if (payload === sessionId) load();
    });
    return () => {
      alive = false;
      un.then((f) => f());
    };
  }, [sessionId]);
  return servers;
}
