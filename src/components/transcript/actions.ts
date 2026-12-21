import { createContext } from "react";
import type { Proposal } from "../../api";
import type { UserBlock } from "../../blocks";

/** Actions sur le fil, fournies par l'application. */
export interface TranscriptActions {
  /** On peut reprendre la conversation à ce message, pour le modifier ou le rejouer (voir `OpenSession.canRewind`). */
  canRewind?: (block: UserBlock) => boolean;
  /** Modifier un message et reprendre la conversation de là. */
  onEdit?: (block: UserBlock) => void;
  /** Rejouer un message tel quel, en reprenant la conversation de là. */
  onReplay?: (block: UserBlock) => void;
  /** Renvoyer le dernier message après une erreur (absent pendant un tour). */
  onRetry?: () => void;
  /** Corriger le dernier résumé du contexte (absent pendant un tour, ou avec un agent CLI). */
  onEditSummary?: () => void;
  /** Citer un message entier dans la zone de saisie. */
  onQuote?: (text: string) => void;
  /** Ouvrir un fichier cité par un outil : son diff s'il a changé, sinon l'éditeur. */
  onOpenFile?: (path: string) => void;
  /** Lire une image renvoyée par un outil (absent quand les images ne sont pas affichées). */
  loadImage?: (name: string) => Promise<ArrayBuffer>;
  /** Dans le salon : les sessions que les bots proposent, et ce qu'on en fait. */
  room?: RoomActions;
}

export interface RoomActions {
  proposals: Proposal[];
  /** Le projet est sous git : chaque session lancée a sa propre branche. */
  isolated: boolean;
  /** Sessions au travail, et celles qui attendent un accord. */
  running: Set<string>;
  waiting: Set<string>;
  /** La proposition dont la session se prépare. */
  launching: string | null;
  onLaunch: (p: Proposal) => void;
  onEdit: (p: Proposal) => void;
  onIgnore: (p: Proposal) => void;
  onOpen: (sessionId: string) => void;
}
export const Actions = createContext<TranscriptActions>({});
export const TranscriptActionsProvider = Actions.Provider;
