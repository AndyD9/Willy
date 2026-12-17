import { useState, type RefObject } from "react";
import { api, type Session } from "../api";
import { replayNeedsChoice } from "../appHelpers";
import { userBlocksAfter, type SessionView, type UserBlock } from "../blocks";

/** Un message à rejouer, en attente du choix de l'utilisateur. */
export interface Replay {
  sessionId: string;
  block: UserBlock;
  /** Messages envoyés après lui (0 : c'est le dernier). */
  back: number;
  /** Fichiers écrits par l'agent depuis, que Willy peut remettre en état. */
  restorable: string[];
}

interface Options {
  active: Session | null;
  views: RefObject<Map<string, SessionView>>;
  rewindAndSend: (sessionId: string, replacement: undefined, from: { block: UserBlock; back: number; restore: boolean }) => Promise<void>;
  sendTo: (sessionId: string, text: string, attachments: string[]) => Promise<void>;
  refreshSessions: (projectId: string) => Promise<void>;
  selectSession: (s: Session) => Promise<unknown>;
  showError: (title: string, e: unknown) => Promise<void>;
  /** La conversation va reprendre plus haut : une modification en cours n'a plus de message à viser. */
  onRewind: () => void;
}

export type ReplayState = ReturnType<typeof useReplay>;

/**
 * « Rejouer » : reprend la conversation à un message de l'utilisateur et le renvoie tel quel. Même
 * retour en arrière que « Modifier », sans passer par la zone de saisie ; le choix (fichiers à
 * remettre, nouvelle session) se fait dans une fenêtre quand il y a quelque chose à perdre.
 */
export function useReplay({ active, views, rewindAndSend, sendTo, refreshSessions, selectSession, showError, onRewind }: Options) {
  const [pending, setPending] = useState<Replay | null>(null);

  /** Place du message dans le fil, ou null s'il n'y est plus ou qu'un tour est en cours. */
  function backOf(sessionId: string, block: UserBlock) {
    const v = views.current.get(sessionId);
    return v && !v.running ? userBlocksAfter(v.blocks, block) : null;
  }

  async function replay(block: UserBlock) {
    if (!active) return;
    const sessionId = active.id;
    const back = backOf(sessionId, block);
    if (back === null) return;
    // Sans réponse, rien n'est proposé à restaurer : on rejoue comme « Réessayer ».
    const restorable = await api.restorableFiles(sessionId, block.text, back).catch(() => [] as string[]);
    if (replayNeedsChoice(back, restorable)) setPending({ sessionId, block, back, restorable });
    else await rewind({ sessionId, block, back, restorable }, false);
  }

  /** Le fil a pu bouger pendant que la fenêtre était ouverte (superviseur, tour lancé). */
  async function stillThere(r: Replay) {
    if (backOf(r.sessionId, r.block) === r.back) return true;
    await showError("Impossible de rejouer ce message", "Le fil a changé depuis : choisis à nouveau le message à rejouer.");
    return false;
  }

  async function rewind(r: Replay, restore: boolean) {
    if (!(await stillThere(r))) return;
    onRewind();
    await rewindAndSend(r.sessionId, undefined, { block: r.block, back: r.back, restore });
  }

  /** Rejoue dans cette session : la suite du fil est retirée. */
  async function confirm(restore: boolean) {
    const r = pending;
    setPending(null);
    if (r) await rewind(r, restore);
  }

  /** Rejoue dans une session neuve : celle-ci reste entière, les fichiers ne bougent pas. */
  async function fork() {
    const r = pending;
    setPending(null);
    if (!r || !(await stillThere(r))) return;
    try {
      const forked = await api.forkSession(r.sessionId, r.block.text, r.back);
      await refreshSessions(forked.session.project_id);
      await selectSession(forked.session);
      await sendTo(forked.session.id, forked.text, forked.attachments);
    } catch (e) {
      showError("Impossible de rejouer dans une nouvelle session", e);
    }
  }

  return { pending: pending && pending.sessionId === active?.id ? pending : null, replay, confirm, fork, cancel: () => setPending(null) };
}
