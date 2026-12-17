import { useId, useState } from "react";
import type { Bot, Proposal, SessionPlan } from "../../api";
import { BotTile } from "../../speaker";
import { Dialog } from "../Dialog";
import { Spinner } from "../icons";
import { SelectBox } from "../SelectBox";

/** Retoucher une session proposée avant de la lancer : ce qu'il faut faire, qui écrit, qui relit. */
export function ProposalDialog({ proposal, bots, canWrite, launching, onLaunch, onClose }: {
  proposal: Proposal;
  /** Les bots qui peuvent répondre maintenant. */
  bots: Bot[];
  /** Son modèle sait appeler des outils : sans eux, il ne peut que relire. */
  canWrite: (bot: Bot) => boolean;
  launching: boolean;
  onLaunch: (plan: SessionPlan) => void;
  onClose: () => void;
}) {
  const [title, setTitle] = useState(proposal.title);
  const [task, setTask] = useState(proposal.task);
  const writers = bots.filter(canWrite);
  const [lead, setLead] = useState(() => (writers.some((b) => b.id === proposal.lead) ? proposal.lead : (writers[0]?.id ?? "")));
  /** Dans l'ordre où ils reliront. */
  const [chosen, setChosen] = useState(() => proposal.reviewers.filter((id) => bots.some((b) => b.id === id)));
  const reviewers = chosen.filter((id) => id !== lead);
  const id = useId();
  const toggle = (bot: string) => setChosen((cur) => (cur.includes(bot) ? cur.filter((b) => b !== bot) : [...cur, bot]));
  const ready = !!title.trim() && !!task.trim() && !!lead && !launching;
  return (
    <Dialog
      title="Modifier la session proposée"
      size="w-full max-w-xl max-h-[88vh]"
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose}>
            Annuler
          </button>
          <button className="btn btn-primary" disabled={!ready} onClick={() => onLaunch({ title: title.trim(), task: task.trim(), lead, reviewers })}>
            {launching && <Spinner />} Lancer la session
          </button>
        </>
      }
    >
      <div className="flex-1 min-h-0 overflow-y-auto flex flex-col gap-4 p-4">
        <label className="flex flex-col gap-2 text-sm font-medium">
          Titre
          <input className="field font-normal" value={title} onChange={(e) => setTitle(e.target.value)} />
        </label>
        <div className="flex flex-col gap-2">
          <label htmlFor={`${id}-task`} className="text-sm font-medium">
            Demande
          </label>
          <textarea id={`${id}-task`} className="field h-48 py-2 resize-none" value={task} autoFocus onChange={(e) => setTask(e.target.value)} />
          <p className="text-xs text-muted">Les bots de la session n'ont pas lu le salon : ils ne sauront que ce qui est écrit ici.</p>
        </div>
        <div className="flex flex-col gap-2">
          <label htmlFor={`${id}-lead`} className="text-sm font-medium">
            Qui écrit
          </label>
          <SelectBox id={`${id}-lead`} box="w-full" className="field" value={lead} onChange={(e) => setLead(e.target.value)}>
            {writers.map((b) => (
              <option key={b.id} value={b.id}>
                {b.name}
              </option>
            ))}
          </SelectBox>
        </div>
        {bots.length > 1 && (
          <fieldset className="flex flex-col">
            <legend className="pb-1 text-sm font-medium">Qui relit ensuite</legend>
            {bots
              .filter((b) => b.id !== lead)
              .map((b) => (
                <label key={b.id} className="flex items-center gap-3 min-h-10 text-sm cursor-pointer">
                  <input type="checkbox" checked={reviewers.includes(b.id)} onChange={() => toggle(b.id)} />
                  <BotTile face={b} size="sm" />
                  {b.name}
                  {reviewers.length > 1 && reviewers.includes(b.id) && <span className="text-xs text-muted">{reviewers.indexOf(b.id) === 0 ? "en premier" : `en ${reviewers.indexOf(b.id) + 1}e`}</span>}
                </label>
              ))}
          </fieldset>
        )}
      </div>
    </Dialog>
  );
}
