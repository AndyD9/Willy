import { useEffect, useMemo, useRef } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, ASSISTANT_PROJECT, type PermissionMode } from "./api";
import { badgeCount, sessionStatus, speakerName, splitRooms } from "./appHelpers";
import { activeBots, aiOf, botOf, defaultBot, leadChoices, leadName, paidUse, whereOf } from "./bots";
import { APP_NAME } from "./appId";
import { AppDialogs } from "./components/AppDialogs";
import { CommandPalette } from "./components/CommandPalette";
import { useConfirm } from "./components/Confirm";
import { ContextCard } from "./components/ContextCard";
import { Home } from "./components/Home";
import { PanelLeft, Terminal as TermIcon } from "./components/icons";
import { HandBack, useMachine } from "./components/machine/MachineBar";
import { NoSession } from "./components/NoSession";
import { ObjectiveBar } from "./components/objectives/ObjectiveBar";
import { objectivesApi, useObjectives } from "./components/objectives/objectivesApi";
import { PageHeader } from "./components/PageHeader";
import { SessionPane } from "./components/session/SessionPane";
import { FOLDER_DOTS, SessionsColumn } from "./components/SessionsColumn";
import { Sidebar } from "./components/Sidebar";
import { SidePanel } from "./components/SidePanel";
import { UpdateCard } from "./components/UpdateCard";
import { useAgentEvents } from "./hooks/useAgentEvents";
import { useAgents } from "./hooks/useAgents";
import { useCanvas } from "./hooks/useCanvas";
import { useChanges } from "./hooks/useChanges";
import { useCompare } from "./hooks/useCompare";
import { useComposer } from "./hooks/useComposer";
import { useDevServers } from "./hooks/useDevServers";
import { useEngine } from "./hooks/useEngine";
import { useFiles } from "./hooks/useFiles";
import { useNavigation } from "./hooks/useNavigation";
import { usePanels } from "./hooks/usePanels";
import { useReplay } from "./hooks/useReplay";
import { useRoom } from "./hooks/useRoom";
import { useSending } from "./hooks/useSending";
import { useServer } from "./hooks/useServer";
import { useSessionContext } from "./hooks/useSessionContext";
import { useSessions } from "./hooks/useSessions";
import { useSessionViews } from "./hooks/useSessionViews";
import { useShortcuts } from "./hooks/useShortcuts";
import { useSkills } from "./hooks/useSkills";
import { useUpdates } from "./hooks/useUpdates";
import { lazyNamed } from "./lazy";
import { describeSession } from "./openSession";
import { paletteActions } from "./paletteActions";
import { SpeakerProvider, speakerOfAgent, speakerOfBot, WILLY, type Speaker, type Speakers } from "./speaker";

// Chargés à la première utilisation : xterm, réglages et canevas ne pèsent pas sur le démarrage.
const SettingsPage = lazyNamed(() => import("./components/SettingsPage").then((m) => m.SettingsPage));
const CanvasPanel = lazyNamed(() => import("./components/canvas/CanvasPanel").then((m) => m.CanvasPanel));
const TerminalPanel = lazyNamed(() => import("./components/TerminalPanel").then((m) => m.TerminalPanel));

/** Relie l'état (src/hooks) à l'écran (src/components) ; la logique vit dans les hooks. */
export default function App() {
  const [ask, confirmNode] = useConfirm();
  async function showError(title: string, e: unknown) {
    await ask({ title, message: String(e), alert: true });
  }

  // L'état : réglages, sessions et leurs fils, agents.
  const panels = usePanels();
  const composer = useComposer();
  const { views, threads, rerender } = useSessionViews();
  const server = useServer();
  const { settings } = server;
  const store = useSessions({ views, threads, ask, showError, onSwitch: composer.stopEditing });
  const { projects, assistant, sessions, sessionsRef, active, activeRef, setActive, unread, setUnread, refreshSessions, selectSession, newSession } = store;
  const { work, rooms } = useMemo(() => splitRooms(sessions), [sessions]);
  const room = useRoom(showError);
  const agents = useAgents({ activeRef, setUnread });
  const bots = settings?.bots ?? [];
  const usual = defaultBot(settings);
  const leads = leadChoices(settings, agents.agents);
  /** De qui vient une annonce : pour les écouteurs d'événements, qui ne sont pas réinstallés à chaque rendu. */
  const nameOf = useRef((_sessionId: string, _bot: string | undefined) => WILLY.name);
  nameOf.current = (sessionId, bot) => speakerName(sessions, bots, agents.agents, sessionId, bot);
  const updates = useUpdates(views, ask);
  /** La machine de l'Assistant, pour sa barre dans l'en-tête. */
  const machine = useMachine();
  /** L'Assistant n'existe que là où sa machine peut tourner (Mac Apple Silicon, macOS 14 et plus). */
  const assistantOk = machine.status?.supported === true;
  const objectives = useObjectives();

  // La session ouverte, et ce qu'on peut y faire.
  const chat = active?.project_id === ASSISTANT_PROJECT;
  const project = active ? (chat ? (assistant ?? undefined) : projects.find((p) => p.id === active.project_id)) : undefined;
  const { changes, refreshChanges } = useChanges(active?.id, activeRef);
  const devServers = useDevServers(active?.id);
  // Le canevas s'ouvre de lui-même quand l'agent y dessine.
  const canvas = useCanvas(active?.id, panels.showCanvas, () => panels.setShowCanvas(true));
  const { skills, loadSkills } = useSkills(project?.id);
  const { sendTo, runCommand: runIn, rewindAndSend, continueIn } = useAgentEvents({
    views,
    threads,
    rerender,
    sessionsRef,
    nameOf,
    activeRef,
    setUnread,
    refreshSessions,
    refreshChanges,
    showError,
  });
  const runCommand = (command: string) => active && runIn(active.id, command);
  const compare = useCompare({
    active,
    ask,
    showError,
    nameOf: (s) => leadName(s, bots, agents.agents),
    adoptBatch: store.adoptBatch,
    dropSession: store.dropSession,
    onMerged: () => active && refreshChanges(active.id),
  });
  const engine = useEngine({
    active,
    setActive,
    projects,
    settings,
    setSettings: server.setSettings,
    updateSettings: server.updateSettings,
    agents: agents.agents,
    views,
    refreshSessions,
    ask,
    showError,
  });
  const sending = useSending({ active, views, composer, compare, sendTo, rewindAndSend, refreshSessions, selectSession, ask, showError });
  const replay = useReplay({
    active,
    views,
    rewindAndSend,
    sendTo,
    refreshSessions,
    selectSession,
    showError,
    onRewind: () => {
      if (composer.editing) composer.stopEditing();
    },
  });
  const context = useSessionContext({ active, activeRef, views, rerender, continueIn, refreshSessions, selectSession, showError });
  const files = useFiles({ active, project, changes, openDiff: panels.openDiff, showError });
  const nav = useNavigation({
    projects,
    sessions,
    active,
    setActive,
    selectSession,
    newSession,
    roomOf: store.roomOf,
    addProject: store.addProject,
    assistantSupported: machine.status?.supported,
  });

  const view = active ? views.current.get(active.id) : undefined;
  const open = describeSession(active, { project, view, settings, agents: agents.agents, sessions, inTerminal: engine.inTerminal });
  /** Qui parle dans le fil : celui dont c'est le tour, sinon celui qui mène la session, et l'auteur de chaque réponse passée. Dans l'Assistant, c'est Willy. */
  const lead: Speaker = chat || !open ? WILLY : open.lead ? speakerOfBot(open.lead) : speakerOfAgent(open.ai);
  const current = !chat && open?.speaking ? speakerOfBot(open.speaking) : lead;
  const speakers: Speakers = { current, of: (bot) => (chat || !bot ? current : speakerOfBot(botOf(bots, bot))), bots: chat ? [] : activeBots(settings) };
  const { running, waiting } = sessionStatus(views.current, agents.status);
  const model = settings?.roles.main.model || undefined;

  // Chargement initial : réglages et serveur, puis projets et sessions.
  useEffect(() => {
    (async () => {
      await server.loadSettings();
      await store.loadProjects();
      agents.loadAgents();
    })();
  }, []);

  const badge = badgeCount(waiting, unread);
  useEffect(() => {
    getCurrentWindow()
      .setBadgeCount(badge > 0 ? badge : undefined)
      .catch(() => {});
  }, [badge]);

  useShortcuts({
    blocked: !!(panels.dialog || panels.newObjective || files.edited || nav.page === "settings" || confirmNode || store.renaming),
    palette: panels.palette,
    // Sur l'accueil, Entrée et Échap ne visent pas la session restée ouverte dessous.
    active: nav.page === "sessions" ? active : null,
    view,
    editing: !!composer.editing,
    toggleTerminal: panels.toggleTerminal,
    togglePalette: () => panels.setPalette((v) => !v),
    openSettings: nav.openSettings,
    openNewSession: nav.openNewSession,
  });

  /** Lance une session depuis l'accueil, dans le mode choisi : elle s'ouvre et la demande part tout de suite. */
  async function launch(projectId: string, text: string, mode: PermissionMode) {
    const s = await newSession(projectId);
    if (!s) return;
    if (mode !== (s.permission_mode ?? settings?.permission_mode ?? "manual") && !(await engine.setModeOf(s.id, mode))) return;
    await sendTo(s.id, text, []);
  }

  const listLabel = panels.showList ? "Masquer la liste" : "Afficher la liste";
  const listToggle = (
    <button className="btn-icon size-10 rounded-md" onClick={panels.toggleList} aria-pressed={panels.showList} aria-label={listLabel} title={listLabel}>
      <PanelLeft />
    </button>
  );
  const terminalToggle = active && !chat && !active.room && (
    <button
      onClick={panels.toggleTerminal}
      className={`btn-square ${panels.showTerminal ? "btn-on" : ""}`}
      aria-pressed={panels.showTerminal}
      aria-label="Terminal"
      title="Terminal (Ctrl+`)"
    >
      <TermIcon />
    </button>
  );
  const objective = chat ? objectives.find((o) => o.session_id === active?.id) : undefined;
  /** Le projet dont parlent les réglages : celui de la session ouverte, sinon le premier. */
  const nearest = (chat ? null : active?.project_id) ?? projects[0]?.id ?? null;
  /** La session ouverte est une session de code (pas un salon) : le canevas et le panneau peuvent s'afficher à côté. */
  const coding = open && !chat && !open.room ? open : null;

  return (
    <div className="h-full flex gap-3 p-3">
      <Sidebar
        page={nav.page}
        settingsTab={nav.settingsTab}
        space={nav.space}
        assistant={assistantOk}
        folder={nav.filter === "folder" ? nav.folder : null}
        projects={projects}
        sessions={work}
        rooms={rooms}
        activeSession={active?.id ?? null}
        waiting={waiting}
        unread={unread}
        running={running}
        leads={leads}
        onHome={nav.goHome}
        onSessions={() => nav.showSessions("code")}
        onAssistant={() => nav.showSessions("assistant")}
        onFolder={(id) => nav.showSessions("code", id)}
        onRoom={nav.openRoom}
        onAddProject={store.addProject}
        onRemoveProject={store.removeProject}
        onRevealProject={(p) => files.reveal(p.path)}
        onNewSession={(...args) => {
          nav.closeSettings();
          newSession(...args);
        }}
        onTool={nav.openSettingsAt}
        onOpenSettings={nav.reopenSettings}
        onRetryServer={() => server.checkServer()}
        notice={<UpdateCard state={updates.state} onDismiss={updates.dismiss} onInstall={updates.installUpdate} />}
        server={server.status}
        model={model}
        version={updates.version}
        onOpenChangelog={() => panels.openDialog("changelog")}
        onSearch={() => panels.setPalette(true)}
        context={
          nav.page === "sessions" && open ? (
            <ContextCard
              usage={open.view.usage ?? null}
              agent={open.agent?.name}
              paid={paidUse(open.view.spent, settings)}
              lastCompaction={open.view.lastCompaction}
              busy={open.view.running}
              onCompact={() => runCommand("/compact")}
              onContinue={!open.empty && !open.session.worktree && !chat && !open.room ? context.continueSession : undefined}
            />
          ) : null
        }
      />

      {/* Le panneau blanc, à 12 px du bord de la fenêtre : liste des sessions, session ouverte, puis
          canevas ou panneau de la session. L'accueil et les réglages se posent dessus. */}
      <main className="relative flex-1 min-w-0 flex flex-col rounded-xl ring ring-edge bg-bg overflow-hidden">
        <SpeakerProvider value={speakers}>
          {chat && machine.status?.control && <HandBack />}
          {objective && <ObjectiveBar objective={objective} />}

          <div className="flex-1 min-h-0 flex">
            {/* Le canevas a besoin de place : la liste se retire tant qu'il est ouvert. */}
            {panels.showList && !(panels.showCanvas && coding) && (
              <SessionsColumn
                space={nav.space}
                projects={projects}
                sessions={work}
                folder={nav.folder}
                filter={nav.filter}
                newLabel={nav.space === "assistant" ? "Nouvelle conversation" : "Nouvelle session"}
                onNew={nav.openNewSession}
                activeSession={active?.id ?? null}
                running={running}
                waiting={waiting}
                unread={unread}
                bots={bots}
                usual={usual.id}
                agents={agents.agents}
                objectives={new Set(objectives.map((o) => o.session_id))}
                renaming={store.renaming}
                onStartRename={store.setRenaming}
                onRename={store.renameSession}
                onSelectSession={nav.openSession}
                onDeleteSession={store.deleteSession}
              />
            )}

            <section aria-label="Session ouverte" className="flex-1 min-w-80 min-h-0 flex flex-col">
              {open ? (
                <SessionPane
                  open={open}
                  machine={machine}
                  sessions={work}
                  running={running}
                  waiting={waiting}
                  changes={changes}
                  devServers={devServers}
                  skills={skills}
                  speakers={speakers}
                  lead={lead}
                  server={server}
                  agents={agents}
                  engine={engine}
                  compare={compare}
                  composer={composer}
                  sending={sending}
                  replay={replay}
                  context={context}
                  files={files}
                  panels={panels}
                  room={room}
                  nav={nav}
                  dot={FOLDER_DOTS[Math.max(0, projects.findIndex((x) => x.id === open.project.id)) % FOLDER_DOTS.length]}
                  listToggle={listToggle}
                  terminalToggle={terminalToggle}
                  newSession={newSession}
                  selectSession={selectSession}
                  refreshSessions={refreshSessions}
                  refreshChanges={refreshChanges}
                  onRename={store.setRenaming}
                  onResetRoom={() => store.resetRoom(open.session)}
                  runCommand={runCommand}
                  onRetry={() => rewindAndSend(open.session.id)}
                  showError={showError}
                />
              ) : (
                <NoSession nav={nav} listToggle={listToggle} model={model} objectives={objectives} onNewObjective={() => panels.setNewObjective(true)} />
              )}
            </section>

            {coding && panels.showCanvas && (
              <CanvasPanel
                sessionId={coding.session.id}
                overview={canvas.overview}
                width={panels.canvasWidth}
                onResizeWidth={panels.setCanvasWidth}
                onClose={() => panels.setShowCanvas(false)}
                onQuote={composer.quoteText}
                onPlaced={canvas.reload}
                onError={showError}
              />
            )}
            {/* Le canevas prend la place du panneau de la session. */}
            {coding && panels.showPanel && !panels.showCanvas && settings && !coding.inTerminal && (
              <SidePanel
                view={coding.view}
                session={coding.session}
                project={coding.project}
                lead={lead.name}
                ai={coding.ai}
                serverName={server.status?.name ?? ""}
                paid={paidUse(coding.view.spent, settings)}
                nameOf={(bot) => botOf(settings?.bots ?? [], bot).name}
                agent={coding.agent?.name}
                onOpenSettings={nav.openSettings}
                onOpenChanges={() => panels.openDialog("changes")}
                onOpenFile={files.openFile}
                onOpenInstructions={context.openInstructions}
                onRemovePin={context.unpin}
                origin={(sessions[coding.session.project_id] ?? []).find((s) => s.id === coding.session.continued_from)}
                onOpenSession={selectSession}
                onSkipStep={(i) => api.skipStep(coding.session.id, i)}
              />
            )}
          </div>
          {coding && panels.showTerminal && (
            <TerminalPanel
              sessionId={coding.session.id}
              cwd={coding.session.worktree ?? coding.project.path}
              height={panels.termHeight}
              onResizeHeight={panels.setTermHeight}
              onClose={() => panels.setShowTerminal(false)}
            />
          )}
        </SpeakerProvider>

        {/* Par-dessus la page Sessions, qui reste montée dessous (terminal, position dans le fil). */}
        {nav.page === "home" && (
          <div className="absolute inset-0 z-10 flex flex-col bg-bg">
            <PageHeader over={APP_NAME} title="Accueil" onSearch={() => panels.setPalette(true)}>
              {terminalToggle}
            </PageHeader>
            <Home
              projects={projects}
              sessions={work}
              folder={nav.folder}
              server={server.status}
              defaultMode={settings?.permission_mode ?? "manual"}
              who={{ name: usual.name, ai: aiOf(usual, settings, agents.agents), where: whereOf(usual, settings) }}
              onLaunch={launch}
              onAddProject={store.addProject}
              onOpenFolder={(id) => nav.showSessions("code", id)}
              onSelectSession={nav.openSession}
              onSeeAll={() => nav.showSessions("code")}
              onTestServer={() => server.checkServer()}
              onOpenModels={() => nav.openSettingsAt("models")}
            />
          </div>
        )}
        {nav.page === "settings" && settings && (
          <SettingsPage
            settings={settings}
            projectId={nearest}
            onSkillsChange={loadSkills}
            assistant={assistantOk}
            onSave={async (s) => {
              const before = settings.agents;
              await server.saveSettings(s);
              if (s.agents !== before) agents.loadAgents();
            }}
            onClose={nav.closeSettings}
            onTry={nearest === null ? undefined : (bot) => newSession(nearest, false, { bot })}
            tab={nav.settingsTab}
            onTab={nav.setSettingsTab}
          />
        )}
      </main>

      <AppDialogs
        open={open}
        settings={settings}
        panels={panels}
        room={room}
        agents={agents}
        speakers={speakers}
        compare={compare}
        composer={composer}
        replay={replay}
        files={files}
        running={running}
        waiting={waiting}
        version={updates.version}
        selectSession={selectSession}
        refreshSessions={refreshSessions}
        refreshChanges={refreshChanges}
      />
      {confirmNode}
      {panels.palette && (
        <CommandPalette
          projects={projects}
          sessions={sessions}
          activeSession={active?.id ?? null}
          actions={paletteActions({
            open,
            projects,
            rooms,
            space: nav.space,
            assistant: assistantOk,
            objectiveActive: objectives.some((o) => o.state === "active"),
            leads,
            showTerminal: panels.showTerminal,
            showCanvas: panels.showCanvas,
            version: updates.version,
            run: {
              newSession,
              openRoom: nav.openRoom,
              newChat: nav.newChat,
              newObjective: () => panels.setNewObjective(true),
              stopAll: () => objectivesApi.stopAll().catch((e) => showError("Arrêt d'urgence impossible", e)),
              addProject: store.addProject,
              toggleTerminal: panels.toggleTerminal,
              toggleCanvas: panels.toggleCanvas,
              openDialog: panels.openDialog,
              rename: store.setRenaming,
              compact: () => runCommand("/compact"),
              openSettings: nav.openSettings,
              checkForUpdates: updates.checkForUpdates,
            },
          })}
          onSelectSession={selectSession}
          onOpenFile={files.editFile}
          onClose={() => panels.setPalette(false)}
        />
      )}
    </div>
  );
}
