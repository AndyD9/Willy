import { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, ASSISTANT_PROJECT, type Space, type Session, type Instructions, type OpenedFile, type PermissionMode, type Settings, type Skill } from "./api";
import { hasPendingPermission, lastUserBlock, pendingPermission, userBlocksAfter, type UserBlock } from "./blocks";
import { BlockList } from "./components/Transcript";
import { TranscriptActionsProvider } from "./components/transcript/actions";
import { SelectionReply } from "./components/transcript/SelectionReply";
import { MOD } from "./components/Kbd";
import { ActivityLine } from "./components/Activity";
import { CommandPalette, type PaletteAction } from "./components/CommandPalette";
import { Composer } from "./components/Composer";
import { PlanPanel } from "./components/PlanPanel";
import { SidePanel } from "./components/SidePanel";
import { Sidebar } from "./components/Sidebar";
import type { SettingsTab } from "./components/SettingsPage";
import { lazyNamed } from "./lazy";
import { FOLDER_DOTS, SessionsColumn, type SessionFilter } from "./components/SessionsColumn";
import { ContextCard } from "./components/ContextCard";
import { PageHeader } from "./components/PageHeader";
import { Home } from "./components/Home";
import { usePref } from "./hooks/usePref";
import { APP_NAME } from "./appId";
import { useConfirm } from "./components/Confirm";
import { useUpdater } from "./updates";
import { agentChats, agentName, badgeCount, batchOf, files, lastAuthor, later, sharesHistory, takeOverAgents, locateFile, sessionStatus, type Draft } from "./appHelpers";
import { PaneHeader, SessionHeader } from "./components/SessionHeader";
import { HandBack, MachineBar, useMachine } from "./components/machine/MachineBar";
import { SessionBanners } from "./components/SessionBanners";
import { ServersBar } from "./components/ServersBar";
import { ComposerFooter } from "./components/ComposerFooter";
import { UpdateCard } from "./components/UpdateCard";
import { AssistantWelcome, EmptyChat, EmptySession, SessionStart, type StartAction } from "./components/Welcome";
import { useAgents } from "./hooks/useAgents";
import { useCompare } from "./hooks/useCompare";
import { SpeakerProvider, WILLY } from "./speaker";
import { useSessionViews } from "./hooks/useSessionViews";
import { useServer } from "./hooks/useServer";
import { useDevServers } from "./hooks/useDevServers";
import { useCanvas } from "./hooks/useCanvas";
import { useSessions } from "./hooks/useSessions";
import { useChanges } from "./hooks/useChanges";
import { ObjectiveBar } from "./components/objectives/ObjectiveBar";
import { objectivesApi, useObjectives } from "./components/objectives/objectivesApi";
import { useAgentEvents } from "./hooks/useAgentEvents";
import { useReplay } from "./hooks/useReplay";
import { useShortcuts } from "./hooks/useShortcuts";
import { useStickToBottom } from "./hooks/useStickToBottom";
import {
  ArrowDown,
  Book,
  Branch,
  Chat as ChatIcon,
  Clock,
  Columns,
  Diff,
  Folder,
  Gear,
  ListCheck,
  Pencil,
  Plus,
  Refresh,
  Search,
  Stop,
  Frames,
  PanelLeft,
  Terminal as TermIcon,
} from "./components/icons";

// Chargés à la première utilisation : xterm, réglages, canevas et dialogues ne pèsent pas sur le démarrage.
const SettingsPage = lazyNamed(() => import("./components/SettingsPage").then((m) => m.SettingsPage));
const ChangesDialog = lazyNamed(() => import("./components/ChangesDialog").then((m) => m.ChangesDialog));
const FileEditor = lazyNamed(() => import("./components/FileEditor").then((m) => m.FileEditor));
const ReplayDialog = lazyNamed(() => import("./components/ReplayDialog").then((m) => m.ReplayDialog));
const RestoreDialog = lazyNamed(() => import("./components/RestoreDialog").then((m) => m.RestoreDialog));
const SummaryDialog = lazyNamed(() => import("./components/SummaryDialog").then((m) => m.SummaryDialog));
const DocsDialog = lazyNamed(() => import("./components/DocsDialog").then((m) => m.DocsDialog));
const CanvasPanel = lazyNamed(() => import("./components/canvas/CanvasPanel").then((m) => m.CanvasPanel));
const ChangelogDialog = lazyNamed(() => import("./components/ChangelogDialog").then((m) => m.ChangelogDialog));
const TerminalPanel = lazyNamed(() => import("./components/TerminalPanel").then((m) => m.TerminalPanel));
const AgentTerminal = lazyNamed(() => import("./components/AgentTerminal").then((m) => m.AgentTerminal));
const CompareDialog = lazyNamed(() => import("./components/CompareDialog").then((m) => m.CompareDialog));
const EnginesDialog = lazyNamed(() => import("./components/EnginesDialog").then((m) => m.EnginesDialog));
const NewObjective = lazyNamed(() => import("./components/objectives/NewObjective").then((m) => m.NewObjective));

/** Clé du stockage local qui garde la partie affichée. */
const SPACE_KEY = "willy.space";

/** Colonne de lecture, centrée : le fil, la zone de saisie, l'accueil de session. */
const COLUMN = "max-w-3xl mx-auto px-6";

export default function App() {
  /** La page des réglages est affichée à la place de la session. */
  const [showSettings, setShowSettings] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("models");
  /** L'accueil est affiché par-dessus la page Sessions (qui reste montée dessous). */
  const [home, setHome] = useState(true);
  /** Dossier du filtre « Ce dossier » de la liste des sessions. */
  const [folder, setFolder] = useState<string | null>(null);
  const [filter, setFilter] = useState<SessionFilter>("all");
  // La liste des sessions et le panneau de la session se replient d'eux-mêmes quand la fenêtre est étroite.
  const [showList, toggleList] = usePref("willy.list", "(min-width: 75rem)");
  // Le panneau de la session ne s'ouvre qu'à la demande (menu de l'en-tête) : « not all » ne correspond à aucune largeur.
  const [showPanel, togglePanel] = usePref("willy.panel", "not all");
  const [newObjective, setNewObjective] = useState(false);
  /** Partie affichée (Assistant ou Code), gardée d'un lancement à l'autre. */
  // Code par défaut : c'est la partie que connaissent ceux qui avaient Willy avant l'Assistant.
  const [space, setSpaceState] = useState<Space>(() => (localStorage.getItem(SPACE_KEY) === "assistant" ? "assistant" : "code"));
  /** Dernière session ouverte dans chaque partie, rouverte en y revenant. */
  const lastIn = useRef<Record<Space, string | null>>({ assistant: null, code: null });
  const [settingsDirty, setSettingsDirty] = useState(false);
  const [dialog, setDialog] = useState<"changes" | "docs" | "changelog" | "engines" | "compare" | "restore" | "summary" | null>(null);
  const [showTerminal, setShowTerminal] = useState(false);
  const [showCanvas, setShowCanvas] = useState(false);
  const [canvasWidth, setCanvasWidth] = useState(() => Math.round(window.innerWidth * 0.4));
  const [termHeight, setTermHeight] = useState(260);
  const [palette, setPalette] = useState(false);
  const [ask, confirmNode] = useConfirm();
  const updater = useUpdater();
  /** Fichier à montrer en ouvrant les modifications. */
  const [diffFile, setDiffFile] = useState<string | null>(null);
  /** Fichier ouvert dans l'éditeur. */
  const [editedFile, setEditedFile] = useState<OpenedFile | null>(null);
  /** Message de la session ouverte en cours de modification : la conversation reprendra de là. */
  const [editing, setEditing] = useState<UserBlock | null>(null);
  /** Fichiers écrits par l'agent depuis ce message, et si l'utilisateur veut les remettre en état à l'envoi. */
  const [restorable, setRestorable] = useState<string[]>([]);
  const [restore, setRestore] = useState(false);
  const [draft, setDraft] = useState<(Draft & { nonce: number }) | null>(null);
  /** Passage d'une réponse à citer dans la zone de saisie. */
  const [quote, setQuote] = useState<{ text: string; nonce: number } | null>(null);

  const quoteText = (text: string) => setQuote({ text, nonce: Date.now() });

  async function showError(title: string, e: unknown) {
    await ask({ title, message: String(e), alert: true });
  }

  function stopEditing() {
    setEditing(null);
    setRestorable([]);
    setRestore(false);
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
    assistant,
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
    dropSession,
    adoptBatch,
    renameSession,
  } = useSessions({ views, ask, showError, onSwitch: stopEditing });
  const { agents, agentsRef, installed, status: agentStatus, loadAgents } = useAgents({ activeRef, setUnread });
  /** Sessions d'un agent qui converse dans le fil, mais qu'on regarde en ce moment dans son terminal. */
  const [inTerminal, setInTerminalIds] = useState<Set<string>>(new Set());
  const { changes, refreshChanges } = useChanges(active?.id, activeRef);
  const devServers = useDevServers(active?.id);
  // Le canevas s'ouvre de lui-même quand l'agent y dessine.
  const canvas = useCanvas(active?.id, showCanvas, () => setShowCanvas(true));
  const { queued, sendTo, runCommand: runIn, rewindAndSend, continueIn, cancelQueued, reloadView } = useAgentEvents({
    views,
    rerender,
    sessionsRef,
    agentsRef,
    activeRef,
    setUnread,
    refreshSessions,
    refreshChanges,
    showError,
  });

  const compare = useCompare({
    active,
    ask,
    showError,
    engineName: (s) => (s.agent ? agentName(agents, s.agent) : "Willy"),
    adoptBatch,
    dropSession,
    onMerged: () => active && refreshChanges(active.id),
  });

  // Chargement initial : réglages et serveur, puis projets et sessions.
  useEffect(() => {
    (async () => {
      await loadSettings();
      await loadProjects();
      loadAgents();
    })();
  }, []);

  async function saveSettings(s: Settings) {
    await api.saveSettings(s);
    setSettings(s);
    checkServer(s);
    loadAgents();
  }

  /** Quitte la page des réglages, après accord s'il reste des modifications non enregistrées. */
  async function leaveSettings() {
    if (!showSettings) return true;
    if (
      settingsDirty &&
      !(await ask({
        title: "Quitter les réglages ?",
        message: "Tes modifications ne sont pas enregistrées : elles seront perdues.",
        confirmLabel: "Quitter sans enregistrer",
        danger: true,
      }))
    )
      return false;
    setShowSettings(false);
    return true;
  }

  function runCommand(command: string) {
    if (!active) return;
    return runIn(active.id, command);
  }

  async function send(text: string, attachments: string[]) {
    if (!active) return;
    if (compare.engines) {
      // Rien n'est parti : la demande revient dans la zone de saisie.
      if (!(await compare.launch(text, attachments))) setDraft({ text, attachments, nonce: Date.now() });
      return;
    }
    if (editing) {
      const v = views.current.get(active.id);
      const back = v ? userBlocksAfter(v.blocks, editing) : null;
      // Rien n'est parti : la nouvelle version revient dans la zone de saisie.
      const keep = () => setDraft({ text, attachments, nonce: Date.now() });
      if (back === null) {
        stopEditing();
        keep();
        await showError("Impossible de modifier ce message", "Le fil a changé depuis : choisis à nouveau le message à modifier.");
        return;
      }
      // Revenir sur le dernier message est courant et se refait ; plus haut, on perd des échanges.
      if (
        back > 0 &&
        !(await ask({
          title: "Reprendre la conversation de ce message ?",
          message: `Willy retire du fil ${later(back)}. ${
            restore
              ? `${files(restorable.length)} ${restorable.length > 1 ? "reviennent à leur" : "revient à son"} état d'avant : ${restorable.join(", ")}.`
              : "Les fichiers modifiés entre-temps ne sont pas restaurés."
          }`,
          confirmLabel: "Reprendre d'ici",
          danger: true,
        }))
      ) {
        keep();
        return;
      }
      stopEditing();
      await rewindAndSend(active.id, { text, attachments }, { block: editing, back, restore });
      return;
    }
    await sendTo(active.id, text, attachments);
  }

  /** Charge un message dans la zone de saisie pour le modifier ; à l'envoi, la conversation reprend de là. */
  function edit(block: UserBlock) {
    if (!active) return;
    const v = views.current.get(active.id);
    const back = v && !v.running ? userBlocksAfter(v.blocks, block) : null;
    if (back === null) return;
    setDraft({ text: block.text, attachments: block.attachments, nonce: Date.now() });
    setEditing(block);
    setRestore(false);
    setRestorable([]);
    // Sans réponse, la case « remettre les fichiers » ne s'affiche pas : on modifie comme avant.
    api.restorableFiles(active.id, block.text, back).then(setRestorable, () => {});
  }

  const replay = useReplay({
    active,
    views,
    rewindAndSend,
    sendTo,
    refreshSessions,
    selectSession,
    showError,
    onRewind: () => {
      if (editing) stopEditing();
    },
  });

  /** Ouvre une session neuve qui reprend la conversation jusqu'au message en cours de modification. */
  async function fork() {
    if (!active || !editing) return;
    const back = userBlocksAfter(views.current.get(active.id)?.blocks ?? [], editing);
    if (back === null) return;
    try {
      const forked = await api.forkSession(active.id, editing.text, back);
      stopEditing();
      await refreshSessions(forked.session.project_id);
      await selectSession(forked.session);
      setDraft({ text: forked.text, attachments: forked.attachments, nonce: Date.now() });
    } catch (e) {
      showError("Impossible de reprendre dans une nouvelle session", e);
    }
  }

  function editLast() {
    const v = active && views.current.get(active.id);
    const last = v ? lastUserBlock(v.blocks) : null;
    if (last) edit(last);
  }

  /** Applique un changement d'épingles à la session ouverte et affiche la liste à jour. */
  async function updatePins(change: (sessionId: string) => Promise<string[]>, failure: string) {
    if (!active) return;
    try {
      const pins = await change(active.id);
      const v = views.current.get(active.id);
      if (v) v.pins = pins;
      rerender();
    } catch (e) {
      showError(failure, e);
    }
  }

  /** Épingle un passage du fil : il restera mot pour mot dans chaque résumé du contexte. */
  const pin = (text: string) => updatePins((id) => api.addPin(id, text), "Impossible d'épingler ce passage");
  const unpin = (index: number) => updatePins((id) => api.removePin(id, index), "Impossible de retirer ce passage");

  /** Résume la session ouverte et ouvre sa suite, une session neuve qui part de ce résumé. */
  async function continueSession() {
    if (!active) return;
    const from = active;
    const next = await continueIn(from.id);
    if (!next) return;
    await refreshSessions(next.project_id);
    // L'utilisateur a pu ouvrir une autre session pendant le résumé : on ne l'en sort pas.
    if (activeRef.current?.id === from.id) await selectSession(next);
  }

  /** Mode d'autorisation de la session ouverte ; il devient aussi celui des prochaines sessions. */
  async function setMode(mode: PermissionMode) {
    if (active && settings) await setModeOf(active.id, mode);
  }

  /** Change le mode de cette session (et celui des prochaines, sauf Yolo). Faux si c'est refusé. */
  async function setModeOf(id: string, mode: PermissionMode) {
    try {
      await api.setSessionMode(id, mode);
    } catch (e) {
      showError("Impossible de changer le mode", e);
      return false;
    }
    setActive((cur) => (cur && cur.id === id ? { ...cur, permission_mode: mode } : cur));
    // Les sessions qui suivaient l'ancien mode par défaut l'ont gardé : on relit tout.
    for (const p of projects) refreshSessions(p.id);
    // Le backend a déjà enregistré le mode dans les réglages (sauf Yolo, propre à la session).
    if (mode !== "yolo") setSettings((cur) => (cur ? { ...cur, permission_mode: mode } : cur));
    return true;
  }

  /**
   * Change le moteur de la conversation ouverte, entre deux tours. Un agent CLI répond dans le fil
   * s'il sait y converser, sinon son terminal remplace le fil ; le modèle local (null) reprend la
   * conversation où elle en est. Renvoie false si le moteur n'a pas changé.
   */
  async function setAgent(agent: string | null) {
    if (!active) return false;
    const view = views.current.get(active.id);
    if (agent && view && sharesHistory(view.blocks, agent)) {
      const name = agentName(agents, agent);
      const ok = await ask({
        title: `Confier cette conversation à ${name} ?`,
        message: `${name} n'a pas vu ce qui s'est passé ici sans lui. Avec ton prochain message, Willy lui enverra un compte rendu : tes demandes, les réponses et la liste des fichiers modifiés. Cela part chez son fournisseur, sur ton abonnement.`,
        confirmLabel: `Confier à ${name}`,
      });
      if (!ok) return false;
    }
    try {
      const s = await api.setSessionAgent(active.id, agent);
      const v = views.current.get(s.id);
      if (v) v.agent = s.agent;
      setInTerminal(s.id, false);
      setActive((cur) => (cur && cur.id === s.id ? s : cur));
      refreshSessions(s.project_id);
      return true;
    } catch (e) {
      showError("Impossible de changer de moteur", e);
      return false;
    }
  }

  /** Choisit un modèle local ; si un agent CLI menait la conversation, elle lui revient d'abord. */
  async function setLocalModel(model: string) {
    if (!settings || (active?.agent && !(await setAgent(null)))) return;
    updateSettings({ roles: { ...settings.roles, main: { ...settings.roles.main, model } } });
  }

  async function reveal(path: string) {
    try {
      await revealItemInDir(path);
    } catch (e) {
      showError("Impossible d'afficher dans le Finder", e);
    }
  }

  /** Ouvre un fichier de la session dans l'éditeur. Renvoie false s'il ne s'y ouvre pas (dossier, image, hors du projet). */
  async function editFile(path: string, quiet = false) {
    if (!active) return false;
    try {
      setEditedFile(await api.openFile(active.id, path));
      return true;
    } catch (e) {
      if (!quiet) showError("Impossible d'ouvrir le fichier", e);
      return false;
    }
  }

  /** Fichier cité par un outil : son diff s'il fait partie des modifications, sinon l'éditeur, ou le Finder s'il ne s'y ouvre pas. */
  async function openFile(path: string) {
    if (!active || !project) return;
    const target = locateFile(path, active.worktree ?? project.path, changes?.files);
    if ("diff" in target) {
      setDiffFile(target.diff);
      setDialog("changes");
      return;
    }
    if (!(await editFile(target.path, true))) reveal(target.path);
  }

  /** Affiche l'état des fichiers d'instructions d'une session, tel que le serveur vient de le lire. */
  function showInstructions(sessionId: string, state: Instructions) {
    const v = views.current.get(sessionId);
    if (!v) return;
    v.instructions = state;
    rerender();
  }

  /**
   * Ouvre dans l'éditeur par défaut le fichier d'instructions du projet, ou celui de tous les
   * projets (`global`) ; il est créé s'il manque.
   */
  async function openInstructions(global: boolean) {
    if (!active) return;
    try {
      showInstructions(active.id, await api.openInstructions(active.id, global));
    } catch (e) {
      showError("Impossible d'ouvrir le fichier d'instructions", e);
    }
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

  function setSpace(next: Space) {
    setSpaceState(next);
    localStorage.setItem(SPACE_KEY, next);
  }

  /** Passe dans l'autre partie, sur la dernière session qu'on y avait ouverte. */
  async function switchSpace(next: Space) {
    if (next === space || !(await leaveSettings())) return;
    setSpace(next);
    const id = lastIn.current[next];
    const back = id ? Object.values(sessions).flat().find((s) => s.id === id) : undefined;
    if (back) selectSession(back);
    else setActive(null);
  }

  function newChat() {
    newSession(ASSISTANT_PROJECT);
  }

  function openNewSession() {
    if (space === "assistant") return newChat();
    const pid = folder ?? (chat ? null : active?.project_id) ?? projects[0]?.id;
    if (pid) newSession(pid);
    else addProject();
  }

  /** Ouvre une session depuis une liste, en quittant l'accueil (même si c'est déjà la session ouverte). */
  async function openSession(s: Session) {
    if (!(await leaveSettings())) return;
    await selectSession(s);
    setHome(false);
  }

  /** Page Sessions, dans la partie donnée, filtrée sur un dossier ou non. */
  async function showSessions(next: Space, onFolder: string | null = null) {
    if (next !== space) await switchSpace(next);
    else if (!(await leaveSettings())) return;
    if (next === "code") {
      if (onFolder) setFolder(onFolder);
      setFilter(onFolder ? "folder" : "all");
    }
    setHome(false);
  }

  /** Lance une session depuis l'accueil, dans le mode choisi : elle s'ouvre et la demande part tout de suite. */
  async function launch(projectId: string, text: string, mode: PermissionMode) {
    const s = await newSession(projectId);
    if (!s) return;
    if (mode !== (s.permission_mode ?? settings?.permission_mode ?? "manual") && !(await setModeOf(s.id, mode))) return;
    await sendTo(s.id, text, []);
  }

  /** Ouvre les réglages sur cette section (depuis Outils, l'accueil…). */
  function openSettingsAt(tab: SettingsTab) {
    setSettingsTab(tab);
    setShowSettings(true);
  }

  const view = active ? views.current.get(active.id) : undefined;
  // Moteur de la session ouverte quand ce n'est pas le modèle local. Un agent qui converse dans
  // le fil garde le fil ; son terminal ne s'affiche qu'à la demande.
  const agent = active?.agent ? { name: agentName(agents, active.agent), chat: agentChats(agents, active.agent) } : null;
  /** Le dernier échange a eu lieu avec un agent CLI (ou va avoir lieu avec lui). */
  const byAgent = !!agent || (!!view && lastAuthor(view.blocks) !== null);
  /** Qui parle dans le fil : le moteur du moment, et l'auteur de chaque réponse passée. */
  const speakerOf = (id: string | null) => (id ? { name: agentName(agents, id), agent: id } : WILLY);
  const speakers = { current: speakerOf(active?.agent ?? null), of: speakerOf };
  /** Les sessions lancées avec celle-ci sur la même demande (vide hors comparaison). */
  const batch = active ? batchOf(sessions, active) : [];
  /** Agents CLI installés à qui Willy sait envoyer une demande tout seul. */
  const chatAgents = installed.filter((a) => a.chat);
  const agentInTerminal = !!active && !!agent && (!agent.chat || inTerminal.has(active.id));
  const setInTerminal = (id: string, on: boolean) =>
    setInTerminalIds((cur) => {
      const next = new Set(cur);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  useShortcuts({
    blocked: !!(dialog || newObjective || editedFile || showSettings || confirmNode || renaming),
    palette,
    // Sur l'accueil, Entrée et Échap ne visent pas la session restée ouverte dessous.
    active: home ? null : active,
    view,
    editing: !!editing,
    toggleTerminal: () => setShowTerminal((v) => !v),
    togglePalette: () => setPalette((v) => !v),
    openSettings: () => setShowSettings(true),
    openNewSession,
  });

  const { scroller, awayFromBottom, onScroll, scrollToBottom } = useStickToBottom(active?.id);

  const { running, waiting } = sessionStatus(views.current, agentStatus);
  const badge = badgeCount(waiting, unread);
  // Les fichiers d'instructions changent hors de Willy (dans l'éditeur) ou pendant un tour
  // (/init) : leur état est relu au retour dans la fenêtre et à la fin d'un tour.
  const turnRunning = view?.running;
  useEffect(() => {
    const id = active?.id;
    if (!id || turnRunning) return;
    const refresh = () =>
      api
        .instructionsState(id)
        .then((state) => showInstructions(id, state))
        // La session a pu être supprimée entre-temps : rien à afficher.
        .catch(() => {});
    refresh();
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [active?.id, turnRunning, views, rerender]);
  useEffect(() => {
    getCurrentWindow()
      .setBadgeCount(badge > 0 ? badge : undefined)
      .catch(() => {});
  }, [badge]);

  // Une session ouverte par un autre chemin (palette, comparaison…) passe devant les réglages et
  // l'accueil, et amène dans sa partie et sur son dossier.
  useEffect(() => {
    setShowSettings(false);
    if (!active) return;
    setHome(false);
    const in_ = active.project_id === ASSISTANT_PROJECT ? "assistant" : "code";
    lastIn.current[in_] = active.id;
    if (in_ !== space) setSpace(in_);
    if (in_ === "code") setFolder(active.project_id);
  }, [active?.id]);

  /** La session ouverte est une conversation de l'Assistant : pas d'outils de code autour. */
  const chat = active?.project_id === ASSISTANT_PROJECT;
  /** La machine de l'Assistant, pour sa barre dans l'en-tête. */
  const machine = useMachine();
  /** L'Assistant n'existe que là où sa machine peut tourner (Mac Apple Silicon, macOS 14 et plus). */
  const assistantOk = machine.status?.supported === true;
  useEffect(() => {
    if (machine.status && !machine.status.supported && space === "assistant") setSpace("code");
  }, [machine.status?.supported]);
  const objectives = useObjectives();
  const objective = active && chat ? objectives.find((o) => o.session_id === active.id) : undefined;
  const openObjective = (id: string) => {
    const s = (sessions[ASSISTANT_PROJECT] ?? []).find((x) => x.id === id);
    if (s) selectSession(s);
  };
  const project = active ? (chat ? (assistant ?? undefined) : projects.find((p) => p.id === active.project_id)) : undefined;

  // Skills du projet ouvert, pour les proposer après « / ».
  const [skills, setSkills] = useState<Skill[]>([]);
  const loadSkills = () =>
    api
      .skillsList(project?.id ?? null)
      .then((o) => setSkills(o.skills))
      .catch(() => setSkills([]));
  useEffect(() => {
    loadSkills();
  }, [project?.id]);
  const pending = view ? pendingPermission(view.blocks) : null;
  // Comparer se décide avant la première demande, dans un dépôt git (une branche par moteur),
  // quand il y a au moins deux moteurs à qui Willy sait l'envoyer.
  const canCompare =
    !!project?.is_git &&
    !!view &&
    view.blocks.length === 0 &&
    chatAgents.length + (settings?.roles.main.model ? 1 : 0) >= 2;
  const queuedMsg = active ? queued.current.get(active.id) : undefined;
  /** Session ouverte et encore vide : le titre, la zone de saisie, puis les raccourcis. */
  const empty = !!view && view.blocks.length === 0;
  const startActions: StartAction[] = [];
  if (empty && active && project && !chat) {
    if (!active.agent)
      startActions.push({ label: "/plan", icon: <ListCheck />, mono: true, run: () => setDraft({ text: "/plan ", attachments: [], nonce: Date.now() }) });
    if (canCompare) startActions.push({ label: "Comparer des moteurs", icon: <Columns />, run: () => setDialog("engines") });
    if (project.is_git) startActions.push({ label: "Session isolée", icon: <Branch />, run: () => newSession(project.id, true) });
    startActions.push({ label: "Chercher", icon: <Search />, run: () => setPalette(true) });
  }
  const recent =
    empty && active
      ? (sessions[active.project_id] ?? [])
          .filter((s) => s.id !== active.id)
          .sort((a, b) => b.updated_at - a.updated_at)
          .slice(0, 4)
      : [];

  const paletteActions: PaletteAction[] = [];
  const here = (chat ? undefined : project) ?? projects[0];
  if (assistantOk) {
    paletteActions.push({ id: "chat", label: "Nouvelle conversation avec l'Assistant", icon: <ChatIcon />, hint: space === "assistant" ? `${MOD}N` : undefined, run: newChat });
    paletteActions.push({ id: "objective", label: "Nouvel objectif de l'Assistant", icon: <Clock />, run: () => setNewObjective(true) });
  }
  if (objectives.some((o) => o.state === "active"))
    paletteActions.push({
      id: "stop-all",
      label: "Arrêt d'urgence de l'Assistant",
      icon: <Stop />,
      run: () => objectivesApi.stopAll().catch((e) => showError("Arrêt d'urgence impossible", e)),
    });
  if (here) {
    paletteActions.push({ id: "new", label: `Nouvelle session dans ${here.name}`, icon: <Plus />, hint: space === "code" ? `${MOD}N` : undefined, run: () => newSession(here.id) });
    if (here.is_git)
      paletteActions.push({ id: "new-iso", label: `Nouvelle session isolée dans ${here.name}`, icon: <Branch />, run: () => newSession(here.id, true) });
  }
  if (here)
    for (const a of installed)
      paletteActions.push({
        id: `new-agent-${a.id}`,
        label: `Nouvelle session avec ${a.name} dans ${here.name}`,
        icon: <TermIcon />,
        run: () => newSession(here.id, here.is_git, a.id),
      });
  for (const p of projects)
    if (p.id !== here?.id)
      paletteActions.push({ id: `new-${p.id}`, label: `Nouvelle session dans ${p.name}`, icon: <Plus />, run: () => newSession(p.id) });
  paletteActions.push({ id: "add", label: "Ajouter un dossier", icon: <Folder />, run: addProject });
  if (active && !chat) {
    paletteActions.push(
      { id: "term", label: showTerminal ? "Masquer le terminal" : "Afficher le terminal", icon: <TermIcon />, hint: "Ctrl+`", run: () => setShowTerminal((v) => !v) },
      { id: "canvas", label: showCanvas ? "Masquer le canevas de design" : "Afficher le canevas de design", icon: <Frames />, run: () => setShowCanvas((v) => !v) },
      { id: "changes", label: "Voir les modifications", icon: <Diff />, run: () => setDialog("changes") },
      { id: "rename", label: "Renommer la session", icon: <Pencil />, run: () => setRenaming(active.id) },
      { id: "docs", label: "Index des documents", icon: <Book />, run: () => setDialog("docs") },
    );
    if (!view?.running && !active.agent) paletteActions.push({ id: "compact", label: "Résumer le contexte maintenant", icon: <ListCheck />, run: () => runCommand("/compact") });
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

  const attention = new Set([...waiting, ...unread]);
  const listToggle = (
    <button
      className="btn-icon size-10 rounded-md"
      onClick={toggleList}
      aria-pressed={showList}
      aria-label={showList ? "Masquer la liste" : "Afficher la liste"}
      title={showList ? "Masquer la liste" : "Afficher la liste"}
    >
      <PanelLeft />
    </button>
  );
  const terminalToggle = active && !chat && (
    <button
      onClick={() => setShowTerminal(!showTerminal)}
      className={`btn-square ${showTerminal ? "btn-on" : ""}`}
      aria-pressed={showTerminal}
      aria-label="Terminal"
      title="Terminal (Ctrl+`)"
    >
      <TermIcon />
    </button>
  );
  const newLabel = space === "assistant" ? "Nouvelle conversation" : "Nouvelle session";
  const folderName = projects.find((p) => p.id === folder)?.name;

  return (
    <div className="h-full flex gap-3 p-3">
      <Sidebar
        page={showSettings ? "settings" : home ? "home" : "sessions"}
        settingsTab={settingsTab}
        space={space}
        assistant={assistantOk}
        folder={filter === "folder" ? folder : null}
        projects={projects}
        sessions={sessions}
        attention={attention}
        agents={installed}
        onHome={async () => {
          if (await leaveSettings()) setHome(true);
        }}
        onSessions={() => showSessions("code")}
        onAssistant={() => showSessions("assistant")}
        onFolder={(id) => showSessions("code", id)}
        onAddProject={addProject}
        onRemoveProject={removeProject}
        onRevealProject={(p) => reveal(p.path)}
        onNewSession={async (...args) => {
          if (await leaveSettings()) newSession(...args);
        }}
        onTool={openSettingsAt}
        onOpenSettings={() => {
          // Réglages rouvre la dernière section, sauf si c'était un outil (ouvert depuis Outils).
          if (["skills", "mcp", "cli"].includes(settingsTab)) setSettingsTab("models");
          setShowSettings(true);
        }}
        onRetryServer={() => checkServer()}
        notice={updateCard}
        server={server}
        model={settings?.roles.main.model || undefined}
        version={updater.version}
        onOpenChangelog={() => setDialog("changelog")}
        onSearch={() => setPalette(true)}
        context={
          !home && !showSettings && active && view ? (
            <ContextCard
              usage={view.usage ?? null}
              agent={agent?.name}
              lastCompaction={view.lastCompaction}
              busy={view.running}
              onCompact={() => runCommand("/compact")}
              onContinue={view.blocks.length > 0 && !active.worktree && !chat ? continueSession : undefined}
            />
          ) : null
        }
      />

      {/* Le panneau blanc, à 12 px du bord de la fenêtre : liste des sessions, session ouverte, puis
          canevas ou panneau de la session. L'accueil et les réglages se posent dessus. */}
      <main className="relative flex-1 min-w-0 flex flex-col rounded-xl border border-edge bg-bg overflow-hidden">
        <SpeakerProvider value={speakers}>
        {chat && machine.status?.control && <HandBack />}
        {objective && <ObjectiveBar objective={objective} />}

        <div className="flex-1 min-h-0 flex">
          {/* Le canevas a besoin de place : la liste se retire tant qu'il est ouvert. */}
          {showList && !(showCanvas && !chat && active) && (
            <SessionsColumn
              space={space}
              projects={projects}
              sessions={sessions}
              folder={folder}
              filter={filter}
              newLabel={newLabel}
              onNew={openNewSession}
              activeSession={active?.id ?? null}
              running={running}
              waiting={waiting}
              unread={unread}
              agents={agents}
              objectives={new Set(objectives.map((o) => o.session_id))}
              model={settings?.roles.main.model || undefined}
              renaming={renaming}
              onStartRename={setRenaming}
              onRename={renameSession}
              onSelectSession={openSession}
              onDeleteSession={deleteSession}
            />
          )}

          <section aria-label="Session ouverte" className="flex-1 min-w-80 min-h-0 flex flex-col">
        {active && view && project ? (
          <>
            {chat ? (
              <>
                <PaneHeader lead={listToggle} title={active.title} />
                {/* La machine sur sa ligne : le titre garde sa place. */}
                {machine.status && (
                  <div className="shrink-0 flex items-center px-4 py-2 border-b border-line">
                    <MachineBar status={machine.status} stats={machine.stats} onOpenSettings={() => setShowSettings(true)} />
                  </div>
                )}
              </>
            ) : (
              <SessionHeader
                lead={listToggle}
                actions={terminalToggle}
                dot={FOLDER_DOTS[Math.max(0, projects.findIndex((x) => x.id === project.id)) % FOLDER_DOTS.length]}
                session={active}
                project={project}
                changes={changes}
                engine={agent?.name ?? (settings?.roles.main.model || "Modèle local")}
                showCanvas={showCanvas}
                showPanel={showPanel}
                compared={batch.length}
                onCompare={() => setDialog("compare")}
                onOpenChanges={() => setDialog("changes")}
                onOpenDocs={() => setDialog("docs")}
                onToggleCanvas={() => setShowCanvas(!showCanvas)}
                onTogglePanel={togglePanel}
                onRename={() => setRenaming(active.id)}
              />
            )}
            <div className="flex-1 min-h-0 flex flex-col">
            {agent && agents.length === 0 ? (
              // Les agents ne sont pas encore lus : on ne sait pas s'il faut le fil ou le terminal.
              <div className="flex-1" />
            ) : agent && agentInTerminal ? (
              <AgentTerminal
                session={active}
                name={agent.name}
                status={agentStatus[active.id]}
                onStarted={() => {
                  refreshSessions(active.project_id);
                  refreshChanges(active.id);
                }}
                onBackToChat={agent.chat ? () => setInTerminal(active.id, false) : undefined}
              />
            ) : (
            <>
            <div className={`relative min-h-0 flex flex-col ${empty ? "shrink-0" : "flex-1"}`}>
            {awayFromBottom && (
              <button
                className="btn absolute z-10 bottom-4 left-1/2 -translate-x-1/2 shadow-xl"
                onClick={scrollToBottom}
              >
                <ArrowDown /> Revenir en bas
              </button>
            )}
            <div
              ref={scroller}
              className="flex-1 overflow-y-scroll"
              onScroll={onScroll}
            >
              {/* La piste de défilement est toujours réservée (overflow-y-scroll), et compensée par
                  pr-3 sous le fil, pour que la zone de saisie reste alignée sur la colonne. */}
              <div className={`${COLUMN} min-h-full pt-6 pb-4`}>
                {empty ? (
                  chat ? <EmptyChat /> : <EmptySession projectName={project.name} branch={active.branch} />
                ) : (
                  <TranscriptActionsProvider
                    value={{
                      onOpenFile: openFile,
                      onQuote: quoteText,
                      loadImage: settings?.show_images ? (name) => api.readImage(active.id, name) : undefined,
                      // L'agent CLI garde sa propre conversation : rien à y retirer d'ici.
                      onEdit: view.running || byAgent ? undefined : edit,
                      onReplay: view.running || byAgent ? undefined : replay.replay,
                      onRetry: view.running || byAgent ? undefined : () => rewindAndSend(active.id),
                      onEditSummary: view.running || byAgent ? undefined : () => setDialog("summary"),
                    }}
                  >
                    <BlockList blocks={view.blocks} running={view.running} />
                    <SelectionReply onQuote={quoteText} onPin={agent ? undefined : pin} />
                  </TranscriptActionsProvider>
                )}
                {view.running && view.activity && !hasPendingPermission(view.blocks) && (
                  <ActivityLine activity={view.activity} />
                )}
              </div>
            </div>

            </div>
            <div className="shrink-0">
              <div className="pr-3">
              <div className={`${COLUMN} pb-4`}>
                {/* Sans le panneau de la session, le plan s'affiche au-dessus de la zone de saisie. */}
                {!(showPanel && !showCanvas && !chat) && <PlanPanel items={view.plan} />}
                <ServersBar
                  servers={devServers}
                  onStop={(name) =>
                    api.stopServer(active.id, name).catch((e) => showError(`Impossible d'arrêter le serveur ${name}`, e))
                  }
                />
                <SessionBanners
                  supervision={view.supervision}
                  onSetSupervision={(on) =>
                    api.setSupervision(active.id, on).catch((e) => showError("Impossible de changer la supervision", e))
                  }
                  serverDown={!!settings && !serverOk && !agent}
                  checking={checking}
                  onRetryServer={() => checkServer()}
                  onOpenSettings={() => setShowSettings(true)}
                  pending={pending}
                  queued={queuedMsg}
                  onCancelQueued={() => cancelQueued(active.id)}
                  editing={editing ? (userBlocksAfter(view.blocks, editing) ?? 0) : null}
                  restorable={restorable}
                  restore={restore}
                  onRestore={setRestore}
                  onPreviewRestore={() => setDialog("restore")}
                  onFork={active.worktree ? undefined : fork}
                />
              </div>
              </div>
                <Composer
                  key={active.id}
                  sessionId={active.id}
                  projectPath={project.path}
                  running={view.running}
                  disabled={agent ? null : noModel}
                  onSend={send}
                  onStop={() => api.cancelTurn(active.id)}
                  onCommand={runCommand}
                  localCommands={!agent}
                  skills={chat ? [] : skills}
                  chat={chat}
                  onEditLast={byAgent ? undefined : editLast}
                  draft={draft}
                  quote={quote}
                  editing={!!editing}
                  onCancelEdit={stopEditing}
                  footer={
                    settings && (
                      <ComposerFooter
                        settings={settings}
                        models={models}
                        mode={mode}
                        // La jauge mesure le contexte du modèle local, pas celui d'un agent CLI.
                        usage={agent ? null : view.usage}
                        // L'Assistant reste au modèle local : les agents CLI travaillent dans un dossier.
                        agents={view.running || chat ? [] : takeOverAgents(view.blocks, installed)}
                        agent={
                          active.agent && agent
                            ? { id: active.agent, name: agent.name, onTerminal: () => setInTerminal(active.id, true) }
                            : undefined
                        }
                        running={view.running}
                        chat={chat}
                        compare={
                          canCompare
                            ? {
                                names: compare.engines && compare.engines.map((e) => speakerOf(e).name),
                                onOpen: () => setDialog("engines"),
                              }
                            : undefined
                        }
                        onAgent={setAgent}
                        onModel={setLocalModel}
                        onMode={setMode}
                      />
                    )
                  }
                />
            </div>
            {empty && (
              <div className="flex-1 min-h-0 overflow-y-scroll">
                <div className={`${COLUMN} min-h-full pb-4 flex flex-col`}>
                  <SessionStart
                    actions={startActions}
                    recent={recent}
                    engineOf={(s) => (s.agent ? agentName(agents, s.agent) : "modèle local")}
                    onSelectSession={selectSession}
                    chat={chat}
                  />
                </div>
              </div>
            )}
            </>
            )}
            </div>
          </>
        ) : space === "assistant" ? (
          <div className="flex-1 min-h-0 flex flex-col">
            <PaneHeader lead={listToggle} title="Assistant" />
            <AssistantWelcome
              model={settings?.roles.main.model}
              onNewChat={newChat}
              onNewObjective={() => setNewObjective(true)}
              objectives={objectives}
              onOpenObjective={openObjective}
            />
          </div>
        ) : (
          <div className="flex-1 min-h-0 flex flex-col">
          <PaneHeader lead={listToggle} title={folderName ?? "Sessions"} />
          <div className="flex-1 min-h-0 flex flex-col items-center justify-center gap-4 p-8 text-center">
            <div className="brand size-12 rounded-lg text-xl">W</div>
            <div>
              <h2 className="text-lg font-semibold tracking-tight">Aucune session ouverte</h2>
              <p className="mt-1 text-sm text-muted">Choisis-en une dans la liste, ou commence-en une nouvelle.</p>
            </div>
            <button className="btn btn-primary" onClick={openNewSession}>
              <Plus /> Nouvelle session{folderName && ` dans ${folderName}`}
            </button>
          </div>
          </div>
        )}
          </section>

          {active && view && project && showCanvas && !chat && (
            <CanvasPanel
              sessionId={active.id}
              overview={canvas.overview}
              width={canvasWidth}
              onResizeWidth={setCanvasWidth}
              onClose={() => setShowCanvas(false)}
              onQuote={quoteText}
              onPlaced={canvas.reload}
              onError={showError}
            />
          )}
          {/* Le canevas prend la place du panneau de la session. */}
          {active && view && project && showPanel && !showCanvas && settings && !chat && !agentInTerminal && (
            <SidePanel
              view={view}
              session={active}
              project={project}
              model={settings.roles.main.model}
              serverName={server?.name ?? ""}
              agent={agent?.name}
              onOpenSettings={() => setShowSettings(true)}
              onOpenChanges={() => setDialog("changes")}
              onOpenFile={openFile}
              onOpenInstructions={openInstructions}
              onRemovePin={unpin}
              origin={(sessions[active.project_id] ?? []).find((s) => s.id === active.continued_from)}
              onOpenSession={selectSession}
              onSkipStep={(i) => api.skipStep(active.id, i)}
            />
          )}
        </div>
        {active && project && showTerminal && !chat && (
          <TerminalPanel
            sessionId={active.id}
            cwd={active.worktree ?? project.path}
            height={termHeight}
            onResizeHeight={setTermHeight}
            onClose={() => setShowTerminal(false)}
          />
        )}
        </SpeakerProvider>

        {/* Par-dessus la page Sessions, qui reste montée dessous (terminal, position dans le fil). */}
        {home && !showSettings && (
          <div className="absolute inset-0 z-10 flex flex-col bg-bg">
            <PageHeader over={APP_NAME} title="Accueil" onSearch={() => setPalette(true)}>
              {terminalToggle}
            </PageHeader>
            <Home
              projects={projects}
              sessions={sessions}
              folder={folder}
              server={server}
              defaultMode={settings?.permission_mode ?? "manual"}
              onLaunch={launch}
              onAddProject={addProject}
              onOpenFolder={(id) => showSessions("code", id)}
              onSelectSession={openSession}
              onSeeAll={() => showSessions("code")}
              onTestServer={() => checkServer()}
              onOpenModels={() => openSettingsAt("models")}
            />
          </div>
        )}
        {showSettings && settings && (
          <SettingsPage
            settings={settings}
            projectId={(chat ? null : active?.project_id) ?? projects[0]?.id ?? null}
            onSkillsChange={loadSkills}
            assistant={assistantOk}
            onSave={saveSettings}
            onDirty={setSettingsDirty}
            onClose={leaveSettings}
            tab={settingsTab}
            onTab={setSettingsTab}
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
      {editedFile && active && (
        <FileEditor
          key={editedFile.abs}
          sessionId={active.id}
          file={editedFile}
          onReveal={reveal}
          onSaved={() => refreshChanges(active.id)}
          onClose={() => setEditedFile(null)}
        />
      )}
      {dialog === "restore" && active && editing && (
        <RestoreDialog
          sessionId={active.id}
          expected={editing.text}
          back={userBlocksAfter(view?.blocks ?? [], editing) ?? 0}
          onClose={() => setDialog(null)}
        />
      )}
      {replay.pending && active && (
        <ReplayDialog
          replay={replay.pending}
          onConfirm={replay.confirm}
          onFork={active.worktree ? undefined : replay.fork}
          onClose={replay.cancel}
        />
      )}
      {dialog === "summary" && active && (
        <SummaryDialog sessionId={active.id} onSaved={() => reloadView(active.id)} onClose={() => setDialog(null)} />
      )}
      {dialog === "docs" && active && project && settings && (
        <DocsDialog project={project} settings={settings} onClose={() => setDialog(null)} />
      )}
      {dialog === "engines" && settings && (
        <EnginesDialog
          localModel={settings.roles.main.model}
          agents={chatAgents}
          chosen={compare.engines}
          onChoose={(engines) => {
            compare.setEngines(engines);
            setDialog(null);
          }}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === "compare" && active && batch.length > 1 && (
        <CompareDialog
          sessions={batch}
          activeId={active.id}
          running={running}
          waiting={waiting}
          speakerOf={speakerOf}
          onOpen={(s) => {
            setDialog(null);
            selectSession(s);
          }}
          onDiff={async (s) => {
            await selectSession(s);
            setDialog("changes");
          }}
          onKeep={async (s) => {
            if (!(await compare.keep(s))) return;
            // Les autres sessions ont pu être supprimées, celle qui était ouverte comprise.
            setDialog(null);
            selectSession(s);
          }}
          onClose={() => setDialog(null)}
        />
      )}
      {newObjective && (
        <NewObjective
          onClose={() => setNewObjective(false)}
          onCreated={async (s) => {
            setNewObjective(false);
            await refreshSessions(ASSISTANT_PROJECT);
            await selectSession(s);
          }}
        />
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
          onOpenFile={editFile}
          onClose={() => setPalette(false)}
        />
      )}
    </div>
  );
}
