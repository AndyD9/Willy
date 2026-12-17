import type { AgentInfo, Bot, ContextUsage, PermissionMode, Settings } from "../api";
import { formatTokens } from "../appHelpers";
import type { Lead } from "../bots";
import { Columns, Terminal } from "./icons";
import { ModeSelect } from "./ModeSelect";
import { SelectBox } from "./SelectBox";

/** Valeurs du sélecteur pour un bot et pour un agent en terminal (les autres sont des modèles locaux). */
const BOT = "bot:";
const AGENT = "agent:";

/**
 * Sous la zone de saisie : qui répond (le modèle local, ou un autre bot), mode d'autorisation de la
 * session, occupation du contexte. On change de bot aussi en cours de conversation, entre deux tours.
 */
export function ComposerFooter(p: {
  settings: Settings;
  models: string[];
  mode: PermissionMode;
  usage: ContextUsage | null | undefined;
  /** Le bot qui mène la conversation ; null : celui du modèle local. */
  lead: Bot | null;
  /** Les autres bots qui peuvent la prendre. */
  bots: Bot[];
  /** L'IA d'un bot, pour la nommer à côté de lui. */
  aiOf: (bot: Bot) => string;
  /** Agents CLI qui peuvent la prendre dans leur terminal. */
  terminals: AgentInfo[];
  /** Ouvrir le terminal de celui qui la mène, s'il en a un. */
  onTerminal?: () => void;
  /** Un tour est en cours : qui répond ne change pas maintenant. */
  running: boolean;
  /** Conversation de l'Assistant : ses outils agissent dans sa machine, sans autorisation à demander. */
  chat?: boolean;
  /**
   * La demande peut partir chez plusieurs bots à la fois (session encore vide, dépôt git).
   * `names` : les bots déjà choisis pour la prochaine demande.
   */
  compare?: { names: string[] | null; onOpen: () => void };
  /** Choisir ce modèle local (et lui rendre la conversation si un autre la menait). */
  onModel: (model: string) => void;
  /** Confier la conversation à ce bot, ou à cet agent dans son terminal. */
  onLead: (lead: Lead) => void;
  onMode: (mode: PermissionMode) => void;
}) {
  const { settings, models, mode, usage, lead } = p;
  const local = settings.roles.main.model;
  // Celui qui la mène reste dans la liste, même si son IA n'est plus là.
  const bots = lead && !p.bots.some((b) => b.id === lead.id) ? [lead, ...p.bots] : p.bots;
  return (
    <>
      <SelectBox
        title="Qui répond : le modèle local, ou un autre bot sur ton abonnement. Il se change entre deux tours."
        aria-label="Qui répond"
        box="min-w-32 shrink max-w-48"
        className={`ctl ${lead ? "" : "font-mono"}`}
        value={lead ? BOT + lead.id : local}
        disabled={(p.running && (!!lead || bots.length > 0)) || !!p.compare?.names}
        onChange={(e) => {
          const v = e.target.value;
          if (v.startsWith(BOT)) p.onLead({ bot: v.slice(BOT.length) });
          else if (v.startsWith(AGENT)) p.onLead({ agent: v.slice(AGENT.length) });
          else p.onModel(v);
        }}
      >
        <optgroup label="Modèle local">
          {!models.includes(local) && <option value={local}>{local}</option>}
          {models.map((m) => (
            <option key={m}>{m}</option>
          ))}
        </optgroup>
        {bots.length > 0 && (
          <optgroup label="Bots">
            {bots.map((b) => (
              <option key={b.id} value={BOT + b.id}>
                {b.name} · {p.aiOf(b)}
              </option>
            ))}
          </optgroup>
        )}
        {p.terminals.length > 0 && (
          <optgroup label="Dans un terminal">
            {p.terminals.map((a) => (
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
              ? "Ta prochaine demande part chez chacun de ces bots, dans une session isolée par bot"
              : "Lancer la même demande chez plusieurs bots, puis garder le meilleur travail"
          }
          onClick={p.compare.onOpen}
        >
          <Columns />
          <span className="truncate">{p.compare.names ? p.compare.names.join(" + ") : "Comparer"}</span>
        </button>
      )}
      {p.onTerminal && lead && (
        <button
          className="ctl flex items-center gap-2"
          title={`Continuer cette conversation dans le terminal de ${p.aiOf(lead)}`}
          disabled={p.running}
          onClick={p.onTerminal}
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
