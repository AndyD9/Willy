import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useDismiss } from "../hooks/useDismiss";
import { useMenuKeys } from "../hooks/useMenuKeys";
import { LOOSE_FOLD, type Folds } from "../hooks/useFolds";
import { ASSISTANT_PROJECT, type Project, type Session, type Space } from "../api";
import type { Lead, LeadChoice } from "../bots";
import type { ServerStatus } from "../hooks/useServer";
import { BotFace } from "../speaker";
import { APP_NAME } from "../appId";
import { isMac, MOD } from "./Kbd";
import { Activity, FOLDER_DOTS, LOOSE_DOT, SessionList, type SessionRows } from "./SessionList";
import {
  Bot,
  Branch,
  Chat,
  Chevron,
  Chip,
  Eye,
  Folder,
  Home,
  More,
  Note,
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
  projects: Project[];
  /** Sans les salons, qui ont leur ligne. */
  sessions: Record<string, Session[]>;
  /** Les sessions sans dossier, la plus récente en tête. */
  loose: Session[];
  /** Le salon de chaque projet, s'il a déjà été ouvert. */
  rooms: Record<string, Session>;
  /** Les lignes de sessions : ce qui s'y passe, et ce qu'on peut y faire. */
  rows: SessionRows;
  /** Ce qui est déplié. */
  folds: Folds;
  /** Qui peut mener une nouvelle session, à part le bot par défaut. */
  leads: LeadChoice[];
  onHome: () => void;
  onAssistant: () => void;
  /** Le bouton du haut : une session, ou une conversation dans l'Assistant. */
  newLabel: string;
  onNew: () => void;
  onRoom: (projectId: string) => void;
  onAddProject: () => void;
  onRemoveProject: (p: Project) => void;
  onRevealProject: (p: Project) => void;
  /** `lead` : qui la mène, au lieu du bot par défaut. */
  onNewSession: (projectId: string, isolated: boolean, lead?: Lead) => void;
  /** Une session sans dossier : Willy lui en crée un. */
  onNewLoose: () => void;
  /** Range une session sans dossier dans Dossiers, avec son dossier. */
  onKeepLoose: (s: Session) => void;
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
  useMenuKeys(true, menu);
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

/** Le bouton qui déplie ou replie une ligne. */
function Fold({ open, name, onToggle }: { open: boolean; name: string; onToggle: () => void }) {
  const label = `${open ? "Replier" : "Déplier"} ${name}`;
  return (
    <button className="btn-icon btn-icon-sm" aria-expanded={open} aria-label={label} title={label} onClick={onToggle}>
      <Chevron open={open} />
    </button>
  );
}

/** Le salon d'un projet, et les sessions qui en sont parties. */
function RoomRows({ proj, asked, p }: { proj: Project; asked: Session[]; p: Props }) {
  const room = p.rooms[proj.id];
  const open = !!room && p.folds.isOpen(room.id);
  return (
    <>
      <div className="relative">
        <button
          className={`nav h-8 gap-2 pl-6 ${asked.length ? "pr-10" : ""}`}
          aria-current={room && room.id === p.rows.shown ? "page" : undefined}
          title={`Salon de ${proj.name} : discuter du projet avec tes bots`}
          onClick={() => p.onRoom(proj.id)}
        >
          <Room className="text-faint" />
          <span className="flex-1 truncate">Salon</span>
          {room && <Activity list={open ? [room] : [room, ...asked]} rows={p.rows} />}
        </button>
        {room && asked.length > 0 && (
          <span className="absolute right-1 inset-y-0 flex items-center">
            <Fold open={open} name="les sessions du salon" onToggle={() => p.folds.toggle(room.id)} />
          </span>
        )}
      </div>
      {open && <SessionList list={asked} rows={p.rows} depth="room" />}
    </>
  );
}

/** Un dossier : un clic le déplie sur son salon et ses sessions ; au survol, ses actions. */
function FolderRow({ proj, p, collapsed, dot, onExpand }: { proj: Project; p: Props; collapsed: boolean; dot: string; onExpand: () => void }) {
  const [menu, setMenu] = useState<"new" | "more" | null>(null);
  const list = p.sessions[proj.id] ?? [];
  const room = p.rooms[proj.id];
  const everything = room ? [...list, room] : list;
  const asked = room ? list.filter((s) => s.asked_in === room.id) : [];
  const open = !collapsed && p.folds.isOpen(proj.id);
  // Replié, il tient la place de la session affichée.
  const current = !open && everything.some((s) => s.id === p.rows.shown);

  const row = useRef<HTMLDivElement>(null);
  useDismiss(menu !== null, row, () => setMenu(null));

  const pick = (isolated: boolean, lead?: Lead) => {
    setMenu(null);
    p.onNewSession(proj.id, isolated, lead);
  };
  const newSession = () =>
    proj.is_git || p.leads.length > 0 ? setMenu(menu === "new" ? null : "new") : p.onNewSession(proj.id, false);

  return (
    <div role="group" aria-label={proj.name} className="flex flex-col">
      <div ref={row} className="group relative">
        <button
          className="nav relative group-hover:pr-16 group-has-[:focus-visible]:pr-16 group-has-[[aria-haspopup][aria-expanded=true]]:pr-16"
          aria-current={current ? "page" : undefined}
          aria-expanded={open}
          title={proj.path}
          onClick={() => {
            setMenu(null);
            if (collapsed) {
              onExpand();
              p.folds.unfold(proj.id);
            } else p.folds.toggle(proj.id);
          }}
        >
          {collapsed ? <Folder className="text-faint" /> : <span className={`size-2 mx-1 shrink-0 rounded-sm ${dot}`} aria-hidden="true" />}
          {!collapsed && (
            <span className="flex-1 min-w-0 flex items-center gap-1">
              <span className="truncate">{proj.name}</span>
              <Chevron open={open} className="shrink-0 text-faint" />
            </span>
          )}
          {collapsed && <Activity list={everything} rows={p.rows} className={UNDER} />}
          {/* Déplié, chaque session dit elle-même ce qui s'y passe. */}
          {!collapsed && !open && (
            <span className="flex items-center gap-2 font-mono text-xs text-faint font-normal group-hover:hidden group-has-[:focus-visible]:hidden group-has-[[aria-haspopup][aria-expanded=true]]:hidden">
              <Activity list={everything} rows={p.rows} />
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
      {open && (
        <>
          <RoomRows proj={proj} asked={asked} p={p} />
          <SessionList list={list.filter((s) => !asked.includes(s))} rows={p.rows} depth="folder" />
        </>
      )}
    </div>
  );
}

/** Les sessions sans dossier, chacune dans celui que Willy lui a créé : un clic les déplie, ou en commence une s'il n'y en a pas. */
function LooseRow({ p, collapsed, onExpand }: { p: Props; collapsed: boolean; onExpand: () => void }) {
  const list = p.loose;
  const open = !collapsed && p.folds.isOpen(LOOSE_FOLD);
  // Replié, il tient la place de la session affichée.
  const current = !open && list.some((s) => s.id === p.rows.shown);
  const label = "Nouvelle session sans dossier";
  return (
    <div role="group" aria-label="Sans dossier" className="flex flex-col">
      <div className="group relative">
        <button
          className="nav relative group-hover:pr-10 group-has-[:focus-visible]:pr-10"
          aria-current={current ? "page" : undefined}
          aria-expanded={list.length > 0 ? open : undefined}
          title={list.length > 0 ? "Sessions sans dossier : Willy en crée un pour chacune, dans ~/Willy/Sessions" : `${label} : Willy lui crée un dossier dans ~/Willy/Sessions`}
          onClick={() => {
            if (list.length === 0) return p.onNewLoose();
            if (collapsed) {
              onExpand();
              p.folds.unfold(LOOSE_FOLD);
            } else p.folds.toggle(LOOSE_FOLD);
          }}
        >
          {collapsed ? <Note className="text-faint" /> : <span className={`size-2 mx-1 shrink-0 rounded-sm ${LOOSE_DOT}`} aria-hidden="true" />}
          {!collapsed && (
            <span className="flex-1 min-w-0 flex items-center gap-1">
              <span className="truncate">Sans dossier</span>
              {list.length > 0 && <Chevron open={open} className="shrink-0 text-faint" />}
            </span>
          )}
          {collapsed && <Activity list={list} rows={p.rows} className={UNDER} />}
          {!collapsed && !open && (
            <span className="flex items-center gap-2 font-mono text-xs text-faint font-normal group-hover:hidden group-has-[:focus-visible]:hidden">
              <Activity list={list} rows={p.rows} />
              {list.length > 0 && list.length}
            </span>
          )}
        </button>
        {!collapsed && (
          <div className="absolute right-1 inset-y-0 flex items-center opacity-0 group-hover:opacity-100 group-has-[:focus-visible]:opacity-100">
            <button title={label} aria-label={label} className="btn-icon" onClick={p.onNewLoose}>
              <Plus />
            </button>
          </div>
        )}
      </div>
      {open && <SessionList list={list} rows={p.rows} depth="folder" onKeep={p.onKeepLoose} />}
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

/** Barre latérale : la marque, le serveur, la navigation (accueil, Assistant, dossiers et leurs sessions, outils), les réglages et le modèle. */
export function Sidebar(p: Props) {
  const [collapsed, setCollapsedState] = useState(() => localStorage.getItem(COLLAPSED_KEY) === "1");
  const setCollapsed = (v: boolean) => {
    setCollapsedState(v);
    localStorage.setItem(COLLAPSED_KEY, v ? "1" : "0");
  };
  const chats = p.sessions[ASSISTANT_PROJECT] ?? [];
  const inAssistant = p.page === "sessions" && p.space === "assistant";
  const chatsOpen = !collapsed && p.folds.isOpen(ASSISTANT_PROJECT);
  // Le titre se change dans sa ligne : il faut qu'on la voie.
  const { renaming } = p.rows;
  useEffect(() => {
    const s = renaming && Object.values(p.sessions).flat().find((s) => s.id === renaming);
    if (!s) return;
    setCollapsed(false);
    p.folds.unfold(p.loose.some((x) => x.id === s.id) ? LOOSE_FOLD : s.project_id, ...(s.asked_in ? [s.asked_in] : []));
  }, [renaming]);
  const tool = p.page === "settings" && TOOLS.some((t) => t.tab === p.settingsTab) ? p.settingsTab : null;
  const label = (text: string) => !collapsed && <span className="flex-1 truncate">{text}</span>;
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
    <aside className={`${collapsed ? (isMac ? "w-lights" : "w-14") : "w-68"} shrink-0 h-full flex flex-col gap-1`}>
      {/* Zone de déplacement de la fenêtre ; sur macOS, les boutons de la fenêtre sont posés à gauche. */}
      <div
        data-tauri-drag-region
        className={`shrink-0 flex items-center gap-2 pb-3 ${collapsed ? `flex-col ${isMac ? "under-lights" : "pt-2"}` : `h-12 ${isMac ? "beside-lights" : "pl-2"}`}`}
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

      <nav aria-label="Navigation" className="mt-3 flex-1 min-h-0 flex flex-col gap-1 overflow-y-auto overflow-x-hidden *:shrink-0">
        <button className="nav" onClick={p.onNew} title={`${p.newLabel} (${MOD}N)`}>
          <Plus className="text-faint" />
          {label(p.newLabel)}
        </button>
        <button className="nav" aria-current={p.page === "home" ? "page" : undefined} onClick={p.onHome} title="Accueil">
          <Home className="text-faint" />
          {label("Accueil")}
        </button>
        {p.assistant && (
          <div className="flex flex-col">
            <div className="relative">
              <button
                className={`nav relative ${!collapsed && chats.length > 0 ? "pr-10" : ""}`}
                aria-current={inAssistant && !(chatsOpen && p.rows.shown) ? "page" : undefined}
                onClick={() => {
                  p.folds.unfold(ASSISTANT_PROJECT);
                  p.onAssistant();
                }}
                title="Assistant : un chat pour le quotidien, l'agent travaille dans sa machine"
              >
                <Bot className="text-faint" />
                {label("Assistant")}
                {!chatsOpen && <Activity list={chats} rows={p.rows} className={collapsed ? UNDER : ""} />}
              </button>
              {!collapsed && chats.length > 0 && (
                <span className="absolute right-1 inset-y-0 flex items-center">
                  <Fold open={chatsOpen} name="les conversations de l'Assistant" onToggle={() => p.folds.toggle(ASSISTANT_PROJECT)} />
                </span>
              )}
            </div>
            {chatsOpen && <SessionList list={chats} rows={p.rows} depth="folder" />}
          </div>
        )}

        {heading(
          "Dossiers",
          <button className="btn-icon btn-icon-sm rounded-md border border-line-strong bg-bg" onClick={p.onAddProject} aria-label="Ajouter un dossier" title="Ajouter un dossier">
            <Plus />
          </button>,
        )}
        <LooseRow p={p} collapsed={collapsed} onExpand={() => setCollapsed(false)} />
        {p.projects.map((proj, i) => (
          <FolderRow key={proj.id} proj={proj} p={p} collapsed={collapsed} dot={FOLDER_DOTS[i % FOLDER_DOTS.length]} onExpand={() => setCollapsed(false)} />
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

