// « Agents CLI » : les agents en ligne de commande qui peuvent mener une conversation à la place
// du modèle local, dans un terminal, avec l'abonnement de l'utilisateur.
import { useEffect, useState } from "react";
import { api, type AgentInfo, type ExternalAgent, type Settings } from "../../api";
import { Plus, Trash } from "../icons";
import { SectionTitle, field, label } from "./fields";
import { commandLine, customAgent, isCustomAgent, parseCommandLine } from "./logic";

export function AgentsSection({ settings: s, onChange }: { settings: Settings; onChange: (patch: Partial<Settings>) => void }) {
  /** Agents enregistrés et trouvés sur cette machine (ceux en cours de saisie n'y sont pas encore). */
  const [found, setFound] = useState<AgentInfo[] | null>(null);

  useEffect(() => {
    api.listAgents().then(setFound).catch(() => setFound(null));
  }, []);

  const set = (id: string, patch: Partial<ExternalAgent>) =>
    onChange({ agents: s.agents.map((a) => (a.id === id ? { ...a, ...patch } : a)) });

  return (
    <section className="space-y-3">
      <SectionTitle hint="Dans une conversation, tu choisis qui travaille : le modèle local, ou un de ces agents (Claude Code et Gemini CLI répondent dans le fil, les autres dans leur terminal). L'agent passe par le compte auquel tu t'es connecté dans son CLI (abonnement), jamais par l'API : Willy ne lui demande aucune clé.">
        Agents CLI
      </SectionTitle>
      {s.agents.map((a) => {
        const custom = isCustomAgent(a);
        const info = found?.find((f) => f.id === a.id);
        return (
          <div key={a.id} className="rounded-2xl border border-line p-3 space-y-3">
            <div className="flex items-center gap-2 h-7">
              {custom ? (
                <input
                  className={`${field} flex-1 min-w-0`}
                  placeholder="Nom affiché"
                  aria-label="Nom de l'agent"
                  value={a.name}
                  onChange={(e) => set(a.id, { name: e.target.value })}
                />
              ) : (
                <>
                  <span className="text-xs font-medium">{a.name}</span>
                  <span className="font-mono text-xs text-faint">{a.command}</span>
                </>
              )}
              {info && (
                <span className={`ml-auto shrink-0 text-xs ${info.found ? "text-ok" : "text-faint"}`}>
                  {info.found ? "Installé" : "Introuvable dans ton PATH"}
                </span>
              )}
              {custom && (
                <button
                  className={`btn-icon btn-icon-sm text-faint hover:text-bad ${info ? "" : "ml-auto"}`}
                  title="Retirer cet agent"
                  aria-label={`Retirer ${a.name || "cet agent"}`}
                  onClick={() => onChange({ agents: s.agents.filter((x) => x.id !== a.id) })}
                >
                  <Trash />
                </button>
              )}
            </div>
            {custom && (
              <div className="grid grid-cols-2 gap-3">
                {/* Champs non contrôlés : la ligne tapée est découpée en arguments, et la recoller
                    à chaque frappe mangerait l'espace qu'on vient de taper. */}
                <div>
                  <label className={label}>Commande</label>
                  <input
                    className={`${field} font-mono`}
                    placeholder="aider --model sonnet"
                    defaultValue={commandLine(a.command, a.args)}
                    onChange={(e) => set(a.id, parseCommandLine(e.target.value))}
                  />
                </div>
                <div>
                  <label className={label}>Arguments pour reprendre la conversation</label>
                  <input
                    className={`${field} font-mono`}
                    placeholder="--continue"
                    defaultValue={a.resume_args.join(" ")}
                    onChange={(e) => {
                      const { command, args } = parseCommandLine(e.target.value);
                      set(a.id, { resume_args: command ? [command, ...args] : [] });
                    }}
                  />
                </div>
              </div>
            )}
            <label className="flex items-start gap-2 text-xs cursor-pointer">
              <input
                type="checkbox"
                className="mt-1"
                checked={a.keep_api_keys}
                onChange={(e) => set(a.id, { keep_api_keys: e.target.checked })}
              />
              <span>
                Lui laisser les clés d'API de mon environnement
                <span className="block text-xs text-faint leading-5 mt-1">
                  Décoché, Willy retire <span className="font-mono">ANTHROPIC_API_KEY</span>,{" "}
                  <span className="font-mono">OPENAI_API_KEY</span>, <span className="font-mono">GEMINI_API_KEY</span>… avant de
                  le lancer : avec une clé, le CLI passerait par l'API, facturée à l'usage, au lieu de ton abonnement.
                </span>
              </span>
            </label>
          </div>
        );
      })}
      <button className="btn" onClick={() => onChange({ agents: [...s.agents, customAgent(s.agents.map((a) => a.id))] })}>
        <Plus className="w-4 h-4" /> Ajouter un agent
      </button>
    </section>
  );
}
