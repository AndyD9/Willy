// Un bloc du fil : message de l'utilisateur, réponse de l'agent, outil, résumé, erreur ou avis.
import { useContext, useState, type ReactNode } from "react";
import { originLabel, proposedBy, STOPPED, STOPPED_LINE, type Block } from "../../blocks";
import { Chevron, FileIcon, Folder, Pencil, Quote, Refresh, Spark, Spinner, Star } from "../icons";
import { ProposalCard, ReportRow } from "../room/Proposals";
import { ReasoningLine, ReasoningText } from "./Reasoning";
import { Actions } from "./actions";
import { CopyButton, Markdown } from "./Markdown";
import { QUOTABLE } from "./SelectionReply";
import { PermissionCard } from "./Permission";
import { SubAgent } from "./ActionLines";
import { Pictures } from "./ToolImages";
import { mentions } from "../../mentions";
import { SpeakerBadge, useCitable, useIsOverseer, useSpeakerOf } from "../../speaker";

/** Action sur un message, en icône sous celui-ci : son nom est dans l'infobulle. */
function IconAction({ label, title, onClick, children }: { label: string; title: string; onClick: () => void; children: ReactNode }) {
  return (
    <button className="flex items-center h-6 px-1 rounded-sm text-faint hover:text-fg hover:bg-hover" aria-label={label} title={title} onClick={onClick}>
      {children}
    </button>
  );
}

/** « Citer » : reprend le message en citation dans la zone de saisie, pour y répondre point par point. */
function QuoteButton({ onClick }: { onClick: () => void }) {
  return (
    <IconAction label="Citer" title="Citer ce message dans ton prochain message (pour un passage seulement, sélectionne-le)" onClick={onClick}>
      <Quote />
    </IconAction>
  );
}

/** Le texte d'un message, les bots cités dans leur couleur. */
function Cited({ text }: { text: string }) {
  return mentions(text, useCitable()).map((part, i) =>
    part.cite ? (
      <span key={i} className="cite" data-tint={part.cite.color}>
        {part.text}
      </span>
    ) : (
      part.text
    ),
  );
}

/** Réponse de l'agent. Réflexion, copie et citation : au survol, sous le texte. */
function AssistantText({ text, reasoning, streaming }: { text: string; reasoning: string; streaming: boolean }) {
  const [thinking, setThinking] = useState(false);
  const { onQuote } = useContext(Actions);
  return (
    <div className="group/msg relative">
      {thinking && (
        <div className="mb-2">
          <ReasoningText text={reasoning} />
        </div>
      )}
      <div className="md selectable" {...{ [QUOTABLE]: "" }}>
        <Markdown text={text} />
      </div>
      {!streaming && (
        // Posées sur le coin du texte, au survol : elles ne réservent aucune place sous la réponse.
        <div className="absolute right-0 bottom-0 flex gap-1 rounded-sm bg-bg opacity-0 group-hover/msg:opacity-100 focus-within:opacity-100">
          {reasoning && (
            <IconAction label="Réflexion" title={thinking ? "Cacher la réflexion" : "Voir la réflexion"} onClick={() => setThinking(!thinking)}>
              <Spark />
            </IconAction>
          )}
          <CopyButton get={() => text} />
          {onQuote && <QuoteButton onClick={() => onQuote(text)} />}
        </div>
      )}
    </div>
  );
}

function SummaryDivider({ text, covered, pending, onEdit }: { text: string; covered: number; pending: boolean; onEdit?: () => void }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="py-1">
      <div className="flex items-center gap-3 text-xs text-faint">
        <div className="flex-1 border-t border-dashed border-line" />
        {pending ? (
          <span className="flex items-center gap-2">
            <Spinner className="size-4" /> Résumé du contexte en cours…
          </span>
        ) : (
          <button className="flex items-center gap-1 h-6 hover:text-muted" aria-expanded={open} onClick={() => setOpen(!open)}>
            <Chevron open={open} />
            Contexte résumé{covered ? ` (${covered} messages)` : ""} : le modèle ne voit plus que ce résumé et la suite
          </button>
        )}
        <div className="flex-1 border-t border-dashed border-line" />
      </div>
      {open && (
        <div className="md selectable mt-3 text-xs text-muted rounded-lg frame bg-panel px-3 py-2">
          <Markdown text={text} />
          {onEdit && (
            <button className="btn btn-sm btn-ghost mt-2 -ml-2" title="Le modèle lira ta version à la place" onClick={onEdit}>
              Corriger le résumé
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** `reasoning` : réflexion qui précédait un outil, rattachée à sa carte. */
export function BlockView({ block, last, reasoning }: { block: Block; last?: boolean; reasoning?: string }) {
  const actions = useContext(Actions);
  const rewindable = block.kind === "user" && !block.origin && !!actions.canRewind?.(block);
  switch (block.kind) {
    case "user":
      return (
        <div className="flex flex-col items-end gap-1">
          {block.origin && <span className="text-xs text-faint">{originLabel(block.origin)}</span>}
          {/* Ta bulle, à droite, à l'encre ; celle d'un superviseur reste claire. */}
          <div
            // Pièces jointes et images `sm`, à 12 px du bord.
            className={`max-w-[85%] p-3 text-sm rounded-lg rounded-br-sm ${
              block.origin ? "frame frame-line-strong bg-panel" : "bg-raised text-fg"
            }`}
          >
            {block.attachments.length > 0 && (
              <div className={`flex flex-wrap gap-2 ${block.text ? "mb-2" : ""}`}>
                {block.attachments.map((p) => (
                  <span
                    key={p}
                    className="inline-flex items-center gap-1 rounded-sm text-xs font-mono text-fg bg-bg px-2 py-1"
                  >
                    {p.endsWith("/") ? <Folder className="size-3" /> : <FileIcon className="size-3" />}
                    {p}
                  </span>
                ))}
              </div>
            )}
            {block.text && (
              <div className="whitespace-pre-wrap selectable" {...{ [QUOTABLE]: "" }}>
                <Cited text={block.text} />
              </div>
            )}
            <Pictures names={block.images ?? []} className="mt-2" rounded="rounded-sm" />
          </div>
          <div className="flex justify-end gap-1">
            {rewindable && actions.onReplay && (
              <IconAction
                label="Rejouer"
                title={
                  last
                    ? "Rejouer : renvoyer ce message tel quel, sa réponse est remplacée"
                    : "Rejouer : reprendre la conversation d'ici en renvoyant ce message tel quel (confirmation avant de retirer la suite)"
                }
                onClick={() => actions.onReplay?.(block)}
              >
                <Refresh />
              </IconAction>
            )}
            {rewindable && actions.onEdit && (
              <IconAction
                label="Modifier"
                title={
                  last
                    ? "Modifier ce message et relancer (↑ dans la zone de saisie vide)"
                    : "Modifier ce message et reprendre la conversation d'ici : la suite est retirée du fil"
                }
                onClick={() => actions.onEdit?.(block)}
              >
                <Pencil />
              </IconAction>
            )}
            {block.text && actions.onQuote && <QuoteButton onClick={() => actions.onQuote?.(block.text)} />}
            {block.text && <CopyButton get={() => block.text} />}
          </div>
        </div>
      );
    case "assistant":
      return (
        block.text ? (
          <AssistantText text={block.text} reasoning={block.reasoning} streaming={block.streaming} />
        ) : block.reasoning ? (
          <ReasoningLine text={block.reasoning} streaming={block.streaming} />
        ) : null
      );
    case "tool":
      // Les autres outils sont réunis en une ligne (voir `clusterActions`).
      if (block.name === "task") return <SubAgent tool={block} reasoning={reasoning} />;
      return proposedBy(block) ? <ProposalCard tool={block} /> : <PermissionCard tool={block} />;
    case "report":
      return <ReportRow proposal={block.proposal} text={block.text} />;
    case "summary":
      // Seul le dernier résumé est lu par le modèle : c'est le seul qui se corrige.
      return <SummaryDivider text={block.text} covered={block.covered} pending={block.pending} onEdit={last ? actions.onEditSummary : undefined} />;
    case "error": {
      const stopped = block.message === STOPPED;
      return (
        <div className={`flex gap-3 text-xs ${stopped ? "items-center text-faint" : "items-start rounded-lg frame frame-bad/40 bg-bad/5 px-3 py-2 text-bad"}`}>
          <span className={`min-w-0 selectable ${stopped ? "" : "flex-1"}`}>{stopped ? STOPPED_LINE : block.message}</span>
          {last && actions.onRetry && (
            <button className={`btn btn-sm shrink-0 ${stopped ? "btn-ghost" : "text-fg border-bad/40"}`} onClick={actions.onRetry}>
              <Refresh className="size-3" /> {stopped ? "Relancer" : "Réessayer"}
            </button>
          )}
        </div>
      );
    }
    case "notice":
      return <div className="px-3 py-2 rounded-lg frame bg-panel text-xs text-muted selectable">{block.message}</div>;
  }
}

/**
 * En-tête des réponses d'un même bot, pour les distinguer des messages de l'utilisateur et de celles
 * des autres bots.
 */
export function BotHeader({ bot }: { bot: string | null }) {
  const speaker = useSpeakerOf(bot);
  const overseer = useIsOverseer(bot);
  return (
    <div className="flex items-center gap-3">
      <SpeakerBadge speaker={speaker} />
      <span className="text-sm font-semibold">{speaker.name}</span>
      {overseer && (
        <span className="inline-flex items-center gap-1 text-xs text-muted">
          <Star className="size-3" /> superviseur
        </span>
      )}
    </div>
  );
}
