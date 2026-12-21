import { useState, type Dispatch, type RefObject, type SetStateAction } from "react";
import { api, type AgentInfo, type Bot, type Overseer, type PermissionMode, type Project, type Session, type SessionModel, type Settings } from "../api";
import { agentName, botOf, cliOf, goesOut, inSession, serverOfBot, sharesHistory, type Lead } from "../bots";
import type { SessionView } from "../blocks";
import type { Patch } from "../patch";
import type { ConfirmOptions } from "../components/Confirm";

interface Options {
  active: Session | null;
  setActive: Dispatch<SetStateAction<Session | null>>;
  projects: Project[];
  settings: Settings | null;
  setSettings: Dispatch<SetStateAction<Settings | null>>;
  updateSettings: (patch: Patch<Settings>) => void;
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
   * Un bot en ligne qui arrive dans une conversation commencée en reçoit le compte rendu : il quitte
   * la machine, donc on demande. Un bot déjà présent a été accepté à son arrivée.
   */
  function mayJoin(session: Session, bot: Bot) {
    const view = views.current.get(session.id);
    if (session.bots.includes(bot.id) || !view || !sharesHistory(view.blocks, bot, settings)) return Promise.resolve(true);
    const server = serverOfBot(bot, settings);
    const where = server ? `sur ${server.name} (${server.base_url})` : `chez le fournisseur de ${agentName(agents, cliOf(bot) ?? "")}, sur ton abonnement`;
    return ask({
      title: `Inviter ${bot.name} dans cette conversation ?`,
      message: `${bot.name} n'a pas vu ce qui s'est passé ici sans lui. À son premier tour, Willy lui enverra un compte rendu : tes demandes, les réponses et la liste des fichiers modifiés. Cela part ${where}.`,
      confirmLabel: `Inviter ${bot.name}`,
    });
  }

  /** Applique un changement de bots à la session ouverte. Faux s'il est refusé. */
  async function change(request: () => Promise<Session>, failed = "Impossible de changer les bots de cette session") {
    try {
      const s = await request();
      setActive((cur) => (cur && cur.id === s.id ? s : cur));
      refreshSessions(s.project_id);
      return s;
    } catch (e) {
      showError(failed, e);
      return null;
    }
  }

  /** Fait entrer un bot dans la session ouverte. Faux si on y renonce. */
  async function invite(id: string) {
    if (!active || !(await mayJoin(active, botOf(settings?.bots ?? [], id)))) return false;
    return !!(await change(() => api.inviteBot(active.id, id)));
  }

  async function dismiss(id: string) {
    if (active) await change(() => api.dismissBot(active.id, id));
  }

  /**
   * Change qui mène la conversation ouverte, entre deux tours : un bot, qui la reprend où elle en est,
   * ou (si elle est vide) un agent CLI, dont le terminal remplace le fil.
   */
  async function setLead(lead: Lead) {
    if (!active) return;
    if ("bot" in lead && !(await mayJoin(active, botOf(settings?.bots ?? [], lead.bot)))) return;
    const s = await change(() => ("bot" in lead ? api.setSessionLead(active.id, lead.bot) : api.setSessionAgent(active.id, lead.agent)));
    if (s) setInTerminal(s.id, false);
  }

  /** Nomme le superviseur du salon ouvert ; null : plus aucun. Un bot absent du salon y est d'abord invité. */
  async function setOverseer(overseer: Overseer | null) {
    if (!active) return;
    if (overseer && !active.bots.includes(overseer.bot) && !(await invite(overseer.bot))) return;
    await change(() => api.setOverseer(active.id, overseer));
  }

  /** Le modèle de ce bot dans la session ouverte seulement ; null : celui de ses réglages. */
  async function setBotModel(id: string, model: SessionModel | null) {
    if (!active) return;
    const usual = botOf(settings?.bots ?? [], id);
    const { [id]: _, ...others } = active.models;
    const [before, after] = [active, { ...active, models: model ? { ...others, [id]: model } : others }].map((s) => inSession(usual, s, settings));
    // Un modèle en ligne reçoit toute la conversation à chaque tour : elle sortirait de chez l'utilisateur.
    const server = serverOfBot(after, settings);
    const leaves = !!server && goesOut(after, settings) && !goesOut(before, settings) && !!views.current.get(active.id)?.blocks.length;
    const ok =
      !leaves ||
      (await ask({
        title: `Passer ${usual.name} sur ${after.engine.model} ?`,
        message: `À son prochain tour, ${usual.name} enverra toute cette conversation à ${server.name} (${server.base_url}) : tes demandes, les réponses et les fichiers qu'il lira.`,
        confirmLabel: `Passer sur ${server.name}`,
      }));
    if (ok) await change(() => api.setSessionModel(active.id, id, model), "Impossible de changer de modèle");
  }

  /** Choisit le modèle local, celui de l'agent principal. */
  function setLocalModel(model: string) {
    updateSettings(({ roles }) => ({ roles: { ...roles, main: { ...roles.main, model } } }));
  }

  return { inTerminal, setInTerminal, setMode, setModeOf, setLead, invite, dismiss, setOverseer, setLocalModel, setBotModel };
}
