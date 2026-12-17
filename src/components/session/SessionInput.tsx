import { api } from "../../api";
import { aiOf, LOCAL, readyBots, terminalAgents } from "../../bots";
import { pendingPermission, userBlocksAfter } from "../../blocks";
import { Composer } from "../Composer";
import { ComposerFooter } from "../ComposerFooter";
import { PlanPanel } from "../PlanPanel";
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
  const { session, view, project, chat, lead, agent } = open;
  const { settings } = server;
  const { editing } = composer;
  const noModel = settings && !settings.roles.main.model ? "Aucun modèle trouvé : vérifie ton serveur dans les réglages." : null;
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
          <SessionBanners
            supervision={view.supervision}
            onSetSupervision={(on) => api.setSupervision(session.id, on).catch((e) => showError("Impossible de changer la supervision", e))}
            serverDown={!!settings && !server.serverOk && !agent}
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
            onFork={session.worktree ? undefined : sending.fork}
          />
        </div>
      </div>
      <Composer
        key={session.id}
        sessionId={session.id}
        projectPath={project.path}
        running={view.running}
        disabled={agent ? null : noModel}
        onSend={sending.send}
        onStop={() => api.cancelTurn(session.id)}
        onCommand={p.runCommand}
        localCommands={!agent}
        skills={chat ? [] : p.skills}
        chat={chat}
        onEditLast={open.byAgent ? undefined : sending.editLast}
        draft={composer.draft}
        quote={composer.quote}
        editing={!!editing}
        onCancelEdit={composer.stopEditing}
        footer={
          settings && (
            <ComposerFooter
              settings={settings}
              models={server.models}
              mode={open.mode}
              // La jauge mesure le contexte du modèle local, pas celui d'un agent CLI.
              usage={agent ? null : view.usage}
              lead={lead && lead.id !== LOCAL ? lead : null}
              // L'Assistant reste au modèle local : les autres bots travaillent dans un dossier.
              bots={chat ? [] : readyBots(settings, p.agents.agents).filter((b) => b.id !== LOCAL)}
              aiOf={(bot) => aiOf(bot, settings, p.agents.agents)}
              // Un agent en terminal ne peut prendre qu'une conversation encore vide.
              terminals={chat || !open.empty ? [] : terminalAgents(p.agents.agents)}
              onTerminal={agent ? () => engine.setInTerminal(session.id, true) : undefined}
              running={view.running}
              chat={chat}
              compare={
                open.canCompare
                  ? {
                      names: compare.bots && compare.bots.map((e) => p.speakers.of(e).name),
                      onOpen: () => panels.openDialog("bots"),
                    }
                  : undefined
              }
              onLead={engine.setLead}
              onModel={engine.setLocalModel}
              onMode={engine.setMode}
            />
          )
        }
      />
    </div>
  );
}
