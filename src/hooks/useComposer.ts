import { useRef, useState } from "react";
import type { Draft } from "../api";
import type { UserBlock } from "../blocks";

export type ComposerState = ReturnType<typeof useComposer>;

/** Ce qui arrive dans la zone de saisie sans y être tapé : texte rendu, citation, message à modifier. */
export function useComposer() {
  const [draft, setDraft] = useState<(Draft & { nonce: number }) | null>(null);
  /** Passage d'une réponse à citer. */
  const [quote, setQuote] = useState<{ text: string; nonce: number } | null>(null);
  /** Message de la session ouverte en cours de modification : la conversation reprendra de là. */
  const [editing, setEditing] = useState<UserBlock | null>(null);
  /** Fichiers écrits par l'agent depuis ce message, et si l'utilisateur veut les remettre en état à l'envoi. */
  const [restorable, setRestorable] = useState<string[]>([]);
  const [restore, setRestore] = useState(false);

  /** Met ce message dans la zone de saisie, à la place de ce qui s'y trouve. */
  const fill = (text: string, attachments: string[] = []) => setDraft({ text, attachments, nonce: Date.now() });

  const edited = useRef<UserBlock | null>(null);
  edited.current = editing;

  /** Les fichiers à remettre en état pour ce message, si c'est encore lui qu'on modifie quand la réponse arrive. */
  const offerRestore = (block: UserBlock, files: string[]) => edited.current === block && setRestorable(files);

  function startEditing(block: UserBlock) {
    edited.current = block;
    fill(block.text, block.attachments);
    setEditing(block);
    setRestore(false);
    setRestorable([]);
  }

  function stopEditing() {
    setEditing(null);
    setRestorable([]);
    setRestore(false);
    setDraft(null);
  }

  return {
    draft,
    fill,
    quote,
    quoteText: (text: string) => setQuote({ text, nonce: Date.now() }),
    editing,
    startEditing,
    stopEditing,
    restorable,
    offerRestore,
    restore,
    setRestore,
  };
}
