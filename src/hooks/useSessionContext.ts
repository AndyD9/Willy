import { useEffect, type RefObject } from "react";
import { api, type Instructions, type Session } from "../api";
import type { SessionView } from "../blocks";

interface Options {
  active: Session | null;
  activeRef: RefObject<Session | null>;
  views: RefObject<Map<string, SessionView>>;
  rerender: () => void;
  continueIn: (sessionId: string) => Promise<Session | null>;
  refreshSessions: (projectId: string) => Promise<void>;
  selectSession: (s: Session) => Promise<unknown>;
  showError: (title: string, e: unknown) => Promise<void>;
}

export type SessionContext = ReturnType<typeof useSessionContext>;

/** Ce que le modèle garde sous les yeux : passages épinglés, fichiers d'instructions, suite d'une session résumée. */
export function useSessionContext({ active, activeRef, views, rerender, continueIn, refreshSessions, selectSession, showError }: Options) {
  /** Applique un changement d'épingles à la session ouverte et affiche la liste à jour. */
  async function updatePins(change: (sessionId: string) => Promise<string[]>, failure: string) {
    if (!active) return;
    try {
      const pins = await change(active.id);
      const v = views.current.get(active.id);
      if (v) v.pins = pins;
      rerender();
    } catch (e) {
      showError(failure, e);
    }
  }

  /** Épingle un passage du fil : il restera mot pour mot dans chaque résumé du contexte. */
  const pin = (text: string) => updatePins((id) => api.addPin(id, text), "Impossible d'épingler ce passage");
  const unpin = (index: number) => updatePins((id) => api.removePin(id, index), "Impossible de retirer ce passage");

  /** Résume la session ouverte et ouvre sa suite, une session neuve qui part de ce résumé. */
  async function continueSession() {
    if (!active) return;
    const from = active;
    const next = await continueIn(from.id);
    if (!next) return;
    await refreshSessions(next.project_id);
    // L'utilisateur a pu ouvrir une autre session pendant le résumé : on ne l'en sort pas.
    if (activeRef.current?.id === from.id) await selectSession(next);
  }

  /** Affiche l'état des fichiers d'instructions d'une session, tel que le serveur vient de le lire. */
  function showInstructions(sessionId: string, state: Instructions) {
    const v = views.current.get(sessionId);
    if (!v) return;
    v.instructions = state;
    rerender();
  }

  /**
   * Ouvre dans l'éditeur par défaut le fichier d'instructions du projet, ou celui de tous les
   * projets (`global`) ; il est créé s'il manque.
   */
  async function openInstructions(global: boolean) {
    if (!active) return;
    try {
      showInstructions(active.id, await api.openInstructions(active.id, global));
    } catch (e) {
      showError("Impossible d'ouvrir le fichier d'instructions", e);
    }
  }

  // Les fichiers d'instructions changent hors de Willy (dans l'éditeur) ou pendant un tour
  // (/init) : leur état est relu au retour dans la fenêtre et à la fin d'un tour.
  const turnRunning = active ? views.current.get(active.id)?.running : undefined;
  useEffect(() => {
    const id = active?.id;
    if (!id || turnRunning) return;
    const refresh = () =>
      api
        .instructionsState(id)
        .then((state) => showInstructions(id, state))
        // La session a pu être supprimée entre-temps : rien à afficher.
        .catch(() => {});
    refresh();
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [active?.id, turnRunning, views, rerender]);

  return { pin, unpin, continueSession, openInstructions };
}
