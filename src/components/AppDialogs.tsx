import { ASSISTANT_PROJECT, type Session, type Settings } from "../api";
import { userBlocksAfter } from "../blocks";
import type { Agents } from "../hooks/useAgents";
import type { Compare } from "../hooks/useCompare";
import type { ComposerState } from "../hooks/useComposer";
import type { Files } from "../hooks/useFiles";
import type { Panels } from "../hooks/usePanels";
import type { Room } from "../hooks/useRoom";
import type { ReplayState } from "../hooks/useReplay";
import { lazyNamed } from "../lazy";
import { aiOf, onlyTalks, readyBots, whereOf } from "../bots";
import type { OpenSession } from "../openSession";
import type { Speakers } from "../speaker";

// Chargés à la première utilisation : ils ne pèsent pas sur le démarrage.
const ChangesDialog = lazyNamed(() => import("./ChangesDialog").then((m) => m.ChangesDialog));
const FileEditor = lazyNamed(() => import("./FileEditor").then((m) => m.FileEditor));
const ReplayDialog = lazyNamed(() => import("./ReplayDialog").then((m) => m.ReplayDialog));
const RestoreDialog = lazyNamed(() => import("./RestoreDialog").then((m) => m.RestoreDialog));
const SummaryDialog = lazyNamed(() => import("./SummaryDialog").then((m) => m.SummaryDialog));
const DocsDialog = lazyNamed(() => import("./DocsDialog").then((m) => m.DocsDialog));
const ChangelogDialog = lazyNamed(() => import("./ChangelogDialog").then((m) => m.ChangelogDialog));
const CompareDialog = lazyNamed(() => import("./CompareDialog").then((m) => m.CompareDialog));
const BotsDialog = lazyNamed(() => import("./BotsDialog").then((m) => m.BotsDialog));
const ProposalDialog = lazyNamed(() => import("./room/ProposalDialog").then((m) => m.ProposalDialog));
const NewObjective = lazyNamed(() => import("./objectives/NewObjective").then((m) => m.NewObjective));

interface Props {
  open: OpenSession | null;
  settings: Settings | null;
  panels: Panels;
  room: Room;
  agents: Agents;
  speakers: Speakers;
  compare: Compare;
  composer: ComposerState;
  replay: ReplayState;
  files: Files;
  running: Set<string>;
  waiting: Set<string>;
  version: string;
  selectSession: (s: Session) => Promise<unknown>;
  refreshSessions: (projectId: string) => Promise<void>;
  refreshChanges: (sessionId: string) => void;
}

/** Les fenêtres posées par-dessus l'app : modifications, éditeur, comparaison, nouvel objectif… */
export function AppDialogs(p: Props) {
  const { open, settings, panels, room, compare, composer, replay, files, selectSession, refreshChanges } = p;
  const { dialog, closeDialog } = panels;
  return (
    <>
      {open && (
        <>
          {dialog === "changes" && (
            <ChangesDialog
              session={open.session}
              initialFile={panels.diffFile}
              onClose={() => {
                closeDialog();
                refreshChanges(open.session.id);
              }}
            />
          )}
          {files.edited && (
            <FileEditor
              key={files.edited.abs}
              sessionId={open.session.id}
              file={files.edited}
              onReveal={files.reveal}
              onSaved={() => refreshChanges(open.session.id)}
              onClose={files.closeEditor}
            />
          )}
          {dialog === "restore" && composer.editing && (
            <RestoreDialog
              sessionId={open.session.id}
              expected={composer.editing.text}
              back={userBlocksAfter(open.view.blocks, composer.editing) ?? 0}
              onClose={closeDialog}
            />
          )}
          {replay.pending && (
            <ReplayDialog
              replay={replay.pending}
              onConfirm={replay.confirm}
              onFork={open.session.worktree ? undefined : replay.fork}
              onClose={replay.cancel}
            />
          )}
          {dialog === "summary" && <SummaryDialog sessionId={open.session.id} onClose={closeDialog} />}
          {dialog === "docs" && settings && <DocsDialog project={open.project} settings={settings} onClose={closeDialog} />}
        </>
      )}
      {dialog === "bots" && settings && (
        <BotsDialog
          bots={readyBots(settings, p.agents.agents)}
          aiOf={(bot) => aiOf(bot, settings, p.agents.agents)}
          whereOf={(bot) => whereOf(bot, settings)}
          chosen={compare.bots}
          onChoose={(bots) => {
            compare.setBots(bots);
            closeDialog();
          }}
          onClose={closeDialog}
        />
      )}
      {room.edited && (
        <ProposalDialog
          key={room.edited.id}
          proposal={room.edited}
          bots={readyBots(settings, p.agents.agents)}
          canWrite={(bot) => !onlyTalks(bot, settings)}
          launching={room.launching !== null}
          onLaunch={(plan) => room.edited && room.launch(room.edited, plan)}
          onClose={() => room.edit(null)}
        />
      )}
      {dialog === "compare" && open && open.batch.length > 1 && (
        <CompareDialog
          sessions={open.batch}
          activeId={open.session.id}
          running={p.running}
          waiting={p.waiting}
          speakerOf={(s) => p.speakers.of(s.lead)}
          onOpen={(s) => {
            closeDialog();
            selectSession(s);
          }}
          onDiff={async (s) => {
            await selectSession(s);
            panels.openDialog("changes");
          }}
          onKeep={async (s) => {
            if (!(await compare.keep(s))) return;
            // Les autres sessions ont pu être supprimées, celle qui était ouverte comprise.
            closeDialog();
            selectSession(s);
          }}
          onClose={closeDialog}
        />
      )}
      {panels.newObjective && (
        <NewObjective
          onClose={() => panels.setNewObjective(false)}
          onCreated={async (s) => {
            panels.setNewObjective(false);
            await p.refreshSessions(ASSISTANT_PROJECT);
            await selectSession(s);
          }}
        />
      )}
      {dialog === "changelog" && <ChangelogDialog version={p.version} onClose={closeDialog} />}
    </>
  );
}
