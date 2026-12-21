import { useState } from "react";
import type { Bot } from "../api";
import { cliOf } from "../bots";
import { SpeakerBadge, speakerOfBot } from "../speaker";
import { Dialog } from "./Dialog";

/**
 * Choix des bots d'une comparaison : la prochaine demande part chez chacun, dans sa session isolée.
 * `chosen` : la comparaison déjà préparée, s'il y en a une.
 */
export function BotsDialog(p: {
  /** Les bots qui peuvent répondre maintenant. */
  bots: Bot[];
  aiOf: (bot: Bot) => string;
  /** Par où il passe : chez toi, en ligne, ton abonnement. */
  whereOf: (bot: Bot) => string;
  chosen: string[] | null;
  /** Les bots à comparer, ou null pour y renoncer. */
  onChoose: (bots: string[] | null) => void;
  onClose: () => void;
}) {
  const [picked, setPicked] = useState(() => new Set(p.chosen ?? p.bots.map((b) => b.id)));
  const bots = p.bots.map((b) => b.id).filter((id) => picked.has(id));
  const toggle = (id: string) =>
    setPicked((cur) => {
      const next = new Set(cur);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  return (
    <Dialog
      title="Comparer plusieurs bots"
      size="w-112"
      onClose={p.onClose}
      footer={
        <>
          {p.chosen && (
            <button className="btn mr-auto" onClick={() => p.onChoose(null)}>
              Ne plus comparer
            </button>
          )}
          <button className="btn" onClick={p.onClose}>
            Annuler
          </button>
          <button className="btn btn-primary" disabled={bots.length < 2} onClick={() => p.onChoose(bots)}>
            Comparer {bots.length >= 2 ? `${bots.length} bots` : ""}
          </button>
        </>
      }
    >
      <div className="px-4 py-4 flex flex-col gap-3">
        <p className="text-xs leading-5 text-muted">
          Ta prochaine demande partira en même temps chez chaque bot coché. Chacun travaille dans sa session isolée, sur
          sa propre branche git, sans toucher à ton dossier. Tu compares ensuite, et tu gardes le meilleur travail.
        </p>
        {p.bots.map((b) => (
          <label key={b.id} className="flex items-center gap-3 text-xs cursor-pointer">
            <input type="checkbox" checked={picked.has(b.id)} onChange={() => toggle(b.id)} />
            <SpeakerBadge speaker={speakerOfBot(b)} />
            <span className="min-w-0">
              {b.name}
              <span className="block text-faint leading-5 truncate">
                <span className={cliOf(b) === null ? "font-mono" : ""}>{p.aiOf(b)}</span> · {p.whereOf(b)}
              </span>
            </span>
          </label>
        ))}
      </div>
    </Dialog>
  );
}
