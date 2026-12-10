import { createContext } from "react";

/** Actions sur le fil, fournies par l'application. */
export interface TranscriptActions {
  /** Modifier le dernier message (absent pendant un tour). */
  onEditLast?: () => void;
  /** Renvoyer le dernier message après une erreur (absent pendant un tour). */
  onRetry?: () => void;
  /** Ouvrir un fichier cité par un outil : son diff s'il a changé, sinon le Finder. */
  onOpenFile?: (path: string) => void;
  /** Lire une image renvoyée par un outil (absent quand les images ne sont pas affichées). */
  loadImage?: (name: string) => Promise<ArrayBuffer>;
}
export const Actions = createContext<TranscriptActions>({});
export const TranscriptActionsProvider = Actions.Provider;
