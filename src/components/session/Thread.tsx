import { api } from "../../api";
import { hasPendingPermission, lastUserBlock } from "../../blocks";
import type { useStickToBottom } from "../../hooks/useStickToBottom";
import { ActivityLine } from "../Activity";
import { ArrowDown } from "../icons";
import { BlockList } from "../Transcript";
import { TranscriptActionsProvider, type RoomActions } from "../transcript/actions";
import { SelectionReply } from "../transcript/SelectionReply";
import { goesOut } from "../../bots";
import { EmptyChat, EmptyRoom, EmptySession } from "../Welcome";
import { COLUMN, type SessionProps } from "./props";

type Props = Pick<SessionProps, "open" | "server" | "composer" | "sending" | "replay" | "context" | "files" | "panels" | "onRetry" | "room" | "running" | "waiting" | "sessions" | "selectSession"> & {
  scroll: ReturnType<typeof useStickToBottom>;
};

/** Le fil de la conversation, ou l'accueil d'une session encore vide. */
export function Thread({ open, server, composer, sending, replay, context, files, panels, onRetry, scroll, ...p }: Props) {
  const { session, view, project, chat, agent, empty } = open;
  const room: RoomActions | undefined = open.room
    ? {
        ...{ proposals: view.proposals, isolated: project.is_git, running: p.running, waiting: p.waiting, launching: p.room.launching },
        onLaunch: p.room.launch,
        onEdit: p.room.edit,
        onIgnore: p.room.ignore,
        onOpen: (id) => {
          const launched = p.sessions[project.id]?.find((s) => s.id === id);
          if (launched) p.selectSession(launched);
        },
      }
    : undefined;
  const last = lastUserBlock(view.blocks);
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
            chat ? <EmptyChat /> : room ? <EmptyRoom projectName={project.name} online={open.members.filter((b) => goesOut(b, server.settings))} /> : <EmptySession projectName={project.name} branch={session.branch} looseDir={project.loose ? project.path : undefined} />
          ) : (
            <TranscriptActionsProvider
              value={{
                onOpenFile: files.openFile,
                onQuote: composer.quoteText,
                loadImage: server.settings?.show_images ? (name) => api.readImage(session.id, name) : undefined,
                canRewind: open.canRewind,
                onEdit: sending.edit,
                onReplay: replay.replay,
                onRetry: last && open.canRewind(last) ? onRetry : undefined,
                room,
                onEditSummary: view.running || agent ? undefined : () => panels.openDialog("summary"),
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
