import { useState, type Dispatch, type RefObject, type SetStateAction } from "react";
import { api, type AgentInfo, type PermissionMode, type Project, type Session, type Settings } from "../api";
import { agentName, sharesHistory } from "../appHelpers";
import type { SessionView } from "../blocks";
import type { ConfirmOptions } from "../components/Confirm";

interface Options {
  active: Session | null;
  setActive: Dispatch<SetStateAction<Session | null>>;
  projects: Project[];
  settings: Settings | null;
  setSettings: Dispatch<SetStateAction<Settings | null>>;
  updateSettings: (patch: Partial<Settings>) => void;
  agents: AgentInfo[];
  views: RefObject<Map<string, SessionView>>;
  refreshSessions: (projectId: string) => Promise<void>;
  ask: (o: ConfirmOptions) => Promise<boolean>;
  showError: (title: string, e: unknown) => Promise<void>;
}

export type EngineActions = ReturnType<typeof useEngine>;

/** Qui mène la session ouverte, et avec quelle liberté : modèle local ou agent CLI, mode d'autorisation. */
export function useEngine({ active, setActive, projects, settings, setSettings, updateSettings, agents, views, refreshSessions, ask, showError }: Options) {
  /** Sessions d'un agent qui converse dans le fil, mais qu'on regarde en ce moment dans son terminal. */
  const [inTerminal, setInTerminalIds] = useState<Set<string>>(new Set());
  const setInTerminal = (id: string, on: boolean) =>
    setInTerminalIds((cur) => {
      const next = new Set(cur);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });

  /** Mode d'autorisation de la session ouverte ; il devient aussi celui des prochaines sessions. */
  async function setMode(mode: PermissionMode) {
    if (active && settings) await setModeOf(active.id, mode);
  }

  /** Change le mode de cette session (et celui des prochaines, sauf Yolo). Faux si c'est refusé. */
  async function setModeOf(id: string, mode: PermissionMode) {
    try {
      await api.setSessionMode(id, mode);
    } catch (e) {
      showError("Impossible de changer le mode", e);
      return false;
    }
    setActive((cur) => (cur && cur.id === id ? { ...cur, permission_mode: mode } : cur));
    // Les sessions qui suivaient l'ancien mode par défaut l'ont gardé : on relit tout.
    for (const p of projects) refreshSessions(p.id);
    // Le backend a déjà enregistré le mode dans les réglages (sauf Yolo, propre à la session).
    if (mode !== "yolo") setSettings((cur) => (cur ? { ...cur, permission_mode: mode } : cur));
    return true;
  }

  /**
   * Change le moteur de la conversation ouverte, entre deux tours. Un agent CLI répond dans le fil
   * s'il sait y converser, sinon son terminal remplace le fil ; le modèle local (null) reprend la
   * conversation où elle en est. Renvoie false si le moteur n'a pas changé.
   */
  async function setAgent(agent: string | null) {
    if (!active) return false;
    const view = views.current.get(active.id);
    if (agent && view && sharesHistory(view.blocks, agent)) {
      const name = agentName(agents, agent);
      const ok = await ask({
        title: `Confier cette conversation à ${name} ?`,
        message: `${name} n'a pas vu ce qui s'est passé ici sans lui. Avec ton prochain message, Willy lui enverra un compte rendu : tes demandes, les réponses et la liste des fichiers modifiés. Cela part chez son fournisseur, sur ton abonnement.`,
        confirmLabel: `Confier à ${name}`,
      });
      if (!ok) return false;
    }
    try {
      const s = await api.setSessionAgent(active.id, agent);
      const v = views.current.get(s.id);
      if (v) v.agent = s.agent;
      setInTerminal(s.id, false);
      setActive((cur) => (cur && cur.id === s.id ? s : cur));
      refreshSessions(s.project_id);
      return true;
    } catch (e) {
      showError("Impossible de changer de moteur", e);
      return false;
    }
  }

  /** Choisit un modèle local ; si un agent CLI menait la conversation, elle lui revient d'abord. */
  async function setLocalModel(model: string) {
    if (!settings || (active?.agent && !(await setAgent(null)))) return;
    updateSettings({ roles: { ...settings.roles, main: { ...settings.roles.main, model } } });
  }

  return { inTerminal, setInTerminal, setMode, setModeOf, setAgent, setLocalModel };
}
