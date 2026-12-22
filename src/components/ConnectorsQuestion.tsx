import { useEffect, useState } from "react";
import { api, type McpServerStatus } from "../api";
import { Banner } from "./Banner";

/**
 * Les connecteurs que le projet apporte (son `.mcp.json`) lancent des programmes sur ce poste : Willy demande une
 * fois par projet s'il le peut. La réponse se change dans Réglages → Connecteurs.
 */
export function ConnectorsQuestion({ projectId, running, showError }: { projectId: string; running: boolean; showError: (title: string, e: unknown) => void }) {
  const [waiting, setWaiting] = useState<McpServerStatus[]>([]);
  // Relu à chaque début et fin de tour : le fichier peut arriver entre-temps (git pull).
  useEffect(() => {
    let left = false;
    api.mcpStatus(projectId, false).then(
      (o) => !left && setWaiting(o.trust === "unanswered" ? o.servers.filter((s) => s.state === "à autoriser") : []),
      () => {},
    );
    return () => {
      left = true;
    };
  }, [projectId, running]);

  function answer(allow: boolean) {
    const asked = waiting;
    // Leur démarrage peut être long : la question n'attend pas qu'il soit fini.
    setWaiting([]);
    api.mcpTrust(projectId, allow).catch((e) => {
      setWaiting(asked);
      showError("Impossible d'enregistrer ta réponse", e);
    });
  }

  if (waiting.length === 0) return null;
  const many = waiting.length > 1;
  return (
    <Banner tone="ask">
      <span className="flex-1 min-w-0">
        {many ? `Ce projet apporte ${waiting.length} connecteurs.` : "Ce projet apporte un connecteur."}{" "}
        <span className="text-muted">{many ? "Les autoriser" : "L'autoriser"} lance ceci sur ton poste, maintenant et les prochaines fois :</span>
      </span>
      <ul className="w-full max-h-40 overflow-auto px-1 flex flex-col gap-1 selectable">
        {waiting.map((s) => (
          <li key={s.name} className="wrap-anywhere">
            {s.name} <span className="font-mono text-muted">{s.runs}</span>
          </li>
        ))}
      </ul>
      <div className="w-full flex items-center gap-2">
        <button className="btn btn-sm btn-primary" onClick={() => answer(true)}>
          Autoriser pour ce projet
        </button>
        <button className="btn btn-sm btn-ghost ml-auto hover:text-bad" onClick={() => answer(false)}>
          Refuser
        </button>
      </div>
    </Banner>
  );
}
