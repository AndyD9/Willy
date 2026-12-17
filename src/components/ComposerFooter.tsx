import type { ContextUsage, PermissionMode, Settings } from "../api";
import { formatTokens } from "../appHelpers";
import { Columns } from "./icons";
import { MembersBar, type Members } from "./MembersBar";
import { ModeSelect } from "./ModeSelect";
import { SelectBox } from "./SelectBox";

/**
 * Sous la zone de saisie : les bots de la conversation (dans l'Assistant, le modèle local), le mode
 * d'autorisation de la session, l'occupation du contexte.
 */
export function ComposerFooter(p: {
  settings: Settings;
  models: string[];
  mode: PermissionMode;
  usage: ContextUsage | null | undefined;
  /** null : conversation de l'Assistant, sans bots ; ses outils agissent dans sa machine, sans autorisation à demander. */
  members: Members | null;
  /** Un tour est en cours. */
  running: boolean;
  /**
   * La demande peut partir chez plusieurs bots à la fois (session encore vide, dépôt git).
   * `names` : les bots déjà choisis pour la prochaine demande.
   */
  compare?: { names: string[] | null; onOpen: () => void };
  onModel: (model: string) => void;
  onMode: (mode: PermissionMode) => void;
}) {
  const { models, usage, compare } = p;
  const local = p.settings.roles.main.model;
  return (
    <>
      {p.members ? (
        <MembersBar members={p.members} running={p.running} disabled={!!compare?.names} />
      ) : (
        <SelectBox title="Le modèle local qui répond" aria-label="Modèle" box="min-w-32 shrink max-w-48" className="ctl font-mono" value={local} onChange={(e) => p.onModel(e.target.value)}>
          {!models.includes(local) && <option value={local}>{local}</option>}
          {models.map((m) => (
            <option key={m}>{m}</option>
          ))}
        </SelectBox>
      )}
      {compare && (
        <button
          className={`ctl flex items-center gap-2 max-w-64 ${compare.names ? "bg-fg text-bg hover:bg-fg" : ""}`}
          aria-pressed={!!compare.names}
          title={
            compare.names
              ? "Ta prochaine demande part chez chacun de ces bots, dans une session isolée par bot"
              : "Lancer la même demande chez plusieurs bots, puis garder le meilleur travail"
          }
          onClick={compare.onOpen}
        >
          <Columns />
          <span className="truncate">{compare.names ? compare.names.join(" + ") : "Comparer"}</span>
        </button>
      )}
      {/* Dans le salon, rien ne se modifie : pas d'autorisation à régler. */}
      {p.members && !p.members.room && <ModeSelect mode={p.mode} onMode={p.onMode} />}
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
