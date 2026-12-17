import { useState, type Dispatch, type RefObject, type SetStateAction } from "react";
import { api, type AgentInfo, type PermissionMode, type Project, type Session, type Settings } from "../api";
import { agentName, botOf, cliOf, LOCAL, sharesHistory, type Lead } from "../bots";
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

/** Qui mène la session ouverte, et avec quelle liberté : son bot, le modèle local, le mode d'autorisation. */
export function useEngine({ active, setActive, projects, settings, setSettings, updateSettings, agents, views, refreshSessions, ask, showError }: Options) {
  /** Sessions dont on regarde en ce moment le bot dans le terminal de son agent CLI, au lieu du fil. */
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
   * Change qui mène la conversation ouverte, entre deux tours : un bot, qui la reprend où elle en est,
   * ou (si elle est vide) un agent CLI, dont le terminal remplace le fil. Faux si rien n'a changé.
   */
  async function setLead(lead: Lead) {
    if (!active) return false;
    const view = views.current.get(active.id);
    const bot = "bot" in lead ? botOf(settings?.bots ?? [], lead.bot) : null;
    if (bot && view && sharesHistory(view.blocks, bot)) {
      const ok = await ask({
        title: `Confier cette conversation à ${bot.name} ?`,
        message: `${bot.name} n'a pas vu ce qui s'est passé ici sans lui. Avec ton prochain message, Willy lui enverra un compte rendu : tes demandes, les réponses et la liste des fichiers modifiés. Cela part chez le fournisseur de ${agentName(agents, cliOf(bot) ?? "")}, sur ton abonnement.`,
        confirmLabel: `Confier à ${bot.name}`,
      });
      if (!ok) return false;
    }
    try {
      const s = "bot" in lead ? await api.setSessionLead(active.id, lead.bot) : await api.setSessionAgent(active.id, lead.agent);
      setInTerminal(s.id, false);
      setActive((cur) => (cur && cur.id === s.id ? s : cur));
      refreshSessions(s.project_id);
      return true;
    } catch (e) {
      showError("Impossible de changer qui répond ici", e);
      return false;
    }
  }

  /** Choisit le modèle local ; si un autre menait la conversation, elle revient d'abord au bot de ce modèle. */
  async function setLocalModel(model: string) {
    if (!settings || (active && active.lead !== LOCAL && !(await setLead({ bot: LOCAL })))) return;
    updateSettings({ roles: { ...settings.roles, main: { ...settings.roles.main, model } } });
  }

  return { inTerminal, setInTerminal, setMode, setModeOf, setLead, setLocalModel };
}
