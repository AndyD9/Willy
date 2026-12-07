import { useEffect, useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, type McpOverview } from "../api";
import { Chevron, Refresh, Spinner } from "./icons";

const STATE_STYLE: Record<string, string> = {
  prêt: "bg-ok",
  erreur: "bg-bad",
  démarrage: "bg-warn",
  arrêté: "bg-faint",
};

/** Serveurs MCP du projet actif : état, outils, journal, et accès aux fichiers de configuration. */
export function McpSection({ projectId }: { projectId: string | null }) {
  const [data, setData] = useState<McpOverview | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);

  async function load(start: boolean, restart = false) {
    if (!projectId) return;
    setBusy(true);
    setError(null);
    try {
      setData(restart ? await api.mcpRestart(projectId) : await api.mcpStatus(projectId, start));
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
  }

  useEffect(() => {
    load(false);
  }, [projectId]);

  async function reveal(project: boolean) {
    try {
      const path = await api.mcpConfigFile(project ? projectId : null);
      await revealItemInDir(path);
    } catch (e) {
      setError(String(e));
    }
  }

  const label = "block text-xs text-muted mb-2";
  const button = "h-7 px-2 rounded border border-line text-xs text-muted hover:text-fg";
  return (
    <section className="space-y-2">
      <div className="flex items-center gap-2">
        <span className={label + " mb-0"}>Serveurs MCP</span>
        {busy && <Spinner className="text-muted" />}
        {projectId && (
          <button className={`ml-auto flex items-center gap-1 ${button}`} onClick={() => load(true, data !== null && data.servers.length > 0)}>
            <Refresh /> {data?.servers.some((s) => s.state === "prêt") ? "Relancer" : "Démarrer"}
          </button>
        )}
      </div>
      <p className="text-xs text-faint leading-5">
        Même format que Claude Code (<span className="font-mono">mcpServers</span>) : un fichier global pour tous les
        projets, et un <span className="font-mono">.mcp.json</span> à la racine du projet. Les outils d'un serveur
        demandent ton autorisation, sauf ceux qui se déclarent en lecture seule. Au-delà de 10 outils, le modèle les
        cherche avec <span className="font-mono">tool_search</span> au lieu de tous les recevoir.
      </p>
      <div className="flex gap-2">
        <button className={button} onClick={() => reveal(false)}>
          Fichier global
        </button>
        {projectId && (
          <button className={button} onClick={() => reveal(true)}>
            .mcp.json du projet
          </button>
        )}
      </div>
      {!projectId && <p className="text-xs text-faint">Ouvre une session pour voir les serveurs de son projet.</p>}
      {error && <p className="text-xs text-bad">{error}</p>}
      {data?.errors.map((e) => (
        <p key={e} className="text-xs text-bad">
          {e}
        </p>
      ))}
      {data && data.servers.length === 0 && projectId && (
        <p className="text-xs text-faint">Aucun serveur configuré pour ce projet.</p>
      )}
      <div className="space-y-1">
        {data?.servers.map((s) => (
          <div key={s.name} className="rounded border border-line">
            <button className="w-full flex items-center gap-2 h-8 px-3 text-xs" onClick={() => setOpen(open === s.name ? null : s.name)}>
              <span className={`size-2 rounded-full ${STATE_STYLE[s.state] ?? "bg-faint"}`} title={s.state} />
              <span className="text-fg">{s.name}</span>
              <span className="text-faint">{s.scope}</span>
              <span className="text-faint font-mono truncate min-w-0">{s.transport}</span>
              <span className="ml-auto shrink-0 text-faint">
                {s.state === "prêt" ? `${s.tools.length} outil${s.tools.length > 1 ? "s" : ""}` : s.state}
              </span>
              <Chevron open={open === s.name} className="text-faint" />
            </button>
            {open === s.name && (
              <div className="px-3 pb-2 space-y-2 text-xs">
                {s.error && <div className="text-bad selectable">{s.error}</div>}
                {s.tools.length > 0 && <div className="text-muted font-mono selectable">{s.tools.join(", ")}</div>}
                <div className="text-faint font-mono truncate" title={s.source}>
                  {s.source}
                </div>
                {s.log.length > 0 && (
                  <pre className="max-h-40 overflow-auto rounded bg-panel border border-line p-2 font-mono text-xs text-faint whitespace-pre-wrap selectable">
                    {s.log.slice(-50).join("\n")}
                  </pre>
                )}
              </div>
            )}
          </div>
        ))}
      </div>
    </section>
  );
}
