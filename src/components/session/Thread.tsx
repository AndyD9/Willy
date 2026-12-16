import { api } from "../../api";
import { hasPendingPermission } from "../../blocks";
import type { useStickToBottom } from "../../hooks/useStickToBottom";
import { ActivityLine } from "../Activity";
import { ArrowDown } from "../icons";
import { BlockList } from "../Transcript";
import { TranscriptActionsProvider } from "../transcript/actions";
import { SelectionReply } from "../transcript/SelectionReply";
import { EmptyChat, EmptySession } from "../Welcome";
import { COLUMN, type SessionProps } from "./props";

type Props = Pick<SessionProps, "open" | "server" | "composer" | "sending" | "replay" | "context" | "files" | "panels" | "onRetry"> & {
  scroll: ReturnType<typeof useStickToBottom>;
};

/** Le fil de la conversation, ou l'accueil d'une session encore vide. */
export function Thread({ open, server, composer, sending, replay, context, files, panels, onRetry, scroll }: Props) {
  const { session, view, project, chat, agent, empty } = open;
  // L'agent CLI garde sa propre conversation : rien à y retirer d'ici. Pendant un tour non plus.
  const fixed = view.running || open.byAgent;
  return (
    <div className={`relative min-h-0 flex flex-col ${empty ? "shrink-0" : "flex-1"}`}>
      {scroll.awayFromBottom && (
        <button className="btn absolute z-10 bottom-4 left-1/2 -translate-x-1/2 shadow-xl" onClick={scroll.scrollToBottom}>
          <ArrowDown /> Revenir en bas
        </button>
      )}
      <div ref={scroll.scroller} className="flex-1 overflow-y-scroll" onScroll={scroll.onScroll}>
        {/* La piste de défilement est toujours réservée (overflow-y-scroll), et compensée par
            pr-3 sous le fil, pour que la zone de saisie reste alignée sur la colonne. */}
        <div className={`${COLUMN} min-h-full pt-6 pb-4`}>
          {empty ? (
            chat ? <EmptyChat /> : <EmptySession projectName={project.name} branch={session.branch} />
          ) : (
            <TranscriptActionsProvider
              value={{
                onOpenFile: files.openFile,
                onQuote: composer.quoteText,
                loadImage: server.settings?.show_images ? (name) => api.readImage(session.id, name) : undefined,
                onEdit: fixed ? undefined : sending.edit,
                onReplay: fixed ? undefined : replay.replay,
                onRetry: fixed ? undefined : onRetry,
                onEditSummary: fixed ? undefined : () => panels.openDialog("summary"),
              }}
            >
              <BlockList blocks={view.blocks} running={view.running} />
              <SelectionReply onQuote={composer.quoteText} onPin={agent ? undefined : context.pin} />
            </TranscriptActionsProvider>
          )}
          {view.running && view.activity && !hasPendingPermission(view.blocks) && <ActivityLine activity={view.activity} />}
        </div>
      </div>
    </div>
  );
}
