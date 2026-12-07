import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  api,
  serverOf,
  type Changes,
  type EventEnvelope,
  type PermissionMode,
  type Project,
  type ServerInfo,
  type Session,
  type Settings,
} from "./api";
import { applyEvent, emptyView, fromStored, hasPendingPermission, type SessionView } from "./blocks";
import { BlockList } from "./components/Transcript";
import { Composer } from "./components/Composer";
import { PlanPanel } from "./components/PlanPanel";
import { SidePanel } from "./components/SidePanel";
import { Sidebar, type ServerStatus } from "./components/Sidebar";
import { SettingsDialog } from "./components/SettingsDialog";
import { ChangesDialog } from "./components/ChangesDialog";
import { DocsDialog } from "./components/DocsDialog";
import { TerminalPanel, disposeTerminal } from "./components/TerminalPanel";
import { Book, Branch, Diff, Folder, Plus, Terminal as TermIcon } from "./components/icons";

const MODES: { value: PermissionMode; label: string; hint: string }[] = [
  { value: "manual", label: "Manuel", hint: "Demande avant chaque modification et chaque commande" },
  { value: "auto", label: "Auto", hint: "Modifie les fichiers seul, demande avant les commandes" },
  { value: "full", label: "Tout autoriser", hint: "Ne demande jamais" },
];

function hostOf(url: string) {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

function formatTokens(n: number) {
  return n >= 1000 ? `${(n / 1000).toFixed(n >= 10000 ? 0 : 1)}k` : String(n);
}

export default function App() {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [models, setModels] = useState<string[]>([]);
  const [serverInfo, setServerInfo] = useState<ServerInfo | null>(null);
  const [projects, setProjects] = useState<Project[]>([]);
  const [sessions, setSessions] = useState<Record<string, Session[]>>({});
  const [active, setActive] = useState<Session | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [dialog, setDialog] = useState<"changes" | "docs" | null>(null);
  const [showTerminal, setShowTerminal] = useState(false);
  const [termHeight, setTermHeight] = useState(260);
  const [changes, setChanges] = useState<Changes | null>(null);
  const [, setTick] = useState(0);

  // Vues des sessions, modifiées sur place par les événements ; `tick` force le rendu.
  const views = useRef(new Map<string, SessionView>());
  const frame = useRef<number | null>(null);
  const rerender = useCallback(() => {
    if (frame.current != null) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = null;
      setTick((t) => t + 1);
    });
  }, []);

  const refreshSessions = useCallback(async (projectId: string) => {
    const list = await api.listSessions(projectId);
    setSessions((cur) => ({ ...cur, [projectId]: list }));
    setActive((cur) => (cur ? (list.find((s) => s.id === cur.id) ?? cur) : cur));
  }, []);

  // Chargement initial.
  useEffect(() => {
    (async () => {
      let s = await api.getSettings();
      try {
        const m = await api.listModels(serverOf(s, "main"));
        setModels(m);
        if (!s.roles.main.model && m.length) {
          s = { ...s, roles: { ...s.roles, main: { ...s.roles.main, model: m[0] } } };
          await api.saveSettings(s);
        }
      } catch {
        /* serveur injoignable : on le signalera dans la zone de saisie */
      }
      api.serverInfo(serverOf(s, "main")).then(setServerInfo, () => setServerInfo(null));
      setSettings(s);
      const ps = await api.listProjects();
      setProjects(ps);
      const all: Record<string, Session[]> = {};
      for (const p of ps) all[p.id] = await api.listSessions(p.id);
      setSessions(all);
    })();
  }, []);

  // Événements de l'agent.
  useEffect(() => {
    const un = listen<EventEnvelope>("agent", ({ payload }) => {
      const view = views.current.get(payload.session_id);
      if (!view) return;
      applyEvent(view, payload);
      rerender();
      if (payload.event.type === "title") {
        for (const [pid, list] of Object.entries(sessionsRef.current)) {
          if (list.some((s) => s.id === payload.session_id)) refreshSessions(pid);
        }
      }
      if (payload.event.type === "turn_end") {
        if (payload.session_id === activeRef.current?.id) refreshChanges(payload.session_id);
        for (const [pid, list] of Object.entries(sessionsRef.current)) {
          if (list.some((s) => s.id === payload.session_id)) refreshSessions(pid);
        }
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [rerender, refreshSessions]);

  const sessionsRef = useRef(sessions);
  sessionsRef.current = sessions;
  const activeRef = useRef(active);
  activeRef.current = active;

  function refreshChanges(sessionId: string) {
    api.sessionChanges(sessionId).then(
      (c) => activeRef.current?.id === sessionId && setChanges(c),
      () => setChanges(null),
    );
  }

  useEffect(() => {
    setChanges(null);
    if (active) refreshChanges(active.id);
  }, [active?.id]);

  // Ctrl+` : afficher ou masquer le terminal.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key === "`") {
        e.preventDefault();
        setShowTerminal((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  async function selectSession(s: Session) {
    if (!views.current.has(s.id)) {
      const data = await api.getSessionData(s.id);
      views.current.set(s.id, fromStored(data));
    }
    setActive(s);
  }

  async function addProject() {
    const dir = await open({ directory: true, multiple: false });
    if (!dir || Array.isArray(dir)) return;
    const p = await api.addProject(dir);
    setProjects(await api.listProjects());
    await newSession(p.id);
  }

  async function removeProject(p: Project) {
    if (!confirm(`Retirer « ${p.name} » de Willy ? Ses sessions seront supprimées. Les fichiers du dossier ne sont pas touchés.`))
      return;
    await api.removeProject(p.id);
    setProjects(await api.listProjects());
    if (active?.project_id === p.id) setActive(null);
  }

  async function newSession(projectId: string, isolated = false) {
    let s: Session;
    try {
      s = await api.createSession(projectId, isolated);
    } catch (e) {
      alert(`Impossible de créer la session : ${String(e)}`);
      return;
    }
    views.current.set(s.id, emptyView());
    await refreshSessions(projectId);
    setActive(s);
  }

  async function deleteSession(s: Session) {
    if (
      s.worktree &&
      !confirm(
        `Supprimer cette session isolée ? Son dossier de travail sera supprimé, avec les modifications non commitées. La branche ${s.branch} est conservée.`,
      )
    )
      return;
    disposeTerminal(s.id);
    await api.deleteSession(s.id);
    views.current.delete(s.id);
    if (active?.id === s.id) setActive(null);
    await refreshSessions(s.project_id);
  }

  async function saveSettings(s: Settings) {
    await api.saveSettings(s);
    setSettings(s);
    setShowSettings(false);
    api.listModels(serverOf(s, "main")).then(setModels, () => setModels([]));
    api.serverInfo(serverOf(s, "main")).then(setServerInfo, () => setServerInfo(null));
  }

  async function updateSettings(patch: Partial<Settings>) {
    if (!settings) return;
    const s = { ...settings, ...patch };
    setSettings(s);
    await api.saveSettings(s);
  }

  async function runCommand(command: string) {
    if (!active) return;
    const view = views.current.get(active.id)!;
    const plan = command.startsWith("/plan ") ? command.slice(6).trim() : null;
    if (command !== "/compact" && !plan) return;
    if (plan) view.blocks.push({ kind: "user", text: plan, attachments: [] });
    view.running = true;
    rerender();
    try {
      if (plan) await api.planTask(active.id, plan);
      else await api.compactSession(active.id);
    } catch (e) {
      view.running = false;
      view.blocks.push({ kind: "error", message: String(e) });
      rerender();
    }
  }

  async function send(text: string, attachments: string[]) {
    if (!active) return;
    const view = views.current.get(active.id)!;
    view.blocks.push({ kind: "user", text, attachments });
    view.running = true;
    rerender();
    try {
      await api.sendMessage(active.id, text, attachments);
    } catch (e) {
      view.running = false;
      view.blocks.push({ kind: "error", message: String(e) });
      rerender();
    }
  }

  // Défilement automatique tant que l'utilisateur est en bas.
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  const view = active ? views.current.get(active.id) : undefined;
  useEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  });
  useEffect(() => {
    stick.current = true;
  }, [active?.id]);

  const running = new Set<string>();
  const waiting = new Set<string>();
  for (const [id, v] of views.current) {
    if (v.running) running.add(id);
    if (hasPendingPermission(v.blocks)) waiting.add(id);
  }

  const project = active ? projects.find((p) => p.id === active.project_id) : undefined;
  const mainServer = settings && serverOf(settings, "main");
  const server: ServerStatus | null = mainServer && {
    ok: models.length > 0,
    name: serverInfo?.kind ?? (mainServer.provider === "ollama" ? "Ollama" : hostOf(mainServer.base_url)),
    contextWindow: serverInfo?.context_window ?? mainServer.context_window,
    slots: serverInfo?.slots ?? mainServer.slots,
  };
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
        onAddProject={addProject}
        onRemoveProject={removeProject}
        onNewSession={newSession}
        onSelectSession={selectSession}
        onDeleteSession={deleteSession}
        onOpenSettings={() => setShowSettings(true)}
        server={server}
      />

      <main className="flex-1 min-w-0 flex flex-col bg-bg">
        <header data-tauri-drag-region className="h-10 shrink-0 flex items-center gap-2 px-3 border-b border-line">
          {active && project && (
            <>
              <span data-tauri-drag-region className="text-xs font-medium truncate">
                {active.title}
              </span>
              {active.branch ? (
                <span
                  className="flex items-center gap-1 text-xs font-mono text-link/90 shrink-0"
                  title={`Session isolée : ${active.worktree}`}
                >
                  <Branch className="w-4 h-4" />
                  {active.branch}
                </span>
              ) : (
                <span data-tauri-drag-region className="text-xs text-faint font-mono truncate">
                  {project.path}
                </span>
              )}
              <div className="ml-auto flex items-center gap-1 shrink-0">
                {changes && (
                  <button
                    onClick={() => setDialog("changes")}
                    className="flex items-center gap-2 h-7 px-2 rounded border border-line text-xs text-muted hover:text-fg hover:bg-hover"
                    title="Voir les modifications"
                  >
                    <Diff className="w-4 h-4" />
                    {changes.files.length > 0 ? (
                      <>
                        {changes.files.length} fichier{changes.files.length > 1 ? "s" : ""}
                        <span className="font-mono text-ok">+{changes.files.reduce((n, f) => n + f.added, 0)}</span>
                        <span className="font-mono text-bad">−{changes.files.reduce((n, f) => n + f.removed, 0)}</span>
                      </>
                    ) : (
                      "Aucune modification"
                    )}
                  </button>
                )}
                <button
                  onClick={() => setDialog("docs")}
                  className="flex items-center gap-2 h-7 px-2 rounded border border-line text-xs text-muted hover:text-fg hover:bg-hover"
                  title="Index des documents"
                >
                  <Book className="w-4 h-4" /> Documents
                </button>
                <button
                  onClick={() => setShowTerminal(!showTerminal)}
                  className={`flex items-center gap-2 h-8 px-3 rounded border border-line text-xs hover:bg-hover ${
                    showTerminal ? "text-fg bg-raised border-faint" : "text-muted hover:text-fg"
                  }`}
                  title="Terminal (Ctrl+`)"
                >
                  <TermIcon className="w-4 h-4" /> Terminal
                </button>
              </div>
            </>
          )}
        </header>

        {active && view && project ? (
          <>
            <div className="flex-1 min-h-0 flex">
            <div className="flex-1 min-w-0 flex flex-col">
            <div
              ref={scroller}
              className="flex-1 overflow-y-auto"
              onScroll={(e) => {
                const el = e.currentTarget;
                stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
              }}
            >
              <div className="max-w-3xl mx-auto px-4 py-3">
                {view.blocks.length === 0 ? (
                  <div className="pt-[18vh] text-center">
                    <h1 className="text-lg font-medium tracking-tight mb-2">Que fait-on dans {project.name} ?</h1>
                    <div className="text-sm text-muted">
                      Tape <span className="font-mono text-fg">@</span> pour joindre un fichier ou un dossier, ou
                      glisse-les depuis le Finder.
                    </div>
                  </div>
                ) : (
                  <BlockList blocks={view.blocks} />
                )}
                {view.running && !hasPendingPermission(view.blocks) && (
                  <div className="flex gap-1 mt-4 pl-8">
                    {[0, 1, 2].map((i) => (
                      <span
                        key={i}
                        className="w-2 h-2 rounded-full bg-accent dot-pulse"
                        style={{ animationDelay: `${i * 0.18}s` }}
                      />
                    ))}
                  </div>
                )}
              </div>
            </div>

            <div className="shrink-0 px-4 pb-4">
              <div className="max-w-3xl mx-auto">
                <div className="lg:hidden">
                  <PlanPanel items={view.plan} />
                </div>
                <Composer
                  key={active.id}
                  sessionId={active.id}
                  projectPath={project.path}
                  running={view.running}
                  disabled={noModel}
                  onSend={send}
                  onStop={() => api.cancelTurn(active.id)}
                  onCommand={runCommand}
                  footer={
                    settings && (
                      <>
                        <select
                          title="Modèle"
                          className="h-6 px-2 rounded border border-line bg-transparent font-mono text-xs text-muted hover:text-fg outline-none max-w-48 truncate"
                          value={settings.roles.main.model}
                          onChange={(e) =>
                            updateSettings({
                              roles: { ...settings.roles, main: { ...settings.roles.main, model: e.target.value } },
                            })
                          }
                        >
                          {!models.includes(settings.roles.main.model) && (
                            <option value={settings.roles.main.model}>{settings.roles.main.model}</option>
                          )}
                          {models.map((m) => (
                            <option key={m}>{m}</option>
                          ))}
                        </select>
                        <select
                          title={MODES.find((m) => m.value === settings.permission_mode)?.hint}
                          className={`h-6 px-2 rounded border border-line bg-transparent text-xs outline-none hover:text-fg ${
                            settings.permission_mode === "full" ? "text-warn" : "text-muted"
                          }`}
                          value={settings.permission_mode}
                          onChange={(e) => updateSettings({ permission_mode: e.target.value as PermissionMode })}
                        >
                          {MODES.map((m) => (
                            <option key={m.value} value={m.value}>
                              {m.label}
                            </option>
                          ))}
                        </select>
                        {view.usage && (
                          <span
                            className={`ml-auto text-xs font-mono ${
                              view.usage.prompt_tokens / view.usage.context_window > 0.85 ? "text-warn" : "text-faint"
                            }`}
                            title="Tokens envoyés au modèle lors du dernier appel / taille du contexte"
                          >
                            {formatTokens(view.usage.prompt_tokens)} / {formatTokens(view.usage.context_window)}
                          </span>
                        )}
                      </>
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
          <div className="flex-1 flex items-center justify-center">
            <div className="text-center max-w-sm">
              <h1 className="text-xl font-medium tracking-tight mb-2">Willy</h1>
              <p className="text-sm text-muted mb-6 leading-5">
                Un agent qui travaille dans tes dossiers avec tes modèles locaux.
                {settings?.roles.main.model && (
                  <>
                    {" "}
                    Modèle actuel : <span className="font-mono text-fg">{settings.roles.main.model}</span>.
                  </>
                )}
              </p>
              {projects.length === 0 ? (
                <button
                  onClick={addProject}
                  className="inline-flex items-center gap-2 h-8 px-4 rounded bg-fg text-bg text-sm font-medium hover:opacity-90"
                >
                  <Folder />
                  Ajouter un dossier
                </button>
              ) : (
                <button
                  onClick={() => newSession(projects[0].id)}
                  className="inline-flex items-center gap-2 h-8 px-4 rounded bg-fg text-bg text-sm font-medium hover:opacity-90"
                >
                  <Plus />
                  Nouvelle session dans {projects[0].name}
                </button>
              )}
            </div>
          </div>
        )}
      </main>

      {dialog === "changes" && active && (
        <ChangesDialog
          session={active}
          onClose={() => {
            setDialog(null);
            refreshChanges(active.id);
          }}
        />
      )}
      {dialog === "docs" && active && project && settings && (
        <DocsDialog project={project} settings={settings} onClose={() => setDialog(null)} />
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
