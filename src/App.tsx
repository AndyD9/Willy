import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, type PermissionMode, type Settings } from "./api";
import { hasPendingPermission, lastUserBlock, pendingPermission } from "./blocks";
import { BlockList } from "./components/Transcript";
import { TranscriptActionsProvider } from "./components/transcript/actions";
import { MOD } from "./components/Kbd";
import { ActivityLine } from "./components/Activity";
import { CommandPalette, type PaletteAction } from "./components/CommandPalette";
import { Composer } from "./components/Composer";
import { PlanPanel } from "./components/PlanPanel";
import { SidePanel } from "./components/SidePanel";
import { Sidebar } from "./components/Sidebar";
import { SettingsDialog } from "./components/SettingsDialog";
import { ChangesDialog } from "./components/ChangesDialog";
import { DocsDialog } from "./components/DocsDialog";
import { useConfirm } from "./components/Confirm";
import { useUpdater } from "./updates";
import { badgeCount, locateFile, sessionStatus, type Draft } from "./appHelpers";
import { SessionHeader } from "./components/SessionHeader";
import { SessionBanners } from "./components/SessionBanners";
import { ComposerFooter } from "./components/ComposerFooter";
import { UpdateCard } from "./components/UpdateCard";
import { EmptySession, Welcome } from "./components/Welcome";
import { ChangelogDialog } from "./components/ChangelogDialog";
import { TerminalPanel } from "./components/TerminalPanel";
import { useSessionViews } from "./hooks/useSessionViews";
import { useServer } from "./hooks/useServer";
import { useSessions } from "./hooks/useSessions";
import { useChanges } from "./hooks/useChanges";
import { useAgentEvents } from "./hooks/useAgentEvents";
import { useShortcuts } from "./hooks/useShortcuts";
import { useStickToBottom } from "./hooks/useStickToBottom";
import {
  ArrowDown,
  Book,
  Branch,
  Diff,
  Folder,
  Gear,
  ListCheck,
  Pencil,
  Plus,
  Refresh,
  Terminal as TermIcon,
} from "./components/icons";


export default function App() {
  const [showSettings, setShowSettings] = useState(false);
  const [dialog, setDialog] = useState<"changes" | "docs" | "changelog" | null>(null);
  const [showTerminal, setShowTerminal] = useState(false);
  const [termHeight, setTermHeight] = useState(260);
  const [palette, setPalette] = useState(false);
  const [ask, confirmNode] = useConfirm();
  const updater = useUpdater();
  /** Fichier à montrer en ouvrant les modifications. */
  const [diffFile, setDiffFile] = useState<string | null>(null);
  /** Modification du dernier message de la session ouverte. */
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState<(Draft & { nonce: number }) | null>(null);

  async function showError(title: string, e: unknown) {
    await ask({ title, message: String(e), alert: true });
  }

  function stopEditing() {
    setEditing(false);
    setDraft(null);
  }

  const { views, rerender } = useSessionViews();
  const {
    settings,
    setSettings,
    models,
    checking,
    serverOk,
    status: server,
    checkServer,
    loadSettings,
    updateSettings,
  } = useServer();
  const {
    projects,
    sessions,
    sessionsRef,
    active,
    activeRef,
    setActive,
    renaming,
    setRenaming,
    unread,
    setUnread,
    loadProjects,
    refreshSessions,
    selectSession,
    addProject,
    removeProject,
    newSession,
    deleteSession,
    renameSession,
  } = useSessions({ views, ask, showError, onSwitch: stopEditing });
  const { changes, refreshChanges } = useChanges(active?.id, activeRef);
  const { queued, sendTo, runCommand: runIn, rewindAndSend, cancelQueued } = useAgentEvents({
    views,
    rerender,
    sessionsRef,
    activeRef,
    setUnread,
    refreshSessions,
    refreshChanges,
    showError,
  });

  // Chargement initial : réglages et serveur, puis projets et sessions.
  useEffect(() => {
    (async () => {
      await loadSettings();
      await loadProjects();
    })();
  }, []);

  async function saveSettings(s: Settings) {
    await api.saveSettings(s);
    setSettings(s);
    setShowSettings(false);
    checkServer(s);
  }

  function runCommand(command: string) {
    if (!active) return;
    return runIn(active.id, command);
  }

  async function send(text: string, attachments: string[]) {
    if (!active) return;
    if (editing) {
      stopEditing();
      await rewindAndSend(active.id, { text, attachments });
      return;
    }
    await sendTo(active.id, text, attachments);
  }

  function editLast() {
    if (!active) return;
    const v = views.current.get(active.id);
    const last = v && !v.running ? lastUserBlock(v.blocks) : null;
    if (!last) return;
    setDraft({ text: last.text, attachments: last.attachments, nonce: Date.now() });
    setEditing(true);
  }

  /** Mode d'autorisation de la session ouverte ; il devient aussi celui des prochaines sessions. */
  async function setMode(mode: PermissionMode) {
    if (!active || !settings) return;
    const id = active.id;
    try {
      await api.setSessionMode(id, mode);
    } catch (e) {
      showError("Impossible de changer le mode", e);
      return;
    }
    setActive((cur) => (cur && cur.id === id ? { ...cur, permission_mode: mode } : cur));
    // Les sessions qui suivaient l'ancien mode par défaut l'ont gardé : on relit tout.
    for (const p of projects) refreshSessions(p.id);
    // Le backend a déjà enregistré le mode dans les réglages (sauf Yolo, propre à la session).
    if (mode !== "yolo") setSettings((cur) => (cur ? { ...cur, permission_mode: mode } : cur));
  }

  async function reveal(path: string) {
    try {
      await revealItemInDir(path);
    } catch (e) {
      showError("Impossible d'afficher dans le Finder", e);
    }
  }

  /** Fichier cité par un outil : son diff s'il fait partie des modifications, sinon le Finder. */
  function openFile(path: string) {
    if (!active || !project) return;
    const target = locateFile(path, active.worktree ?? project.path, changes?.files);
    if ("diff" in target) {
      setDiffFile(target.diff);
      setDialog("changes");
      return;
    }
    reveal(target.reveal);
  }

  async function installUpdate() {
    const s = updater.state;
    const update = s.kind === "available" || s.kind === "error" ? s.update : undefined;
    if (!update) return;
    const busy = [...views.current.values()].filter((v) => v.running).length;
    if (busy > 0) {
      const ok = await ask({
        title: `Installer Willy ${update.version} maintenant ?`,
        message: `${busy} session${busy > 1 ? "s travaillent" : " travaille"} encore : Willy va redémarrer et les interrompre.`,
        confirmLabel: "Installer et redémarrer",
        danger: true,
      });
      if (!ok) return;
    }
    updater.install(update);
  }

  async function checkForUpdates() {
    const r = await updater.lookup(true);
    if (r.kind === "latest")
      await ask({ title: "Willy est à jour", message: `Tu as la dernière version (${updater.version}).`, alert: true });
    else if (r.kind === "error")
      await ask({ title: "Impossible de vérifier les mises à jour", message: r.message, alert: true });
  }

  function openNewSession() {
    const pid = active?.project_id ?? projects[0]?.id;
    if (pid) newSession(pid);
    else addProject();
  }

  const view = active ? views.current.get(active.id) : undefined;
  useShortcuts({
    blocked: !!(dialog || showSettings || confirmNode || renaming),
    palette,
    active,
    view,
    editing,
    toggleTerminal: () => setShowTerminal((v) => !v),
    togglePalette: () => setPalette((v) => !v),
    openSettings: () => setShowSettings(true),
    openNewSession,
  });

  const { scroller, awayFromBottom, onScroll, scrollToBottom } = useStickToBottom(active?.id);

  const { running, waiting } = sessionStatus(views.current);
  const badge = badgeCount(waiting, unread);
  useEffect(() => {
    getCurrentWindow()
      .setBadgeCount(badge > 0 ? badge : undefined)
      .catch(() => {});
  }, [badge]);

  const project = active ? projects.find((p) => p.id === active.project_id) : undefined;
  const pending = view ? pendingPermission(view.blocks) : null;
  const queuedMsg = active ? queued.current.get(active.id) : undefined;

  const paletteActions: PaletteAction[] = [];
  const here = project ?? projects[0];
  if (here) {
    paletteActions.push({ id: "new", label: `Nouvelle session dans ${here.name}`, icon: <Plus />, hint: `${MOD}N`, run: () => newSession(here.id) });
    if (here.is_git)
      paletteActions.push({ id: "new-iso", label: `Nouvelle session isolée dans ${here.name}`, icon: <Branch />, run: () => newSession(here.id, true) });
  }
  for (const p of projects)
    if (p.id !== here?.id)
      paletteActions.push({ id: `new-${p.id}`, label: `Nouvelle session dans ${p.name}`, icon: <Plus />, run: () => newSession(p.id) });
  paletteActions.push({ id: "add", label: "Ajouter un dossier", icon: <Folder />, run: addProject });
  if (active) {
    paletteActions.push(
      { id: "term", label: showTerminal ? "Masquer le terminal" : "Afficher le terminal", icon: <TermIcon />, hint: "Ctrl+`", run: () => setShowTerminal((v) => !v) },
      { id: "changes", label: "Voir les modifications", icon: <Diff />, run: () => setDialog("changes") },
      { id: "rename", label: "Renommer la session", icon: <Pencil />, run: () => setRenaming(active.id) },
      { id: "docs", label: "Index des documents", icon: <Book />, run: () => setDialog("docs") },
    );
    if (!view?.running) paletteActions.push({ id: "compact", label: "Résumer le contexte maintenant", icon: <ListCheck />, run: () => runCommand("/compact") });
  }
  paletteActions.push({ id: "settings", label: "Réglages", icon: <Gear />, hint: `${MOD},`, run: () => setShowSettings(true) });
  paletteActions.push({
    id: "update",
    label: "Rechercher des mises à jour",
    icon: <Refresh />,
    hint: updater.version ? `v${updater.version}` : undefined,
    run: checkForUpdates,
  });

  const updateCard = <UpdateCard state={updater.state} onDismiss={updater.dismiss} onInstall={installUpdate} />;
  /** Mode effectif de la session ouverte : le sien, sinon celui des réglages. */
  const mode: PermissionMode = active?.permission_mode ?? settings?.permission_mode ?? "manual";
  const noModel =
    settings && !settings.roles.main.model ? "Aucun modèle trouvé : vérifie ton serveur dans les réglages." : null;

  return (
    <div className="h-full flex">
      <Sidebar
        projects={projects}
        sessions={sessions}
        activeSession={active?.id ?? null}
        running={running}
        waiting={waiting}
        unread={unread}
        onAddProject={addProject}
        onRemoveProject={removeProject}
        onNewSession={newSession}
        onSelectSession={selectSession}
        onDeleteSession={deleteSession}
        renaming={renaming}
        onStartRename={setRenaming}
        onRename={renameSession}
        onRevealProject={(p) => reveal(p.path)}
        onOpenSettings={() => setShowSettings(true)}
        onRetryServer={() => checkServer()}
        notice={updateCard}
        server={server}
        version={updater.version}
        onOpenChangelog={() => setDialog("changelog")}
      />

      <main className="flex-1 min-w-0 flex flex-col bg-bg">
        <header data-tauri-drag-region className="h-11 shrink-0 flex items-center gap-3 pl-4 pr-2 border-b border-line">
          {active && project && (
            <SessionHeader
              session={active}
              project={project}
              changes={changes}
              showTerminal={showTerminal}
              onOpenChanges={() => setDialog("changes")}
              onOpenDocs={() => setDialog("docs")}
              onToggleTerminal={() => setShowTerminal(!showTerminal)}
            />
          )}
        </header>

        {active && view && project ? (
          <>
            <div className="flex-1 min-h-0 flex">
            <div className="flex-1 min-w-0 flex flex-col">
            <div className="relative flex-1 min-h-0 flex flex-col">
            {awayFromBottom && (
              <button
                className="btn absolute z-10 bottom-4 left-1/2 -translate-x-1/2 bg-raised text-fg shadow-2xl"
                onClick={scrollToBottom}
              >
                <ArrowDown /> Revenir en bas
              </button>
            )}
            <div
              ref={scroller}
              className="flex-1 overflow-y-auto"
              onScroll={onScroll}
            >
              <div className="max-w-3xl mx-auto px-6 pt-6 pb-4">
                {view.blocks.length === 0 ? (
                  <EmptySession projectName={project.name} />
                ) : (
                  <TranscriptActionsProvider
                    value={{
                      onOpenFile: openFile,
                      onEditLast: view.running ? undefined : editLast,
                      onRetry: view.running ? undefined : () => rewindAndSend(active.id),
                    }}
                  >
                    <BlockList blocks={view.blocks} />
                  </TranscriptActionsProvider>
                )}
                {view.running && view.activity && !hasPendingPermission(view.blocks) && (
                  <ActivityLine activity={view.activity} />
                )}
              </div>
            </div>

            </div>
            <div className="shrink-0 px-6 pb-4">
              <div className="max-w-3xl mx-auto">
                <div className="lg:hidden">
                  <PlanPanel items={view.plan} />
                </div>
                <SessionBanners
                  supervision={view.supervision}
                  onSetSupervision={(on) =>
                    api.setSupervision(active.id, on).catch((e) => showError("Impossible de changer la supervision", e))
                  }
                  serverDown={!!settings && !serverOk}
                  checking={checking}
                  onRetryServer={() => checkServer()}
                  onOpenSettings={() => setShowSettings(true)}
                  pending={pending}
                  queued={queuedMsg}
                  onCancelQueued={() => cancelQueued(active.id)}
                  editing={editing}
                />
                <Composer
                  key={active.id}
                  sessionId={active.id}
                  projectPath={project.path}
                  running={view.running}
                  disabled={noModel}
                  onSend={send}
                  onStop={() => api.cancelTurn(active.id)}
                  onCommand={runCommand}
                  onEditLast={editLast}
                  draft={draft}
                  editing={editing}
                  onCancelEdit={stopEditing}
                  footer={
                    settings && (
                      <ComposerFooter
                        settings={settings}
                        models={models}
                        mode={mode}
                        usage={view.usage}
                        onModel={(model) => updateSettings({ roles: { ...settings.roles, main: { ...settings.roles.main, model } } })}
                        onMode={setMode}
                      />
                    )
                  }
                />
              </div>
            </div>
            </div>
            {settings && project && (
              <SidePanel
                view={view}
                session={active}
                project={project}
                model={settings.roles.main.model}
                serverName={server?.name ?? ""}
                onOpenSettings={() => setShowSettings(true)}
                onOpenChanges={() => setDialog("changes")}
                onOpenFile={openFile}
                onCompact={() => runCommand("/compact")}
                onSkipStep={(i) => api.skipStep(active.id, i)}
              />
            )}
            </div>
            {showTerminal && (
              <TerminalPanel
                sessionId={active.id}
                cwd={active.worktree ?? project.path}
                height={termHeight}
                onResizeHeight={setTermHeight}
                onClose={() => setShowTerminal(false)}
              />
            )}
          </>
        ) : (
          <Welcome
            projects={projects}
            model={settings?.roles.main.model}
            onAddProject={addProject}
            onNewSession={(id) => newSession(id)}
          />
        )}
      </main>

      {dialog === "changes" && active && (
        <ChangesDialog
          session={active}
          initialFile={diffFile}
          onClose={() => {
            setDialog(null);
            setDiffFile(null);
            refreshChanges(active.id);
          }}
        />
      )}
      {dialog === "docs" && active && project && settings && (
        <DocsDialog project={project} settings={settings} onClose={() => setDialog(null)} />
      )}
      {dialog === "changelog" && <ChangelogDialog version={updater.version} onClose={() => setDialog(null)} />}
      {confirmNode}
      {palette && (
        <CommandPalette
          projects={projects}
          sessions={sessions}
          activeSession={active?.id ?? null}
          actions={paletteActions}
          onSelectSession={selectSession}
          onClose={() => setPalette(false)}
        />
      )}
      {showSettings && settings && (
        <SettingsDialog
          settings={settings}
          projectId={active?.project_id ?? projects[0]?.id ?? null}
          onSave={saveSettings}
          onClose={() => setShowSettings(false)}
        />
      )}
    </div>
  );
}
