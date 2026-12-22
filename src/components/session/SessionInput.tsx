import { api, serverOf } from "../../api";
import { activeBots, aiOf, botOf, goesOut, onlyTalks, readyBots, serverOfBot, terminalAgents, whereOf, whyMissing } from "../../bots";
import { modelGroups } from "../../botModels";
import { lastUserBlock, pendingPermission, userBlocksAfter } from "../../blocks";
import { Composer } from "../Composer";
import { ConnectorsQuestion } from "../ConnectorsQuestion";
import { ComposerFooter } from "../ComposerFooter";
import type { Members } from "../MembersBar";
import { PlanPanel } from "../PlanPanel";
import { RoundLine } from "../RoundLine";
import { ServersBar } from "../ServersBar";
import { SessionBanners } from "../SessionBanners";
import { COLUMN, type SessionProps } from "./props";

type Props = Pick<
  SessionProps,
  "open" | "devServers" | "skills" | "speakers" | "server" | "agents" | "engine" | "compare" | "composer" | "sending" | "panels" | "nav" | "runCommand" | "showError"
>;

/** Le bas de la session : plan, serveurs lancés, bandeaux, puis la zone de saisie et son pied. */
export function SessionInput(p: Props) {
  const { open, server, engine, compare, composer, sending, panels, nav, showError } = p;
  const { session, view, project, chat, room, lead, agent, members } = open;
  const { settings } = server;
  const { editing } = composer;
  const noModel = settings && !open.ai ? "Aucun modèle trouvé : vérifie ton serveur dans les réglages." : null;
  // Willy ne surveille que le serveur de l'agent principal : un bot peut passer par un autre.
  const watched = !!settings && !!lead && serverOfBot(lead, settings)?.id === serverOf(settings, "main").id;
  const bots = settings?.bots ?? [];
  const ready = readyBots(settings, p.agents.agents);
  const absent = activeBots(settings).filter((b) => !session.bots.includes(b.id));
  const others = ready.filter((b) => absent.includes(b));
  const last = lastUserBlock(view.blocks);
  const conversation: Members | null = chat
    ? null
    : {
        ...{ room, lead, others, present: members, overseer: room ? session.overseer : null, missing: absent.filter((b) => !others.includes(b)) },
        // Un agent en terminal ne peut prendre qu'une conversation encore vide.
        terminals: open.empty && !room ? terminalAgents(p.agents.agents) : [],
        aiOf: (bot) => aiOf(bot, settings, p.agents.agents),
        whyMissing: (bot) => whyMissing(bot, settings, p.agents.agents),
        whereOf: (bot) => whereOf(bot, settings),
        goesOut: (bot) => goesOut(bot, settings),
        onlyTalks: (bot) => onlyTalks(bot, settings),
        usual: (bot) => botOf(bots, bot.id),
        chosen: (bot) => session.models[bot.id] ?? null,
        modelGroups: (bot) => (settings ? modelGroups(bot, settings) : Promise.resolve([])),
        onModel: engine.setBotModel,
        onInvite: engine.invite,
        onDismiss: engine.dismiss,
        onLead: engine.setLead,
        limits: { sessions: settings?.overseer_sessions ?? 0, launches: settings?.overseer_launches ?? 0 },
        onOverseer: engine.setOverseer,
        onTerminal: agent && !room ? () => engine.setInTerminal(session.id, true) : undefined,
      };
  return (
    <div className="shrink-0">
      <div className="pr-3">
        <div className={`${COLUMN} pb-4`}>
          {/* Sans le panneau de la session, le plan s'affiche au-dessus de la zone de saisie. */}
          {!(panels.showPanel && !panels.showCanvas && !chat) && <PlanPanel items={view.plan} />}
          <ServersBar
            servers={p.devServers}
            onStop={(name) => api.stopServer(session.id, name).catch((e) => showError(`Impossible d'arrêter le serveur ${name}`, e))}
          />
          {/* Les agents CLI ont leurs propres connecteurs : la question ne vaut que pour un bot à modèle. */}
          {!chat && members.some((b) => b.engine.kind === "model") && (
            <ConnectorsQuestion key={project.id} projectId={project.id} running={view.running} showError={showError} />
          )}
          <SessionBanners
            supervision={view.supervision}
            onSetSupervision={(on) => api.setSupervision(session.id, on).catch((e) => showError("Impossible de changer la supervision", e))}
            serverDown={watched && !server.serverOk}
            checking={server.checking}
            onRetryServer={() => server.checkServer()}
            onOpenSettings={nav.openSettings}
            pending={pendingPermission(view.blocks)}
            queued={view.queued}
            onCancelQueued={() => api.cancelQueued(session.id).catch((e) => showError("Impossible d'annuler le message", e))}
            editing={editing ? (userBlocksAfter(view.blocks, editing) ?? 0) : null}
            restorable={composer.restorable}
            restore={composer.restore}
            onRestore={composer.setRestore}
            onPreviewRestore={() => panels.openDialog("restore")}
            onFork={session.worktree || room ? undefined : sending.fork}
          />
          {open.speaking && view.round && <RoundLine speaking={open.speaking} round={view.round} botOf={(id) => botOf(bots, id)} />}
        </div>
      </div>
      <Composer
        key={session.id}
        sessionId={session.id}
        projectId={project.id}
        projectPath={project.path}
        running={view.running}
        disabled={agent ? null : noModel}
        onSend={sending.send}
        onStop={() => api.cancelTurn(session.id)}
        onCommand={p.runCommand}
        localCommands={!agent && !room}
        skills={chat ? [] : p.skills}
        chat={chat}
        room={room ? project.name : undefined}
        members={members}
        others={others}
        onInvite={engine.invite}
        waiting={(view.round?.queue ?? []).map((id) => botOf(bots, id).name)}
        onEditLast={last && open.canRewind(last) ? sending.editLast : undefined}
        draft={composer.draft}
        quote={composer.quote}
        editing={!!editing}
        onCancelEdit={composer.stopEditing}
        below={open.empty}
        footer={
          settings && (
            <ComposerFooter
              settings={settings}
              models={server.models}
              mode={open.mode}
              // La jauge mesure le contexte d'un modèle que Willy appelle, pas celui d'un agent CLI.
              usage={agent ? null : view.usage}
              members={conversation}
              running={view.running}
              compare={
                open.canCompare
                  ? {
                      names: compare.bots && compare.bots.map((e) => p.speakers.of(e).name),
                      onOpen: () => panels.openDialog("bots"),
                    }
                  : undefined
              }
              onModel={engine.setLocalModel}
              onMode={engine.setMode}
            />
          )
        }
      />
    </div>
  );
}
