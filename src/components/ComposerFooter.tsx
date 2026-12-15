import type { CSSProperties } from "react";
import type { AgentInfo, ContextUsage, PermissionMode, Settings } from "../api";
import { MODES, formatTokens } from "../appHelpers";
import { Columns, Terminal } from "./icons";

/** Valeur du sélecteur de moteur pour un agent CLI (les autres valeurs sont des modèles locaux). */
const AGENT = "agent:";

/**
 * Sous la zone de saisie : moteur de la conversation (un modèle local, ou un agent CLI sur
 * l'abonnement), mode d'autorisation de la session, occupation du contexte. Le moteur se change
 * aussi en cours de conversation, entre deux tours.
 */
export function ComposerFooter(p: {
  settings: Settings;
  models: string[];
  mode: PermissionMode;
  usage: ContextUsage | null | undefined;
  /** Agents CLI qui peuvent prendre la conversation maintenant (hors celui qui la mène déjà). */
  agents: AgentInfo[];
  /** La conversation est menée par cet agent CLI. `onTerminal` : il a un terminal à ouvrir. */
  agent?: { id: string; name: string; onTerminal?: () => void };
  /** Un tour est en cours : le moteur ne change pas maintenant. */
  running: boolean;
  /** Conversation de l'Assistant : ses outils agissent dans sa machine, sans autorisation à demander. */
  chat?: boolean;
  /**
   * La demande peut partir sur plusieurs moteurs à la fois (session encore vide, dépôt git).
   * `names` : les moteurs déjà choisis pour la prochaine demande.
   */
  compare?: { names: string[] | null; onOpen: () => void };
  /** Choisir ce modèle local (et lui rendre la conversation si un agent CLI la menait). */
  onModel: (model: string) => void;
  /** Confier la conversation à cet agent CLI. */
  onAgent: (id: string) => void;
  onMode: (mode: PermissionMode) => void;
}) {
  const { settings, models, mode, usage } = p;
  const local = settings.roles.main.model;
  const agents = p.agent ? [{ id: p.agent.id, name: p.agent.name }, ...p.agents.filter((a) => a.id !== p.agent!.id)] : p.agents;
  return (
    <>
      <select
        title="Moteur de la conversation : un modèle local, ou un agent CLI sur ton abonnement. Il se change entre deux tours."
        aria-label="Moteur de la conversation"
        className={`cell border-r bg-transparent max-w-48 truncate ${p.agent ? "" : "font-mono"}`}
        value={p.agent ? AGENT + p.agent.id : local}
        disabled={(p.running && !!p.agent) || !!p.compare?.names}
        onChange={(e) => {
          const v = e.target.value;
          if (v.startsWith(AGENT)) p.onAgent(v.slice(AGENT.length));
          else p.onModel(v);
        }}
      >
        <optgroup label="Modèle local">
          {!models.includes(local) && <option value={local}>{local}</option>}
          {models.map((m) => (
            <option key={m}>{m}</option>
          ))}
        </optgroup>
        {agents.length > 0 && (
          <optgroup label="Agent CLI (abonnement)">
            {agents.map((a) => (
              <option key={a.id} value={AGENT + a.id}>
                {a.name}
              </option>
            ))}
          </optgroup>
        )}
      </select>
      {p.compare && (
        <button
          className={`cell border-r max-w-64 ${p.compare.names ? "cell-on" : ""}`}
          aria-pressed={!!p.compare.names}
          title={
            p.compare.names
              ? "Ta prochaine demande part chez chacun de ces moteurs, dans une session isolée par moteur"
              : "Lancer la même demande sur plusieurs moteurs, puis garder le meilleur travail"
          }
          onClick={p.compare.onOpen}
        >
          <Columns />
          <span className="truncate">{p.compare.names ? p.compare.names.join(" + ") : "Comparer"}</span>
        </button>
      )}
      {p.agent?.onTerminal && (
        <button
          className="cell border-r"
          title={`Continuer cette conversation dans le terminal de ${p.agent.name}`}
          disabled={p.running}
          onClick={p.agent.onTerminal}
        >
          <Terminal /> Terminal
        </button>
      )}
      {!p.chat && (
      <span className="relative flex items-stretch">
        <select
          title={`${MODES.find((m) => m.value === mode)?.hint} (pour cette session)`}
          aria-label="Mode d'autorisation de la session"
          className={`cell border-r ${
            mode === "full"
              ? "bg-transparent text-warn hover:text-warn"
              : mode === "yolo"
                ? "text-yolo hover:text-yolo bg-yolo/10 font-medium"
                : "bg-transparent"
          }`}
          value={mode}
          onChange={(e) => p.onMode(e.target.value as PermissionMode)}
        >
          {MODES.map((m) => (
            <option key={m.value} value={m.value}>
              {m.label}
            </option>
          ))}
        </select>
        {mode === "yolo" && <Sparkles />}
      </span>
      )}
      {usage && (
        <span
          className={`ml-auto flex items-center px-3 border-l border-line text-xs font-mono ${usage.prompt_tokens / usage.context_window > 0.85 ? "text-warn" : "text-faint"}`}
          title="Tokens envoyés au modèle lors du dernier appel / taille du contexte"
        >
          {formatTokens(usage.prompt_tokens)} / {formatTokens(usage.context_window)}
        </span>
      )}
    </>
  );
}

/** Étoile à quatre branches. */
function Star({ className, style }: { className: string; style?: CSSProperties }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" className={`absolute sparkle ${className}`} style={style}>
      <path d="M12 0 L14.2 9.8 L24 12 L14.2 14.2 L12 24 L9.8 14.2 L0 12 L9.8 9.8 Z" fill="currentColor" />
    </svg>
  );
}

/** Étincelles autour du sélecteur en mode Yolo. */
function Sparkles() {
  return (
    <span className="pointer-events-none absolute inset-0">
      <Star className="size-4 -top-2 -right-2 text-yolo" />
      <Star className="size-3 -bottom-2 left-3 text-yolo-2" style={{ animationDelay: "0.6s" }} />
      <Star className="size-3 -top-1 -left-2 text-yolo-2" style={{ animationDelay: "1.2s" }} />
    </span>
  );
}
