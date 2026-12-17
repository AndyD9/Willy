import { openUrl } from "@tauri-apps/plugin-opener";
import type { DevServer } from "../api";
import { Banner } from "./Banner";
import { External, Globe } from "./icons";
import { CopyButton } from "./transcript/Markdown";

/**
 * Serveurs lancés par l'agent, au-dessus de la zone de saisie : leur adresse s'ouvre dans le
 * navigateur de l'utilisateur, et il peut les arrêter. Rien s'il n'y en a pas.
 */
export function ServersBar({ servers, onStop }: { servers: DevServer[]; onStop: (name: string) => void }) {
  if (servers.length === 0) return null;
  return (
    <Banner tone="plain">
      <ul className="w-full flex flex-col gap-1" aria-label="Serveurs de la session">
        {servers.map((s) => (
          <li key={s.name} className="flex items-center gap-2 min-w-0">
            <Globe className="text-muted" />
            <span className={`mark ${s.exit ? "bg-bad" : s.url ? "bg-ok" : "bg-ok dot-pulse"}`} />
            <span className="font-medium text-fg shrink-0" title={`$ ${s.command}`}>
              {s.name}
            </span>
            {s.exit ? (
              <span className="text-bad truncate min-w-0">arrêté ({s.exit})</span>
            ) : s.url ? (
              <button
                className="flex items-center gap-1 font-mono text-fg min-w-0 hover:underline"
                title="Ouvrir dans ton navigateur"
                onClick={() => openUrl(s.url!).catch(() => {})}
              >
                <span className="truncate">{s.url}</span>
                <External className="size-3 text-muted" />
              </button>
            ) : (
              <span className="text-faint truncate min-w-0">démarre…</span>
            )}
            <span className="ml-auto flex items-center gap-1 shrink-0">
              {s.url && !s.exit && <CopyButton get={() => s.url!} />}
              <button className="btn btn-sm btn-ghost" onClick={() => onStop(s.name)}>
                {s.exit ? "Retirer" : "Arrêter"}
              </button>
            </span>
          </li>
        ))}
      </ul>
    </Banner>
  );
}
