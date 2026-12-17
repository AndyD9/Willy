import { Fragment, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useDismiss } from "../hooks/useDismiss";
import { ASSISTANT_PROJECT, type Project, type Session, type Space } from "../api";
import type { Lead, LeadChoice } from "../bots";
import type { ServerStatus } from "../hooks/useServer";
import { BotFace } from "../speaker";
import { APP_NAME } from "../appId";
import { awaitsYou } from "../appHelpers";
import { Dots } from "./Dots";
import { isMac, MOD } from "./Kbd";
import { FOLDER_DOTS } from "./SessionsColumn";
import {
  Bot,
  Branch,
  Chat,
  Chip,
  Eye,
  Folder,
  Home,
  More,
  PanelLeft,
  Plug,
  Plus,
  Refresh,
  Room,
  Search,
  Server,
  Sliders,
  Spark,
  Spinner,
  Terminal,
  Trash,
  UpDown,
} from "./icons";

/** Page affichée dans la feuille principale. */
export type Page = "home" | "sessions" | "settings";

/** Sections des réglages ouvertes directement depuis la section Outils. */
export type ToolTab = "skills" | "mcp" | "cli";

const TOOLS: { tab: ToolTab; label: string; icon: ReactNode }[] = [
  { tab: "skills", label: "Skills", icon: <Spark /> },
  { tab: "mcp", label: "Connecteurs", icon: <Plug /> },
  { tab: "cli", label: "Agents CLI", icon: <Terminal /> },
];

interface Props {
  page: Page;
  /** Section des réglages affichée, pour marquer l'outil ouvert. */
  settingsTab: string | null;
  /** Partie affichée : les conversations de l'Assistant, ou les projets de Code. */
  space: Space;
  /** L'Assistant est possible ici : sans lui, Willy n'a que Code. */
  assistant: boolean;
  /** Dossier choisi dans la liste des sessions (la liste ne montre alors que lui). */
  folder: string | null;
  projects: Project[];
  /** Sans les salons, qui ont leur ligne. */
  sessions: Record<string, Session[]>;
  /** Le salon de chaque projet, s'il a déjà été ouvert. */
  rooms: Record<string, Session>;
  activeSession: string | null;
  /** Sessions où l'on demande un accord ou une réponse. */
  waiting: Set<string>;
  /** Sessions qui ont fini un tour pas encore vu. */
  unread: Set<string>;
  /** Sessions où quelqu'un travaille en ce moment. */
  running: Set<string>;
  /** Qui peut mener une nouvelle session, à part le bot par défaut. */
  leads: LeadChoice[];
  onHome: () => void;
  onSessions: () => void;
  onAssistant: () => void;
  onFolder: (projectId: string) => void;
  onRoom: (projectId: string) => void;
  onAddProject: () => void;
  onRemoveProject: (p: Project) => void;
  onRevealProject: (p: Project) => void;
  /** `lead` : qui la mène, au lieu du bot par défaut. */
  onNewSession: (projectId: string, isolated: boolean, lead?: Lead) => void;
  onTool: (tab: ToolTab) => void;
  onOpenSettings: () => void;
  onRetryServer: () => void;
  server: ServerStatus | null;
  /** Modèle de l'agent principal. */
  model: string | undefined;
  /** Encart au-dessus des réglages (mise à jour disponible…). */
  notice?: ReactNode;
  /** Version de Willy (vide tant qu'elle n'est pas lue). */
  version?: string;
  onOpenChangelog: () => void;
  /** Ouvre la palette de commandes (recherche). */
  onSearch: () => void;
  /** Au-dessus du modèle : la jauge de contexte de la session ouverte. */
  context?: ReactNode;
}

const COLLAPSED_KEY = "willy.sidebar.collapsed";

/** Carte de la barre latérale (serveur) : tuile `md`, à 8 px du bord, d'où `xl`. */
const CARD = "flex items-center gap-3 w-full p-2 rounded-xl frame frame-edge bg-bg text-left hover:frame-line-strong";

/** Écart entre la barre et son menu, et entre le menu et le bas de la fenêtre. */
const MENU_GAP = 8;

/**
 * Menu ouvert à droite de la ligne qui le contient. Placé par rapport à la fenêtre : la barre, qui
 * défile, couperait ce qui en dépasse. Trop bas, il remonte pour rester entier.
 */
function SideMenu({ className, children }: { className: string; children: ReactNode }) {
  const menu = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = menu.current!;
    const row = el.parentElement!.getBoundingClientRect();
    el.style.left = `${row.right + MENU_GAP}px`;
    el.style.top = `${Math.max(MENU_GAP, Math.min(row.top, window.innerHeight - el.offsetHeight - MENU_GAP))}px`;
  });
  return (
    <div ref={menu} role="menu" className={`fixed z-40 menu p-1 ${className}`}>
      {children}
    </div>
  );
}

/** Barre repliée : l'état d'une ligne se pose sous son icône. */
const UNDER = "absolute inset-x-0 bottom-1 justify-center";

/** Menu « Nouvelle session » d'un dossier : dans le dossier, isolée, ou avec un autre bot. */
function NewSessionMenu({ proj, leads, onPick }: { proj: Project; leads: LeadChoice[]; onPick: (isolated: boolean, lead?: Lead) => void }) {
  const item = "w-full text-left px-3 py-2 rounded-sm hover:bg-hover";
  return (
    <SideMenu className="w-64">
      <button role="menuitem" className={item} onClick={() => onPick(false)}>
        <div className="flex items-center gap-2 text-sm">
          <Chat /> Dans le dossier
        </div>
        <div className="text-xs text-faint mt-1 pl-6">Travaille directement sur ta copie.</div>
      </button>
      {proj.is_git && (
        <button role="menuitem" className={item} onClick={() => onPick(true)}>
          <div className="flex items-center gap-2 text-sm">
            <Branch /> Isolée (worktree git)
          </div>
          <div className="text-xs text-faint mt-1 pl-6">Copie séparée sur sa propre branche, sans toucher à ton dossier.</div>
        </button>
      )}
      {leads.length > 0 && <div className="sep" />}
      {leads.map((l) => (
        <button
          key={l.name}
          role="menuitem"
          className="menu-item"
          title={`${l.name} ${l.face ? "répond dans le fil" : "travaille dans son terminal"}${proj.is_git ? ", sur une copie isolée" : ""} · ${l.where}`}
          onClick={() => onPick(proj.is_git, l.lead)}
        >
          {l.face ? <BotFace face={l.face} tinted /> : <Terminal />} Avec {l.name}
        </button>
      ))}
    </SideMenu>
  );
}

/**
 * Ce qui se passe dans ces sessions : trois points verts quand l'une travaille, jaunes quand l'une
 * attend l'utilisateur ; un point jaune fixe pour une réponse pas encore lue. Rien sinon.
 */
function Activity({ list, p, className = "" }: { list: Session[]; p: Props; className?: string }) {
  const others = list.filter((s) => !awaitsYou(s, p.waiting, p.unread));
  const waits = list.length - others.length;
  const busy = others.filter((s) => p.running.has(s.id)).length;
  const unread = others.some((s) => p.unread.has(s.id));
  if (waits + busy === 0 && !unread) return null;
  const sessions = (n: number) => (n === 1 ? "1 session" : `${n} sessions`);
  const label = [waits > 0 && `${sessions(waits)} en attente de ta réponse`, busy > 0 && `${sessions(busy)} en cours`].filter(Boolean).join(", ");
  return (
    <span className={`flex items-center gap-1 ${className}`}>
      {unread && <span role="img" className="mark bg-accent" aria-label="Une réponse à lire" title="Une réponse à lire" />}
      {waits + busy > 0 && <Dots size="small" tone={waits > 0 ? "waiting" : "working"} label={label} />}
    </span>
  );
}

/** Le salon d'un projet, sous son dossier. */
function RoomRow({ proj, p }: { proj: Project; p: Props }) {
  const room = p.rooms[proj.id];
  return (
    <button className="nav pl-10" aria-current={inRoom(p, proj.id) ? "page" : undefined} title={`Salon de ${proj.name} : discuter du projet avec tes bots`} onClick={() => p.onRoom(proj.id)}>
      <Room className="text-faint" />
      <span className="flex-1 truncate">Salon</span>
      {room && <Activity list={[room]} p={p} />}
    </button>
  );
}

const inRoom = (p: Props, projectId: string) => p.page === "sessions" && !!p.activeSession && p.rooms[projectId]?.id === p.activeSession;

/** Un dossier de la section Dossiers : il filtre la liste des sessions ; au survol, ses actions. */
function FolderRow({ proj, p, collapsed, dot }: { proj: Project; p: Props; collapsed: boolean; dot: string }) {
  const [menu, setMenu] = useState<"new" | "more" | null>(null);
  const list = p.sessions[proj.id] ?? [];
  const room = p.rooms[proj.id];
  const chosen = p.page === "sessions" && p.space === "code" && p.folder === proj.id;
  const current = chosen && !inRoom(p, proj.id);

  const row = useRef<HTMLDivElement>(null);
  useDismiss(menu !== null, row, () => setMenu(null));

  const pick = (isolated: boolean, lead?: Lead) => {
    setMenu(null);
    p.onNewSession(proj.id, isolated, lead);
  };
  const newSession = () =>
    proj.is_git || p.leads.length > 0 ? setMenu(menu === "new" ? null : "new") : p.onNewSession(proj.id, false);

  return (
    <div ref={row} className="group relative">
      <button
        className="nav relative group-hover:pr-16 group-has-[:focus-visible]:pr-16 group-has-[[aria-expanded=true]]:pr-16"
        aria-current={current ? "page" : undefined}
        title={proj.path}
        onClick={() => {
          setMenu(null);
          p.onFolder(proj.id);
        }}
      >
        {collapsed ? <Folder className="text-faint" /> : <span className={`size-2 mx-1 shrink-0 rounded-sm ${dot}`} aria-hidden="true" />}
        {!collapsed && <span className="flex-1 truncate">{proj.name}</span>}
        {collapsed && <Activity list={room ? [...list, room] : list} p={p} className={UNDER} />}
        {!collapsed && (
          <span className="flex items-center gap-2 font-mono text-xs text-faint font-normal group-hover:hidden group-has-[:focus-visible]:hidden group-has-[[aria-expanded=true]]:hidden">
            <Activity list={list} p={p} />
            {list.length > 0 && list.length}
          </span>
        )}
      </button>
      {!collapsed && (
        <div className="absolute right-1 inset-y-0 flex items-center opacity-0 group-hover:opacity-100 group-has-[:focus-visible]:opacity-100 has-[[aria-expanded=true]]:opacity-100">
          <button
            title="Plus d'actions"
            aria-label={`Actions pour ${proj.name}`}
            aria-haspopup="menu"
            aria-expanded={menu === "more"}
            className="btn-icon"
            onClick={() => setMenu(menu === "more" ? null : "more")}
          >
            <More />
          </button>
          <button
            title="Nouvelle session"
            aria-label={`Nouvelle session dans ${proj.name}`}
            aria-haspopup={proj.is_git || p.leads.length > 0 ? "menu" : undefined}
            aria-expanded={proj.is_git || p.leads.length > 0 ? menu === "new" : undefined}
            className="btn-icon"
            onClick={newSession}
          >
            <Plus />
          </button>
        </div>
      )}
      {menu === "new" && <NewSessionMenu proj={proj} leads={p.leads} onPick={pick} />}
      {menu === "more" && (
        <SideMenu className="w-56">
          <button
            role="menuitem"
            className="menu-item"
            onClick={() => {
              setMenu(null);
              p.onRevealProject(proj);
            }}
          >
            <Eye /> Afficher dans le Finder
          </button>
          <button
            role="menuitem"
            className="menu-item"
            onClick={() => {
              setMenu(null);
              p.onRoom(proj.id);
            }}
          >
            <Room /> Ouvrir le salon
          </button>
          <div className="sep" />
          <button
            role="menuitem"
            className="menu-item text-bad hover:bg-bad/10"
            onClick={() => {
              setMenu(null);
              p.onRemoveProject(proj);
            }}
          >
            <Trash /> Retirer de Willy…
          </button>
        </SideMenu>
      )}
    </div>
  );
}

/** Carte du serveur de modèles : son état ; un clic ouvre ses réglages. */
function ServerCard({ server, collapsed, onOpen, onRetry }: { server: ServerStatus; collapsed: boolean; onOpen: () => void; onRetry: () => void }) {
  return (
    <div className="relative">
      <button onClick={onOpen} title="Serveur de modèles : ouvrir ses réglages" className={CARD}>
        <span className={`tile relative ${server.ok ? "tile-y" : ""}`}>
          <Server />
          <span className={`mark absolute -top-1 -right-1 ring-2 ring-canvas ${server.ok ? "bg-ok" : "bg-bad"}`} />
        </span>
        {!collapsed && (
          <span className="flex-1 min-w-0 flex flex-col">
            <span className="text-sm font-medium truncate">{server.name}</span>
            <span className="text-xs text-faint truncate">{server.ok ? server.address : "Injoignable · essai auto"}</span>
          </span>
        )}
        {!collapsed && server.ok && <UpDown className="text-faint" />}
      </button>
      {!collapsed && !server.ok && (
        <button
          disabled={server.checking}
          title="Réessayer maintenant (Willy réessaie aussi toutes les 15 s)"
          aria-label="Réessayer de joindre le serveur"
          className="btn-icon absolute right-2 top-1/2 -translate-y-1/2"
          onClick={onRetry}
        >
          {server.checking ? <Spinner /> : <Refresh />}
        </button>
      )}
    </div>
  );
}

/** Barre latérale : la marque, le serveur, la navigation (accueil, sessions, dossiers, outils), les réglages et le modèle. */
export function Sidebar(p: Props) {
  const [collapsed, setCollapsedState] = useState(() => localStorage.getItem(COLLAPSED_KEY) === "1");
  const setCollapsed = (v: boolean) => {
    setCollapsedState(v);
    localStorage.setItem(COLLAPSED_KEY, v ? "1" : "0");
  };
  const work = p.projects.flatMap((proj) => p.sessions[proj.id] ?? []);
  const chats = p.sessions[ASSISTANT_PROJECT] ?? [];
  const inSessions = p.page === "sessions";
  const tool = p.page === "settings" && TOOLS.some((t) => t.tab === p.settingsTab) ? p.settingsTab : null;
  const label = (text: string) => !collapsed && <span className="flex-1 truncate">{text}</span>;
  const count = (list: Session[]) =>
    collapsed ? (
      <Activity list={list} p={p} className={UNDER} />
    ) : (
      <span className="flex items-center gap-2 font-mono text-xs text-faint font-normal">
        <Activity list={list} p={p} />
        {list.length > 0 && list.length}
      </span>
    );
  const heading = (text: string, action?: ReactNode) =>
    collapsed ? (
      <div className="sep my-1" />
    ) : (
      <div className="flex items-center h-8 mt-4 pl-3 pr-1">
        <span className="flex-1 text-xs text-faint">{text}</span>
        {action}
      </div>
    );

  return (
    <aside className={`${collapsed ? "w-14" : "w-62"} shrink-0 h-full flex flex-col gap-1 overflow-y-auto overflow-x-hidden`}>
      {/* Zone de déplacement de la fenêtre ; sur macOS, les boutons de la fenêtre sont posés à gauche. */}
      <div
        data-tauri-drag-region
        className={`shrink-0 flex items-center gap-2 pb-3 ${collapsed ? "flex-col pt-10" : `h-12 ${isMac ? "pl-18" : "pl-2"}`}`}
      >
        <span data-tauri-drag-region className="brand size-8 rounded-md text-sm" aria-hidden="true">
          W
        </span>
        {!collapsed && (
          <span data-tauri-drag-region className="flex-1 text-base font-semibold tracking-tight">
            {APP_NAME}
          </span>
        )}
        <button className="btn-icon rounded-md" onClick={p.onSearch} aria-label="Chercher" title={`Chercher sessions, dossiers, fichiers (${MOD}K)`}>
          <Search />
        </button>
        <button
          className="btn-icon rounded-md"
          onClick={() => setCollapsed(!collapsed)}
          aria-label={collapsed ? "Déplier la barre latérale" : "Replier la barre latérale"}
          title={collapsed ? "Déplier la barre latérale" : "Replier la barre latérale"}
        >
          <PanelLeft />
        </button>
      </div>

      {p.server && <ServerCard server={p.server} collapsed={collapsed} onOpen={p.onOpenSettings} onRetry={p.onRetryServer} />}

      <nav aria-label="Navigation" className="mt-3 flex flex-col gap-1">
        <button className="nav" aria-current={p.page === "home" ? "page" : undefined} onClick={p.onHome} title="Accueil">
          <Home className="text-faint" />
          {label("Accueil")}
        </button>
        <button
          className="nav relative"
          aria-current={inSessions && p.space === "code" && !p.folder && !Object.keys(p.rooms).some((id) => inRoom(p, id)) ? "page" : undefined}
          onClick={p.onSessions}
          title="Sessions : l'agent travaille dans tes dossiers"
        >
          <Chat className="text-faint" />
          {label("Sessions")}
          {count(work)}
        </button>
        {p.assistant && (
          <button
            className="nav relative"
            aria-current={inSessions && p.space === "assistant" ? "page" : undefined}
            onClick={p.onAssistant}
            title="Assistant : un chat pour le quotidien, l'agent travaille dans sa machine"
          >
            <Bot className="text-faint" />
            {label("Assistant")}
            {count(chats)}
          </button>
        )}

        {heading(
          "Dossiers",
          <button className="btn-icon btn-icon-sm rounded-md border border-line-strong bg-bg" onClick={p.onAddProject} aria-label="Ajouter un dossier" title="Ajouter un dossier">
            <Plus />
          </button>,
        )}
        {p.projects.map((proj, i) => (
          <Fragment key={proj.id}>
            <FolderRow proj={proj} p={p} collapsed={collapsed} dot={FOLDER_DOTS[i % FOLDER_DOTS.length]} />
            {!collapsed && (p.rooms[proj.id] || p.folder === proj.id) && <RoomRow proj={proj} p={p} />}
          </Fragment>
        ))}
        {(collapsed || p.projects.length === 0) && (
          <button className="nav text-faint" onClick={p.onAddProject} title="Ajouter un dossier">
            <Plus />
            {label("Ajouter un dossier")}
          </button>
        )}

        {heading("Outils")}
        {TOOLS.map((t) => (
          <button
            key={t.tab}
            className="nav"
            aria-current={tool === t.tab ? "page" : undefined}
            onClick={() => p.onTool(t.tab)}
            title={t.label}
          >
            <span className="text-faint">{t.icon}</span>
            {label(t.label)}
          </button>
        ))}
      </nav>

      <div className="flex-1 min-h-6" />
      {!collapsed && p.notice}
      {/* Fenêtre basse : la jauge laisse la place au modèle ; le compteur reste sous la zone de saisie. */}
      {!collapsed && p.context && <div className="[@media(max-height:47.5rem)]:hidden">{p.context}</div>}
      {/* Le modèle (un clic : les nouveautés), puis les réglages. */}
      <div className={`flex items-center gap-2 mt-2 ${collapsed ? "flex-col" : "pl-1"}`}>
        {p.model && (
          <button
            onClick={p.onOpenChangelog}
            className="flex-1 min-w-0 flex items-center gap-2 p-1 rounded-md text-left hover:bg-fg/4"
            title={p.version ? `Willy ${p.version} : voir les nouveautés` : "Modèle de l'agent principal"}
          >
            <span className="flex items-center justify-center size-8 shrink-0 text-faint">
              <Chip />
            </span>
            {!collapsed && (
              <span className="flex-1 min-w-0 flex flex-col">
                <span className="font-mono text-xs font-medium truncate">{p.model}</span>
                <span className="text-xs text-faint truncate">
                  Modèle principal{p.version && ` · v${p.version}`}
                </span>
              </span>
            )}
          </button>
        )}
        <button
          className={`btn-icon size-10 rounded-md ${p.page === "settings" && !tool ? "bg-fg/7 text-fg" : ""}`}
          aria-current={p.page === "settings" && !tool ? "page" : undefined}
          onClick={p.onOpenSettings}
          aria-label="Réglages"
          title="Réglages"
        >
          <Sliders />
        </button>
      </div>
    </aside>
  );
}

