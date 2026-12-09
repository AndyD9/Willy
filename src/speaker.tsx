// Qui répond dans la session ouverte : Willy (le modèle local), ou l'agent CLI qui la mène.
// Les demandes d'autorisation, les bandeaux et le champ de saisie nomment celui du moment ; le fil
// nomme l'auteur de chaque réponse, car le moteur peut changer en cours de conversation.
import { createContext, useContext } from "react";
import { Bot, Spark } from "./components/icons";

export interface Speaker {
  name: string;
  /** Id de l'agent CLI, ou null pour le modèle local. */
  agent: string | null;
}

export const WILLY: Speaker = { name: "Willy", agent: null };

/** Les voix d'une session : celle qui répond en ce moment, et celle de chaque moteur passé. */
export interface Speakers {
  current: Speaker;
  /** Qui est derrière cet id d'agent (null : le modèle local). */
  of: (agent: string | null) => Speaker;
}

const Context = createContext<Speakers>({ current: WILLY, of: () => WILLY });
export const SpeakerProvider = Context.Provider;
/** Celui qui répond en ce moment dans la session ouverte. */
export const useSpeaker = () => useContext(Context).current;
/** L'auteur d'une réponse passée : le moteur peut avoir changé depuis. */
export const useSpeakerOf = (agent: string | null) => useContext(Context).of(agent);

/** L'agent qui a son icône et sa couleur à lui (id du préréglage, `agents.rs`). */
const CLAUDE = "claude";

/** Icône d'un agent CLI : l'étincelle de Claude, sinon un robot. `tinted` : dans sa couleur. */
export function AgentIcon({ agent, tinted }: { agent: string; tinted?: boolean }) {
  const Icon = agent === CLAUDE ? Spark : Bot;
  return <Icon className={tinted ? (agent === CLAUDE ? "text-claude" : "text-link") : undefined} />;
}

/** Pastille de celui qui parle, en tête de ses réponses. */
export function SpeakerBadge({ speaker }: { speaker: Speaker }) {
  const box = "size-6 shrink-0 rounded flex items-center justify-center";
  if (!speaker.agent)
    return (
      <span className={`${box} bg-fg text-bg font-mono text-xs font-medium`} aria-hidden="true">
        W
      </span>
    );
  return (
    <span className={`${box} ${speaker.agent === CLAUDE ? "bg-claude text-white" : "bg-raised text-fg"}`} aria-hidden="true">
      <AgentIcon agent={speaker.agent} />
    </span>
  );
}
