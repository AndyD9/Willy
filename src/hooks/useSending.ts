import type { RefObject } from "react";
import { api, type Draft, type Session } from "../api";
import { files, later } from "../appHelpers";
import { lastUserBlock, userBlocksAfter, type SessionView, type UserBlock } from "../blocks";
import type { ConfirmOptions } from "../components/Confirm";
import type { ComposerState } from "./useComposer";
import type { Compare } from "./useCompare";

interface Options {
  active: Session | null;
  views: RefObject<Map<string, SessionView>>;
  composer: ComposerState;
  compare: Compare;
  sendTo: (sessionId: string, text: string, attachments: string[]) => Promise<void>;
  rewindAndSend: (sessionId: string, replacement: Draft, from: { block: UserBlock; back: number; restore: boolean }) => Promise<void>;
  refreshSessions: (projectId: string) => Promise<void>;
  selectSession: (s: Session) => Promise<unknown>;
  ask: (o: ConfirmOptions) => Promise<boolean>;
  showError: (title: string, e: unknown) => Promise<void>;
}

export type Sending = ReturnType<typeof useSending>;

/**
 * L'envoi depuis la zone de saisie : message ordinaire, demande à plusieurs bots, ou nouvelle
 * version d'un message déjà envoyé (la conversation reprend de là, ici ou dans une session neuve).
 */
export function useSending({ active, views, composer, compare, sendTo, rewindAndSend, refreshSessions, selectSession, ask, showError }: Options) {
  const { editing, restore, restorable, fill, stopEditing } = composer;

  async function send(text: string, attachments: string[]) {
    if (!active) return;
    if (compare.bots) {
      // Rien n'est parti : la demande revient dans la zone de saisie.
      if (!(await compare.launch(text, attachments))) fill(text, attachments);
      return;
    }
    if (editing) return sendEdited(active, editing, text, attachments);
    await sendTo(active.id, text, attachments);
  }

  async function sendEdited(session: Session, block: UserBlock, text: string, attachments: string[]) {
    const v = views.current.get(session.id);
    const back = v ? userBlocksAfter(v.blocks, block) : null;
    if (back === null) {
      stopEditing();
      // Rien n'est parti : la nouvelle version revient dans la zone de saisie.
      fill(text, attachments);
      await showError("Impossible de modifier ce message", "Le fil a changé depuis : choisis à nouveau le message à modifier.");
      return;
    }
    // Revenir sur le dernier message est courant et se refait ; plus haut, on perd des échanges.
    if (back > 0 && !(await confirmRewind(back))) {
      fill(text, attachments);
      return;
    }
    stopEditing();
    await rewindAndSend(session.id, { text, attachments }, { block, back, restore });
  }

  function confirmRewind(back: number) {
    const restored = `${files(restorable.length)} ${restorable.length > 1 ? "reviennent à leur" : "revient à son"} état d'avant : ${restorable.join(", ")}.`;
    return ask({
      title: "Reprendre la conversation de ce message ?",
      message: `Willy retire du fil ${later(back)}. ${restore ? restored : "Les fichiers modifiés entre-temps ne sont pas restaurés."}`,
      confirmLabel: "Reprendre d'ici",
      danger: true,
    });
  }

  /** Charge un message dans la zone de saisie pour le modifier ; à l'envoi, la conversation reprend de là. */
  function edit(block: UserBlock) {
    if (!active) return;
    const v = views.current.get(active.id);
    const back = v && !v.running ? userBlocksAfter(v.blocks, block) : null;
    if (back === null) return;
    composer.startEditing(block);
    // Sans réponse, la case « remettre les fichiers » ne s'affiche pas : on modifie comme avant.
    api.restorableFiles(active.id, block.text, back).then((files) => composer.offerRestore(block, files), () => {});
  }

  function editLast() {
    const v = active && views.current.get(active.id);
    const last = v ? lastUserBlock(v.blocks) : null;
    if (last) edit(last);
  }

  /** Ouvre une session neuve qui reprend la conversation jusqu'au message en cours de modification. */
  async function fork() {
    if (!active || !editing) return;
    const back = userBlocksAfter(views.current.get(active.id)?.blocks ?? [], editing);
    if (back === null) return;
    try {
      const forked = await api.forkSession(active.id, editing.text, back);
      stopEditing();
      await refreshSessions(forked.session.project_id);
      await selectSession(forked.session);
      fill(forked.text, forked.attachments);
    } catch (e) {
      showError("Impossible de reprendre dans une nouvelle session", e);
    }
  }

  return { send, edit, editLast, fork };
}
