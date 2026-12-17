// La session ouverte, et ce qu'on en déduit pour l'afficher.
import { ASSISTANT_PROJECT, type AgentInfo, type Bot, type PermissionMode, type Project, type Session, type Settings } from "./api";
import { batchOf } from "./appHelpers";
import type { SessionView } from "./blocks";
import { agentName, aiOf, botOf, cliOf, lastAuthor, readyBots } from "./bots";

export interface OpenSession {
  session: Session;
  view: SessionView;
  project: Project;
  /** Conversation de l'Assistant : pas d'outils de code autour. */
  chat: boolean;
  /** Le bot qui la mène ; null : un agent CLI la mène dans son terminal. */
  lead: Bot | null;
  /** L'IA de qui la mène : son modèle, ou son agent CLI. */
  ai: string;
  /**
   * Qui la mène, quand il garde lui-même sa conversation et son contexte : un bot par son agent CLI,
   * ou l'agent de son terminal. Null pour un bot à modèle : Willy s'en charge.
   */
  agent: { name: string } | null;
  /** Le dernier échange a eu lieu avec un agent CLI (ou va avoir lieu avec lui). */
  byAgent: boolean;
  /** Le terminal de l'agent remplace le fil : il n'a que lui, ou on l'a demandé. */
  inTerminal: boolean;
  /** Encore vide : le titre, la zone de saisie, puis les raccourcis. */
  empty: boolean;
  /** Sa première demande peut partir chez plusieurs bots. */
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

export function describeSession(session: Session | null, { project, view, settings, agents, sessions, inTerminal }: Around): OpenSession | null {
  if (!session || !project || !view) return null;
  const bots = settings?.bots ?? [];
  const lead = session.lead ? botOf(bots, session.lead) : null;
  const ai = lead ? aiOf(lead, settings, agents) : agentName(agents, session.agent ?? "");
  const agent = !lead ? { name: ai } : cliOf(lead) !== null ? { name: lead.name } : null;
  const last = lastAuthor(view.blocks);
  const empty = view.blocks.length === 0;
  return {
    session,
    view,
    project,
    chat: session.project_id === ASSISTANT_PROJECT,
    lead,
    ai,
    agent,
    byAgent: !!agent || (!!last && cliOf(botOf(bots, last)) !== null),
    inTerminal: !lead || (!!agent && inTerminal.has(session.id)),
    empty,
    // Dans un dépôt git (une branche par bot), quand deux bots au moins peuvent répondre.
    canCompare: !!project.is_git && empty && readyBots(settings, agents).length >= 2,
    batch: batchOf(sessions, session),
    mode: session.permission_mode ?? settings?.permission_mode ?? "manual",
  };
}
