// « Agents CLI » : les agents en ligne de commande qui peuvent mener une conversation à la place
// du modèle local, dans un terminal, avec l'abonnement de l'utilisateur.
import { useEffect, useState } from "react";
import { api, type AgentInfo, type ExternalAgent, type Settings } from "../../api";
import type { Patch } from "../../patch";
import { useConfirm } from "../Confirm";
import { Buttons, CommitInput, Expand, Group, Input, Row, Toggle, Value } from "./fields";
import { commandLine, customAgent, isCustomAgent, parseCommandLine } from "./logic";

export function AgentsSection({ settings: s, onChange }: { settings: Settings; onChange: (patch: Patch<Settings>) => Promise<void> }) {
  /** Agents enregistrés, et s'ils sont installés sur cette machine. */
  const [found, setFound] = useState<AgentInfo[] | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [confirm, confirmNode] = useConfirm();

  const look = () => api.listAgents().then(setFound, () => setFound(null));
  useEffect(() => void look(), []);

  const save = (change: (agents: ExternalAgent[]) => ExternalAgent[]) => onChange((now) => ({ agents: change(now.agents) })).then(look);
  const set = (id: string, patch: Partial<ExternalAgent>) => save((agents) => agents.map((a) => (a.id === id ? { ...a, ...patch } : a)));

  async function remove(a: ExternalAgent) {
    const ok = await confirm({
      title: `Retirer ${a.name} ?`,
      message: "Il n'est plus proposé pour mener une session. Le programme reste installé.",
      confirmLabel: "Retirer",
      danger: true,
    });
    if (ok) save((agents) => agents.filter((x) => x.id !== a.id));
  }

  return (
    <>
      <Group
        title="Agents"
        actions={
          <button className="btn" disabled={adding} onClick={() => setAdding(true)}>
            Ajouter un agent
          </button>
        }
      >
        {s.agents.map((a) => {
          const info = found?.find((f) => f.id === a.id);
          return (
            <Row
              key={a.id}
              label={a.name}
              desc={info?.chat ? "Répond dans le fil, sur ton abonnement." : "Répond dans son terminal, sur ton abonnement."}
              below={
                open === a.id && (
                  <div className="rules rule-t bg-panel">
                    {isCustomAgent(a) && <CustomAgentRows agent={a} onChange={(patch) => set(a.id, patch)} />}
                    <Row
                      label="Lui laisser mes clés d'API"
                      desc="Coupé, il passe par ton abonnement."
                      more={
                        <>
                          Willy retire <span className="font-mono">ANTHROPIC_API_KEY</span>, <span className="font-mono">OPENAI_API_KEY</span>,{" "}
                          <span className="font-mono">GEMINI_API_KEY</span>… avant de le lancer : avec une clé, il passerait par l'API, facturée à l'usage.
                        </>
                      }
                    >
                      <Toggle label={`Laisser mes clés d'API à ${a.name}`} on={a.keep_api_keys} onChange={(keep_api_keys) => set(a.id, { keep_api_keys })} />
                    </Row>
                    {isCustomAgent(a) && (
                      <Buttons>
                        <button className="btn btn-danger" onClick={() => remove(a)}>
                          Retirer…
                        </button>
                      </Buttons>
                    )}
                  </div>
                )
              }
            >
              {info && (
                <span title={info.found ? undefined : `« ${a.command} » n'est pas dans ton PATH`}>
                  <Value tone={info.found ? "ok" : "faint"}>{info.found ? "Installé" : "Introuvable"}</Value>
                </span>
              )}
              <Expand label={`Options de ${a.name}`} open={open === a.id} onClick={() => setOpen(open === a.id ? null : a.id)} />
            </Row>
          );
        })}
        {adding && (
          <NewAgent
            taken={s.agents.map((a) => a.id)}
            onAdd={(a) => {
              save((agents) => [...agents, a]);
              setAdding(false);
            }}
            onCancel={() => setAdding(false)}
          />
        )}
      </Group>
      {confirmNode}
    </>
  );
}

const resumeArgs = (line: string) => line.trim().split(/\s+/).filter(Boolean);

/** Nom, commande et reprise d'un agent ajouté à la main. */
function CustomAgentRows({ agent: a, onChange }: { agent: ExternalAgent; onChange: (patch: Partial<ExternalAgent>) => void }) {
  return (
    <>
      <Row label="Nom">
        <CommitInput aria-label="Nom de l'agent" value={a.name} parse={(t) => t.trim() || undefined} onCommit={(name) => onChange({ name })} />
      </Row>
      <Row label="Commande">
        <CommitInput
          aria-label="Commande"
          className="font-mono"
          value={commandLine(a.command, a.args)}
          parse={(t) => (t.trim() ? parseCommandLine(t) : undefined)}
          onCommit={onChange}
        />
      </Row>
      <Row label="Reprise" desc="Arguments pour reprendre la conversation.">
        <CommitInput
          aria-label="Arguments de reprise"
          className="font-mono"
          placeholder="--continue"
          value={a.resume_args.join(" ")}
          parse={resumeArgs}
          onCommit={(resume_args) => onChange({ resume_args })}
        />
      </Row>
    </>
  );
}

/** Le formulaire d'un nouvel agent : rien n'est gardé avant « Ajouter ». */
function NewAgent({ taken, onAdd, onCancel }: { taken: string[]; onAdd: (a: ExternalAgent) => void; onCancel: () => void }) {
  const [name, setName] = useState("");
  const [line, setLine] = useState("");
  const [resume, setResume] = useState("");
  const add = () => {
    const { command, args } = parseCommandLine(line);
    onAdd({ ...customAgent(taken), name: name.trim() || command, command, args, resume_args: resumeArgs(resume) });
  };
  return (
    <div className="rules bg-panel">
      <Row label="Commande" desc="Telle que tu la tapes dans un terminal.">
        <Input aria-label="Commande" className="font-mono" placeholder="aider --model sonnet" autoFocus value={line} onChange={(e) => setLine(e.target.value)} />
      </Row>
      <Row label="Nom" desc="Facultatif.">
        <Input aria-label="Nom de l'agent" value={name} onChange={(e) => setName(e.target.value)} />
      </Row>
      <Row label="Reprise" desc="Arguments pour reprendre la conversation.">
        <Input aria-label="Arguments de reprise" className="font-mono" placeholder="--continue" value={resume} onChange={(e) => setResume(e.target.value)} />
      </Row>
      <Buttons>
        <button className="btn" onClick={onCancel}>
          Annuler
        </button>
        <button className="btn btn-primary" disabled={!line.trim()} onClick={add}>
          Ajouter
        </button>
      </Buttons>
    </div>
  );
}
