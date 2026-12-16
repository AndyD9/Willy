import type { AgentInfo, ContextUsage, PermissionMode, Settings } from "../api";
import { formatTokens } from "../appHelpers";
import { Columns, Terminal } from "./icons";
import { ModeSelect } from "./ModeSelect";
import { SelectBox } from "./SelectBox";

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
      <SelectBox
        title="Moteur de la conversation : un modèle local, ou un agent CLI sur ton abonnement. Il se change entre deux tours."
        aria-label="Moteur de la conversation"
        box="min-w-0 shrink max-w-48"
        className={`ctl ${p.agent ? "" : "font-mono"}`}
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
      </SelectBox>
      {p.compare && (
        <button
          className={`ctl flex items-center gap-2 max-w-64 ${p.compare.names ? "bg-fg text-bg hover:bg-fg" : ""}`}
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
          className="ctl flex items-center gap-2"
          title={`Continuer cette conversation dans le terminal de ${p.agent.name}`}
          disabled={p.running}
          onClick={p.agent.onTerminal}
        >
          <Terminal /> Terminal
        </button>
      )}
      {!p.chat && <ModeSelect mode={mode} onMode={p.onMode} />}
      {usage && (
        <span
          className={`hidden @sm:inline ml-auto px-1 text-xs font-mono whitespace-nowrap ${usage.prompt_tokens / usage.context_window > 0.85 ? "text-warn" : "text-faint"}`}
          title="Tokens envoyés au modèle lors du dernier appel / taille du contexte"
        >
          {formatTokens(usage.prompt_tokens)} / {formatTokens(usage.context_window)}
        </span>
      )}
    </>
  );
}
