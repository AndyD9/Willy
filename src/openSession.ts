// La session ouverte, et ce qu'on en déduit pour l'afficher.
import { ASSISTANT_PROJECT, type AgentInfo, type PermissionMode, type Project, type Session, type Settings } from "./api";
import { agentChats, agentName, batchOf, lastAuthor } from "./appHelpers";
import type { SessionView } from "./blocks";

export interface OpenSession {
  session: Session;
  view: SessionView;
  project: Project;
  /** Conversation de l'Assistant : pas d'outils de code autour. */
  chat: boolean;
  /** Moteur quand ce n'est pas le modèle local. */
  agent: { id: string; name: string; chat: boolean } | null;
  /** Le dernier échange a eu lieu avec un agent CLI (ou va avoir lieu avec lui). */
  byAgent: boolean;
  /** Le terminal de l'agent remplace le fil : il ne sait pas converser ici, ou on l'a demandé. */
  inTerminal: boolean;
  /** Encore vide : le titre, la zone de saisie, puis les raccourcis. */
  empty: boolean;
  /** Sa première demande peut partir sur plusieurs moteurs. */
  canCompare: boolean;
  /** Les sessions lancées avec celle-ci sur la même demande (vide hors comparaison). */
  batch: Session[];
  /** Mode effectif : le sien, sinon celui des réglages. */
  mode: PermissionMode;
}

interface Around {
  project: Project | undefined;
  view: SessionView | undefined;
  settings: Settings | null;
  agents: AgentInfo[];
  sessions: Record<string, Session[]>;
  /** Sessions dont on regarde le terminal de l'agent. */
  inTerminal: Set<string>;
}

/** Agents CLI installés à qui Willy sait envoyer une demande tout seul. */
export const chatAgents = (agents: AgentInfo[]) => agents.filter((a) => a.found && a.chat);

export function describeSession(session: Session | null, { project, view, settings, agents, sessions, inTerminal }: Around): OpenSession | null {
  if (!session || !project || !view) return null;
  const agent = session.agent
    ? { id: session.agent, name: agentName(agents, session.agent), chat: agentChats(agents, session.agent) }
    : null;
  const empty = view.blocks.length === 0;
  return {
    session,
    view,
    project,
    chat: session.project_id === ASSISTANT_PROJECT,
    agent,
    byAgent: !!agent || lastAuthor(view.blocks) !== null,
    inTerminal: !!agent && (!agent.chat || inTerminal.has(session.id)),
    empty,
    // Dans un dépôt git (une branche par moteur), quand il y a au moins deux moteurs à qui Willy
    // sait l'envoyer.
    canCompare: !!project.is_git && empty && chatAgents(agents).length + (settings?.roles.main.model ? 1 : 0) >= 2,
    batch: batchOf(sessions, session),
    mode: session.permission_mode ?? settings?.permission_mode ?? "manual",
  };
}
