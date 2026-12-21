import type { ReactNode } from "react";
import type { Changes, DevServer, Session, Skill } from "../../api";
import type { Agents } from "../../hooks/useAgents";
import type { Compare } from "../../hooks/useCompare";
import type { ComposerState } from "../../hooks/useComposer";
import type { EngineActions } from "../../hooks/useEngine";
import type { Files } from "../../hooks/useFiles";
import type { Navigation } from "../../hooks/useNavigation";
import type { Panels } from "../../hooks/usePanels";
import type { ReplayState } from "../../hooks/useReplay";
import type { Sending } from "../../hooks/useSending";
import type { Room } from "../../hooks/useRoom";
import type { Server } from "../../hooks/useServer";
import type { SessionContext } from "../../hooks/useSessionContext";
import type { OpenSession } from "../../openSession";
import type { Speaker, Speakers } from "../../speaker";

/** Ce dont l'écran d'une session a besoin ; chacune de ses parties en prend ce qui la concerne. */
export interface SessionProps {
  open: OpenSession;
  sessions: Record<string, Session[]>;
  /** Sessions au travail, et celles qui attendent un accord. */
  running: Set<string>;
  waiting: Set<string>;
  changes: Changes | null;
  devServers: DevServer[];
  skills: Skill[];
  speakers: Speakers;
  /** Celui qui mène la session, même quand un autre parle. */
  lead: Speaker;
  server: Server;
  agents: Agents;
  engine: EngineActions;
  compare: Compare;
  composer: ComposerState;
  sending: Sending;
  replay: ReplayState;
  context: SessionContext;
  files: Files;
  panels: Panels;
  room: Room;
  nav: Navigation;
  /** Couleur du dossier de la session. */
  dot: string;
  /** Le bouton du terminal, dans l'en-tête. */
  terminalToggle: ReactNode;
  newSession: (projectId: string, isolated?: boolean) => void;
  selectSession: (s: Session) => void;
  refreshSessions: (projectId: string) => void;
  refreshChanges: (sessionId: string) => void;
  onRename: (sessionId: string) => void;
  /** Vide le salon ouvert. */
  onResetRoom: () => void;
  /** Range la session sans dossier ouverte dans Dossiers. */
  onKeepLoose: () => void;
  /** `/compact`, `/plan …` dans cette session. */
  runCommand: (command: string) => void;
  /** Renvoie le dernier message de l'utilisateur. */
  onRetry: () => void;
  showError: (title: string, e: unknown) => Promise<void>;
}

/** Colonne de lecture, centrée : le fil, la zone de saisie, l'accueil de session. */
export const COLUMN = "max-w-3xl mx-auto px-6";
