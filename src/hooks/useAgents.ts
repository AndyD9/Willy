import { useCallback, useEffect, useRef, useState, type Dispatch, type RefObject, type SetStateAction } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, type AgentInfo, type AgentStatus, type Session } from "../api";

interface Options {
  activeRef: RefObject<Session | null>;
  setUnread: Dispatch<SetStateAction<Set<string>>>;
}

/**
 * Agents CLI installés sur cette machine, et statut du CLI de chaque session qui en a un en route.
 * Un CLI qui passe de « travaille » à « attend » dans une session qu'on ne regarde pas la marque
 * comme non lue : c'est là qu'il faut intervenir.
 */
export function useAgents({ activeRef, setUnread }: Options) {
  const [agents, setAgents] = useState<AgentInfo[]>([]);
  const [status, setStatus] = useState<Record<string, AgentStatus>>({});
  const statusRef = useRef(status);
  /** Pour les écouteurs d'événements, qui ne sont pas réinstallés à chaque rendu. */
  const agentsRef = useRef(agents);
  agentsRef.current = agents;

  const loadAgents = useCallback(async () => {
    setAgents(await api.listAgents().catch(() => []));
  }, []);

  useEffect(() => {
    const un = listen<{ session_id: string; status: AgentStatus }>("agent-status", ({ payload }) => {
      const { session_id: id, status: next } = payload;
      const before = statusRef.current[id];
      statusRef.current = { ...statusRef.current, [id]: next };
      setStatus(statusRef.current);
      const unseen = !document.hasFocus() || activeRef.current?.id !== id;
      if (before === "working" && next !== "working" && unseen) setUnread((u) => new Set(u).add(id));
    });
    return () => {
      un.then((f) => f());
    };
  }, [activeRef, setUnread]);

  return { agents, agentsRef, installed: agents.filter((a) => a.found), status, loadAgents };
}
