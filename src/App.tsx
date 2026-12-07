import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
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
import {
  applyEvent,
  emptyView,
  fromStored,
  hasPendingPermission,
  lastUserBlock,
  pendingPermission,
  type Block,
  type SessionView,
} from "./blocks";
import { BlockList, Kbd, MOD, PermissionButtons, TranscriptActionsProvider, isMac } from "./components/Transcript";
import { ActivityLine } from "./components/Activity";
import { CommandPalette, type PaletteAction } from "./components/CommandPalette";
import { Composer } from "./components/Composer";
import { PlanPanel } from "./components/PlanPanel";
import { SidePanel } from "./components/SidePanel";
import { Sidebar, type ServerStatus } from "./components/Sidebar";
import { SettingsDialog } from "./components/SettingsDialog";
import { ChangesDialog } from "./components/ChangesDialog";
import { DocsDialog } from "./components/DocsDialog";
import { useConfirm } from "./components/Confirm";
import { useUpdater } from "./updates";
import { TerminalPanel, disposeTerminal } from "./components/TerminalPanel";
import {
  ArrowDown,
  Book,
  Branch,
  Cross,
  Diff,
  Folder,
  Gear,
  ListCheck,
  Pencil,
  Plus,
  Refresh,
  Spinner,
  Terminal as TermIcon,
} from "./components/icons";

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

type Draft = { text: string; attachments: string[] };

/** Notification système, si l'utilisateur l'a permise (demandée à la première). */
async function notify(title: string, body: string) {
  try {
    let ok = await isPermissionGranted();
    if (!ok) ok = (await requestPermission()) === "granted";
    if (ok) sendNotification({ title, body });
  } catch {
    /* notifications indisponibles */
  }
}

/** Une ligne pour résumer la fin d'un tour : l'erreur, ou le début de la dernière réponse. */
function turnSummary(blocks: Block[]) {
  for (let i = blocks.length - 1; i >= 0; i--) {
    const b = blocks[i];
    if (b.kind === "error") return `Erreur : ${b.message}`;
    if (b.kind === "assistant" && b.text.trim()) {
      const line = b.text.trim().split("\n")[0].replace(/[#*`_>]/g, "").trim();
      return line.length > 140 ? line.slice(0, 140) + "…" : line;
    }
    if (b.kind === "user") break;
  }
  return "Tour terminé.";
}

function Banner({ tone, children }: { tone: "ask" | "bad" | "plain"; children: React.ReactNode }) {
  const cls =
    tone === "ask" ? "border-ask-line bg-ask" : tone === "bad" ? "border-bad/40 bg-bad/5" : "border-line bg-panel";
  return (
    <div role={tone === "bad" ? "alert" : "status"} className={`mb-2 rounded-lg border px-3 py-2 text-xs flex flex-wrap items-center gap-3 ${cls}`}>
      {children}
    </div>
  );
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
  const [palette, setPalette] = useState(false);
  const [ask, confirmNode] = useConfirm();
  const updater = useUpdater();
  /** Session dont le titre est en cours de modification dans la barre latérale. */
  const [renaming, setRenaming] = useState<string | null>(null);
  /** Fichier à montrer en ouvrant les modifications. */
  const [diffFile, setDiffFile] = useState<string | null>(null);
  /** Le fil n'est pas en bas : bouton pour y revenir. */
  const [awayFromBottom, setAwayFromBottom] = useState(false);
  const [checking, setChecking] = useState(false);
  /** Sessions qui ont fini un tour pas encore vu. */
  const [unread, setUnread] = useState<Set<string>>(new Set());
  /** Modification du dernier message de la session ouverte. */
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState<(Draft & { nonce: number }) | null>(null);
  const [, setTick] = useState(0);
  /** Message mis en file pendant un tour, envoyé à la fin de celui-ci. */
  const queued = useRef(new Map<string, Draft>());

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

  /** Interroge le serveur de l'agent principal ; choisit un modèle s'il n'y en a pas encore. */
  const checkServer = useCallback(async (base?: Settings) => {
    let s = base ?? settingsRef.current;
    if (!s) return;
    setChecking(true);
    try {
      const m = await api.listModels(serverOf(s, "main"));
      setModels(m);
      if (!s.roles.main.model && m.length) {
        s = { ...s, roles: { ...s.roles, main: { ...s.roles.main, model: m[0] } } };
        await api.saveSettings(s);
        setSettings(s);
      }
      api.serverInfo(serverOf(s, "main")).then(setServerInfo, () => setServerInfo(null));
    } catch {
      setModels([]);
    } finally {
      setChecking(false);
    }
  }, []);

  // Chargement initial.
  useEffect(() => {
    (async () => {
      const s = await api.getSettings();
      setSettings(s);
      await checkServer(s);
      const ps = await api.listProjects();
      setProjects(ps);
      const all: Record<string, Session[]> = {};
      for (const p of ps) all[p.id] = await api.listSessions(p.id);
      setSessions(all);
    })();
  }, []);

  // Serveur injoignable : nouvel essai toutes les 15 s, et au retour sur la fenêtre.
  // Joignable : vérification chaque minute, pour voir s'il tombe.
  const serverOk = models.length > 0;
  useEffect(() => {
    const id = setInterval(() => checkServer(), serverOk ? 60000 : 15000);
    return () => clearInterval(id);
  }, [serverOk, checkServer]);

  // Retour sur la fenêtre : la session ouverte est vue, et on revérifie le serveur s'il était tombé.
  useEffect(() => {
    const onFocus = () => {
      const id = activeRef.current?.id;
      if (id) setUnread((u) => (u.has(id) ? new Set([...u].filter((x) => x !== id)) : u));
      if (!serverOkRef.current) checkServer();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [checkServer]);

  // Événements de l'agent.
  useEffect(() => {
    const un = listen<EventEnvelope>("agent", ({ payload }) => {
      const view = views.current.get(payload.session_id);
      if (!view) return;
      applyEvent(view, payload);
      rerender();
      const ev = payload.event;
      const title = () =>
        Object.values(sessionsRef.current)
          .flat()
          .find((s) => s.id === payload.session_id)?.title ?? "Willy";
      if (ev.type === "permission_request" && !document.hasFocus()) {
        notify("Willy attend ton accord", `${title()} : ${ev.title}`);
      }
      if (ev.type === "turn_end") {
        const next = queued.current.get(payload.session_id);
        if (next) {
          queued.current.delete(payload.session_id);
          sendToRef.current(payload.session_id, next.text, next.attachments);
        } else {
          if (!document.hasFocus()) notify(`Willy a terminé · ${title()}`, turnSummary(view.blocks));
          if (!document.hasFocus() || activeRef.current?.id !== payload.session_id)
            setUnread((u) => new Set(u).add(payload.session_id));
        }
      }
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
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const serverOkRef = useRef(serverOk);
  serverOkRef.current = serverOk;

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

  async function selectSession(s: Session) {
    if (!views.current.has(s.id)) {
      const data = await api.getSessionData(s.id);
      views.current.set(s.id, fromStored(data));
    }
    if (s.id !== active?.id) {
      setEditing(false);
      setDraft(null);
    }
    setUnread((u) => (u.has(s.id) ? new Set([...u].filter((x) => x !== s.id)) : u));
    setActive(s);
  }

  async function addProject() {
    const dir = await open({ directory: true, multiple: false });
    if (!dir || Array.isArray(dir)) return;
    const p = await api.addProject(dir);
    setProjects(await api.listProjects());
    await newSession(p.id);
  }

  async function showError(title: string, e: unknown) {
    await ask({ title, message: String(e), alert: true });
  }

  async function removeProject(p: Project) {
    const ok = await ask({
      title: `Retirer « ${p.name} » de Willy ?`,
      message: "Ses sessions seront supprimées. Les fichiers du dossier ne sont pas touchés.",
      confirmLabel: "Retirer",
      danger: true,
    });
    if (!ok) return;
    await api.removeProject(p.id);
    setProjects(await api.listProjects());
    if (active?.project_id === p.id) setActive(null);
  }

  async function newSession(projectId: string, isolated = false) {
    let s: Session;
    try {
      s = await api.createSession(projectId, isolated);
    } catch (e) {
      showError("Impossible de créer la session", e);
      return;
    }
    views.current.set(s.id, emptyView());
    await refreshSessions(projectId);
    setEditing(false);
    setDraft(null);
    setActive(s);
  }

  async function deleteSession(s: Session) {
    const ok = await ask({
      title: `Supprimer « ${s.title} » ?`,
      message: s.worktree
        ? `La conversation est effacée et le dossier de travail de cette session isolée est supprimé, avec les modifications non commitées. La branche ${s.branch} est conservée.`
        : "La conversation est effacée. Les fichiers du dossier ne sont pas touchés.",
      confirmLabel: "Supprimer",
      danger: true,
    });
    if (!ok) return;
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
    checkServer(s);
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
    view.activity = { phase: command === "/compact" ? "compacting" : "prompt", since: Date.now(), chars: 0, sub: false };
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

  /** Envoie un message ; pendant un tour, le met en file (fusionné avec celui déjà en file). */
  async function sendTo(sessionId: string, text: string, attachments: string[]) {
    const view = views.current.get(sessionId);
    if (!view) return;
    if (view.running) {
      const cur = queued.current.get(sessionId);
      queued.current.set(
        sessionId,
        cur
          ? { text: `${cur.text}\n\n${text}`, attachments: [...new Set([...cur.attachments, ...attachments])] }
          : { text, attachments },
      );
      rerender();
      return;
    }
    view.blocks.push({ kind: "user", text, attachments });
    view.running = true;
    view.activity = { phase: "prompt", since: Date.now(), chars: 0, sub: false };
    rerender();
    try {
      await api.sendMessage(sessionId, text, attachments);
    } catch (e) {
      view.running = false;
      view.activity = null;
      view.blocks.push({ kind: "error", message: String(e) });
      rerender();
    }
  }
  const sendToRef = useRef(sendTo);
  sendToRef.current = sendTo;

  /** Recharge le fil d'une session depuis la base (après un retour en arrière). */
  async function reloadView(sessionId: string) {
    views.current.set(sessionId, fromStored(await api.getSessionData(sessionId)));
    rerender();
  }

  /** Retire le dernier message et sa suite, puis envoie `replacement` (ou le même message). */
  async function rewindAndSend(sessionId: string, replacement?: Draft) {
    const v = views.current.get(sessionId);
    const last = v ? lastUserBlock(v.blocks) : null;
    if (!last) return;
    try {
      // Le serveur ne retire le message que s'il est bien le dernier enregistré (un envoi refusé
      // d'emblée ne l'est pas : rien à retirer, on renvoie simplement).
      await api.rewindSession(sessionId, last.text);
    } catch (e) {
      showError("Impossible de revenir en arrière", e);
      return;
    }
    await reloadView(sessionId);
    const msg = replacement ?? { text: last.text, attachments: last.attachments };
    await sendTo(sessionId, msg.text, msg.attachments);
  }

  async function send(text: string, attachments: string[]) {
    if (!active) return;
    if (editing) {
      setEditing(false);
      setDraft(null);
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
    // Le backend a déjà enregistré le mode dans les réglages.
    setSettings((cur) => (cur ? { ...cur, permission_mode: mode } : cur));
  }

  async function renameSession(s: Session, title: string | null) {
    setRenaming(null);
    if (!title) return;
    try {
      await api.renameSession(s.id, title);
    } catch (e) {
      showError("Impossible de renommer la session", e);
      return;
    }
    await refreshSessions(s.project_id);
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
    const root = (active.worktree ?? project.path).replace(/[\\/]+$/, "");
    const isAbs = /^([a-zA-Z]:[\\/]|\/)/.test(path);
    const abs = isAbs ? path : `${root}/${path.replace(/^\.\//, "")}`;
    const rel = abs.startsWith(root + "/") ? abs.slice(root.length + 1) : null;
    if (rel && changes?.files.some((f) => f.path === rel)) {
      setDiffFile(rel);
      setDialog("changes");
      return;
    }
    reveal(abs === `${root}/.` ? root : abs);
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

  function cancelQueued(sessionId: string) {
    queued.current.delete(sessionId);
    rerender();
  }

  function openNewSession() {
    const pid = active?.project_id ?? projects[0]?.id;
    if (pid) newSession(pid);
    else addProject();
  }

  // Raccourcis clavier globaux (phase de capture, avant la zone de saisie).
  const onKey = useRef<(e: KeyboardEvent) => void>(() => {});
  onKey.current = (e: KeyboardEvent) => {
    const mod = isMac ? e.metaKey : e.ctrlKey;
    if (e.ctrlKey && e.key === "`") {
      e.preventDefault();
      setShowTerminal((v) => !v);
      return;
    }
    if (dialog || showSettings || confirmNode || renaming) return;
    if (mod && e.key.toLowerCase() === "k") {
      e.preventDefault();
      setPalette((v) => !v);
      return;
    }
    if (palette) return;
    if (mod && e.key === ",") {
      e.preventDefault();
      setShowSettings(true);
      return;
    }
    if (mod && e.key.toLowerCase() === "n" && !e.shiftKey) {
      e.preventDefault();
      openNewSession();
      return;
    }
    if (!active || !view || e.isComposing) return;
    // Seulement depuis la zone de saisie vide (ou sans élément actif) : ailleurs, Entrée et Échap
    // gardent leur sens habituel.
    const t = e.target as HTMLElement;
    const free =
      t === document.body || (t instanceof HTMLTextAreaElement && t.dataset.composer !== undefined && t.value === "");
    if (!free) return;
    const perm = pendingPermission(view.blocks);
    if (perm?.permission && (e.key === "Enter" || e.key === "Escape") && !e.shiftKey) {
      e.preventDefault();
      e.stopPropagation();
      api.respondPermission(perm.permission.requestId, e.key === "Escape" ? "deny" : mod ? "always" : "allow");
      return;
    }
    if (e.key === "Escape" && view.running && !editing) {
      e.preventDefault();
      e.stopPropagation();
      api.cancelTurn(active.id);
    }
  };
  useEffect(() => {
    const h = (e: KeyboardEvent) => onKey.current(e);
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  }, []);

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
    setAwayFromBottom(false);
  }, [active?.id]);

  const running = new Set<string>();
  const waiting = new Set<string>();
  for (const [id, v] of views.current) {
    if (v.running) running.add(id);
    if (hasPendingPermission(v.blocks)) waiting.add(id);
  }

  // Badge du Dock : sessions qui attendent ton accord, plus celles qui ont fini sans être vues.
  const badge = waiting.size + [...unread].filter((id) => !waiting.has(id)).length;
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

  const up = updater.state;
  const updateCard = (up.kind === "available" || up.kind === "installing" || (up.kind === "error" && up.update)) && (
    <div className="rounded-lg border border-accent/40 bg-accent/10 p-3 space-y-2 text-xs">
      {up.kind === "installing" ? (
        <>
          <div className="flex items-center gap-2">
            <Spinner className="text-link" />
            <span className="truncate">
              {up.total && up.done >= up.total ? "Installation…" : `Téléchargement de Willy ${up.update.version}…`}
            </span>
          </div>
          {up.total ? (
            <div className="h-1 rounded bg-hover overflow-hidden">
              <div className="h-full bg-accent" style={{ width: `${Math.min(100, Math.round((up.done / up.total) * 100))}%` }} />
            </div>
          ) : null}
        </>
      ) : (
        <>
          <div className="flex items-center gap-2">
            <span className="flex-1 min-w-0">
              {up.kind === "error" ? (
                <span className="text-bad">La mise à jour a échoué.</span>
              ) : (
                <>
                  <span className="font-medium">Willy {up.update!.version}</span>{" "}
                  <span className="text-muted">est disponible</span>
                </>
              )}
            </span>
            <button className="btn-icon btn-icon-sm" title="Plus tard" aria-label="Plus tard" onClick={updater.dismiss}>
              <Cross />
            </button>
          </div>
          {up.kind === "error" && <div className="text-faint truncate" title={up.message}>{up.message}</div>}
          <button className="btn btn-sm btn-primary w-full" onClick={installUpdate}>
            {up.kind === "error" ? "Réessayer" : "Installer et redémarrer"}
          </button>
        </>
      )}
    </div>
  );
  const mainServer = settings && serverOf(settings, "main");
  const server: ServerStatus | null = mainServer && {
    ok: serverOk,
    checking,
    name: serverInfo?.kind ?? (mainServer.provider === "ollama" ? "Ollama" : hostOf(mainServer.base_url)),
    contextWindow: serverInfo?.context_window ?? mainServer.context_window,
    slots: serverInfo?.slots ?? mainServer.slots,
  };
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
      />

      <main className="flex-1 min-w-0 flex flex-col bg-bg">
        <header data-tauri-drag-region className="h-11 shrink-0 flex items-center gap-3 pl-4 pr-2 border-b border-line">
          {active && project && (
            <>
              <span data-tauri-drag-region className="text-sm font-medium truncate">
                {active.title}
              </span>
              {active.branch ? (
                <span
                  className="flex items-center gap-1 text-xs font-mono text-link shrink-0"
                  title={`Session isolée : ${active.worktree}`}
                >
                  <Branch />
                  {active.branch}
                </span>
              ) : (
                <span data-tauri-drag-region className="text-xs text-faint font-mono truncate">
                  {project.path}
                </span>
              )}
              <div className="ml-auto flex items-center gap-2 shrink-0">
                {changes && (
                  <button onClick={() => setDialog("changes")} className="btn" title="Voir les modifications">
                    <Diff />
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
                <button onClick={() => setDialog("docs")} className="btn" title="Index des documents">
                  <Book /> Documents
                </button>
                <button
                  onClick={() => setShowTerminal(!showTerminal)}
                  className={`btn ${showTerminal ? "btn-on" : ""}`}
                  aria-pressed={showTerminal}
                  title="Terminal (Ctrl+`)"
                >
                  <TermIcon /> Terminal
                </button>
              </div>
            </>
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
                onClick={() => {
                  const el = scroller.current;
                  if (el) el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
                }}
              >
                <ArrowDown /> Revenir en bas
              </button>
            )}
            <div
              ref={scroller}
              className="flex-1 overflow-y-auto"
              onScroll={(e) => {
                const el = e.currentTarget;
                stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
                if (awayFromBottom === stick.current) setAwayFromBottom(!stick.current);
              }}
            >
              <div className="max-w-3xl mx-auto px-6 pt-6 pb-4">
                {view.blocks.length === 0 ? (
                  <div className="pt-[18vh] text-center">
                    <h1 className="text-lg font-medium tracking-tight mb-2">Que fait-on dans {project.name} ?</h1>
                    <div className="text-sm text-muted">
                      Tape <span className="font-mono text-fg">@</span> pour joindre un fichier ou un dossier, ou
                      glisse-les depuis le Finder.
                    </div>
                    <div className="mt-6 flex items-center justify-center gap-4 text-xs text-faint">
                      <span className="flex items-center gap-2">
                        <Kbd>{MOD}K</Kbd> chercher
                      </span>
                      <span className="flex items-center gap-2">
                        <Kbd>{MOD}N</Kbd> nouvelle session
                      </span>
                      <span className="flex items-center gap-2">
                        <Kbd>Échap</Kbd> interrompre
                      </span>
                    </div>
                  </div>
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
                {settings && !serverOk && (
                  <Banner tone="bad">
                    <span className="flex-1 min-w-0 text-muted">
                      <span className="text-bad">Serveur de modèles injoignable.</span> Willy réessaie toutes les 15 s.
                    </span>
                    <button disabled={checking} className="btn btn-sm" onClick={() => checkServer()}>
                      <Refresh className="w-3 h-3" /> Réessayer
                    </button>
                    <button className="btn btn-sm btn-ghost" onClick={() => setShowSettings(true)}>
                      <Gear className="w-3 h-3" /> Réglages
                    </button>
                  </Banner>
                )}
                {pending?.permission && (
                  <Banner tone="ask">
                    <span className="flex-1 min-w-0 truncate">
                      Willy attend ton accord : <span className="text-link">{pending.permission.title}</span>
                    </span>
                    <button
                      className="btn btn-sm btn-ghost"
                      onClick={() =>
                        document
                          .getElementById(`perm-${pending.permission!.requestId}`)
                          ?.scrollIntoView({ behavior: "smooth", block: "center" })
                      }
                    >
                      Voir le détail
                    </button>
                    <div className="w-full">
                      <PermissionButtons requestId={pending.permission.requestId} toolName={pending.name} />
                    </div>
                  </Banner>
                )}
                {queuedMsg && (
                  <Banner tone="plain">
                    <ListCheck className="text-muted shrink-0" />
                    <span className="flex-1 min-w-0 truncate">
                      <span className="text-muted">En file, partira à la fin du tour : </span>
                      {queuedMsg.text}
                    </span>
                    <button className="btn btn-sm btn-ghost hover:text-bad" onClick={() => cancelQueued(active.id)}>
                      Annuler
                    </button>
                  </Banner>
                )}
                {editing && (
                  <Banner tone="plain">
                    <span className="flex-1 min-w-0 text-muted">
                      <span className="text-fg">Modification de ton dernier message.</span> À l'envoi, la suite de la
                      conversation est remplacée ; les fichiers déjà modifiés restent tels quels.
                    </span>
                    <span className="flex items-center gap-2 text-faint">
                      <Kbd>Échap</Kbd> pour annuler
                    </span>
                  </Banner>
                )}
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
                  onCancelEdit={() => {
                    setEditing(false);
                    setDraft(null);
                  }}
                  footer={
                    settings && (
                      <>
                        <select
                          title="Modèle"
                          className="btn btn-sm bg-transparent font-mono max-w-48 truncate"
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
                          title={`${MODES.find((m) => m.value === mode)?.hint} (pour cette session)`}
                          aria-label="Mode d'autorisation de la session"
                          className={`btn btn-sm bg-transparent ${mode === "full" ? "text-warn hover:text-warn border-warn/40" : ""}`}
                          value={mode}
                          onChange={(e) => setMode(e.target.value as PermissionMode)}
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
          <div className="flex-1 flex items-center justify-center">
            <div className="text-center max-w-sm">
              <div className="mx-auto mb-4 size-12 rounded-lg bg-fg text-bg flex items-center justify-center font-mono text-xl font-medium">
                W
              </div>
              <h1 className="text-xl font-medium tracking-tight mb-2">Willy</h1>
              <p className="text-sm text-muted mb-6">
                Un agent qui travaille dans tes dossiers avec tes modèles locaux.
                {settings?.roles.main.model && (
                  <>
                    {" "}
                    Modèle actuel : <span className="font-mono text-fg">{settings.roles.main.model}</span>.
                  </>
                )}
              </p>
              {projects.length === 0 ? (
                <button onClick={addProject} className="btn btn-primary h-8 px-4 text-sm">
                  <Folder />
                  Ajouter un dossier
                </button>
              ) : (
                <button onClick={() => newSession(projects[0].id)} className="btn btn-primary h-8 px-4 text-sm">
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
