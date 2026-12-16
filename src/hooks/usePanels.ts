import { useState } from "react";
import { toRem } from "../resize";
import { usePref } from "./usePref";

type DialogName = "changes" | "docs" | "changelog" | "engines" | "compare" | "restore" | "summary";
export type Panels = ReturnType<typeof usePanels>;

/** Colonnes, panneaux et fenêtres autour de la session ouverte : ce qui est affiché, et leur taille. */
export function usePanels() {
  // La liste des sessions se replie d'elle-même quand la fenêtre est étroite.
  const [showList, toggleList] = usePref("willy.list", "(min-width: 75rem)");
  // Le panneau de la session ne s'ouvre qu'à la demande (menu de l'en-tête) : « not all » ne correspond à aucune largeur.
  const [showPanel, togglePanel] = usePref("willy.panel", "not all");
  const [showTerminal, setShowTerminal] = useState(false);
  /** Tailles en rem ; chaque panneau les borne à la place qu'il a. */
  const [termHeight, setTermHeight] = useState(16);
  const [showCanvas, setShowCanvas] = useState(false);
  const [canvasWidth, setCanvasWidth] = useState(() => toRem(window.innerWidth * 0.4));
  const [palette, setPalette] = useState(false);
  const [newObjective, setNewObjective] = useState(false);
  const [dialog, setDialog] = useState<DialogName | null>(null);
  /** Fichier à montrer en ouvrant les modifications. */
  const [diffFile, setDiffFile] = useState<string | null>(null);

  return {
    showList,
    toggleList,
    showPanel,
    togglePanel,
    showTerminal,
    setShowTerminal,
    toggleTerminal: () => setShowTerminal((v) => !v),
    termHeight,
    setTermHeight,
    showCanvas,
    setShowCanvas,
    toggleCanvas: () => setShowCanvas((v) => !v),
    canvasWidth,
    setCanvasWidth,
    palette,
    setPalette,
    newObjective,
    setNewObjective,
    dialog,
    openDialog: (name: DialogName) => setDialog(name),
    closeDialog() {
      setDialog(null);
      setDiffFile(null);
    },
    diffFile,
    /** Les modifications de la session, ouvertes sur ce fichier. */
    openDiff(path: string) {
      setDiffFile(path);
      setDialog("changes");
    },
  };
}
