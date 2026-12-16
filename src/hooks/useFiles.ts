import { useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, type Changes, type OpenedFile, type Project, type Session } from "../api";
import { locateFile } from "../appHelpers";

interface Options {
  active: Session | null;
  project: Project | undefined;
  changes: Changes | null;
  /** Montrer le diff de ce fichier. */
  openDiff: (path: string) => void;
  showError: (title: string, e: unknown) => Promise<void>;
}

export type Files = ReturnType<typeof useFiles>;

/** Ouvrir les fichiers de la session : leur diff, l'éditeur de Willy, ou le Finder. */
export function useFiles({ active, project, changes, openDiff, showError }: Options) {
  /** Fichier ouvert dans l'éditeur. */
  const [edited, setEdited] = useState<OpenedFile | null>(null);

  async function reveal(path: string) {
    try {
      await revealItemInDir(path);
    } catch (e) {
      showError("Impossible d'afficher dans le Finder", e);
    }
  }

  /** Ouvre un fichier de la session dans l'éditeur. Renvoie false s'il ne s'y ouvre pas (dossier, image, hors du projet). */
  async function editFile(path: string, quiet = false) {
    if (!active) return false;
    try {
      setEdited(await api.openFile(active.id, path));
      return true;
    } catch (e) {
      if (!quiet) showError("Impossible d'ouvrir le fichier", e);
      return false;
    }
  }

  /** Fichier cité par un outil : son diff s'il fait partie des modifications, sinon l'éditeur, ou le Finder s'il ne s'y ouvre pas. */
  async function openFile(path: string) {
    if (!active || !project) return;
    const target = locateFile(path, active.worktree ?? project.path, changes?.files);
    if ("diff" in target) openDiff(target.diff);
    else if (!(await editFile(target.path, true))) reveal(target.path);
  }

  return { edited, closeEditor: () => setEdited(null), reveal, editFile, openFile };
}
