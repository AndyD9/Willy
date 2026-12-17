import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { ASSISTANT_PROJECT, type Project, type Session, type Space } from "../api";
import type { Lead, LeadChoice } from "../bots";
import type { ServerStatus } from "../hooks/useServer";
import { BotFace } from "../speaker";
import { APP_NAME } from "../appId";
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
  sessions: Record<string, Session[]>;
  /** Sessions qui attendent l'utilisateur (accord, réponse, tour pas encore vu). */
  attention: Set<string>;
  /** Qui peut mener une nouvelle session, à part le bot du modèle local. */
  leads: LeadChoice[];
  onHome: () => void;
  onSessions: () => void;
  onAssistant: () => void;
  onFolder: (projectId: string) => void;
  onAddProject: () => void;
  onRemoveProject: (p: Project) => void;
  onRevealProject: (p: Project) => void;
  /** `lead` : qui la mène, au lieu du bot du modèle local. */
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

/** Carte de la barre latérale (serveur) : tuile arrondie à 8 à 8 px du bord, d'où 16. */
const CARD = "flex items-center gap-3 w-full p-2 rounded-xl frame frame-edge bg-bg text-left hover:frame-line-strong";

/** Écart entre la barre et son menu, et entre le menu et le bas de la fenêtre. */
const MENU_GAP = 8;

/**
 * Menu ouvert à droite de la ligne qui le contient. Placé par rapport à la fenêtre : la barre, qui
 * défile, couperait ce qui en dépasse. Trop bas, il remonte pour rester entier.
 */
function SideMenu({ className, onClose, children }: { className: string; onClose: () => void; children: ReactNode }) {
  const menu = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = menu.current!;
    const row = el.parentElement!.getBoundingClientRect();
    el.style.left = `${row.right + MENU_GAP}px`;
    el.style.top = `${Math.max(MENU_GAP, Math.min(row.top, window.innerHeight - el.offsetHeight - MENU_GAP))}px`;
  });
  return (
    <>
      <div className="fixed inset-0 z-30" onClick={onClose} />
      <div ref={menu} role="menu" className={`fixed z-40 menu p-1 ${className}`}>
        {children}
      </div>
    </>
  );
}

/** Menu « Nouvelle session » d'un dossier : dans le dossier, isolée, ou avec un autre bot. */
function NewSessionMenu({ proj, leads, onPick, onClose }: { proj: Project; leads: LeadChoice[]; onPick: (isolated: boolean, lead?: Lead) => void; onClose: () => void }) {
  const item = "w-full text-left px-3 py-2 rounded-sm hover:bg-hover";
  return (
    <SideMenu className="w-64" onClose={onClose}>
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
          title={`${l.name} ${l.face ? "répond dans le fil" : "travaille dans son terminal"}${proj.is_git ? ", sur une copie isolée" : ""}, avec ton abonnement`}
          onClick={() => onPick(proj.is_git, l.lead)}
        >
          {l.face ? <BotFace face={l.face} tinted /> : <Terminal />} Avec {l.name}
        </button>
      ))}
    </SideMenu>
  );
}

/** Un dossier de la section Dossiers : il filtre la liste des sessions ; au survol, ses actions. */
function FolderRow({ proj, p, collapsed, dot }: { proj: Project; p: Props; collapsed: boolean; dot: string }) {
  const [menu, setMenu] = useState<"new" | "more" | null>(null);
  const list = p.sessions[proj.id] ?? [];
  const waiting = list.some((s) => p.attention.has(s.id));
  const current = p.page === "sessions" && p.space === "code" && p.folder === proj.id;

  // Échap ferme le menu ouvert.
  useEffect(() => {
    if (!menu) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      setMenu(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [menu]);

  const pick = (isolated: boolean, lead?: Lead) => {
    setMenu(null);
    p.onNewSession(proj.id, isolated, lead);
  };
  const newSession = () =>
    proj.is_git || p.leads.length > 0 ? setMenu(menu === "new" ? null : "new") : p.onNewSession(proj.id, false);

  return (
    <div className="group relative">
      <button
        className="nav pr-16"
        aria-current={current ? "page" : undefined}
        title={proj.path}
        onClick={() => p.onFolder(proj.id)}
      >
        {collapsed ? <Folder className="text-faint" /> : <span className={`size-2 mx-1 shrink-0 rounded-sm ${dot}`} aria-hidden="true" />}
        {!collapsed && <span className="flex-1 truncate">{proj.name}</span>}
        {!collapsed && (
          <span className="flex items-center gap-2 font-mono text-xs text-faint font-normal group-hover:invisible group-has-[:focus-visible]:invisible">
            {waiting && <span className="mark bg-accent dot-pulse" title="Une session attend ta réponse" />}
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
      {menu === "new" && <NewSessionMenu proj={proj} leads={p.leads} onPick={pick} onClose={() => setMenu(null)} />}
      {menu === "more" && (
        <SideMenu className="w-56" onClose={() => setMenu(null)}>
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
  const codeCount = p.projects.reduce((n, proj) => n + (p.sessions[proj.id]?.length ?? 0), 0);
  const chatCount = p.sessions[ASSISTANT_PROJECT]?.length ?? 0;
  const inSessions = p.page === "sessions";
  const tool = p.page === "settings" && TOOLS.some((t) => t.tab === p.settingsTab) ? p.settingsTab : null;
  const label = (text: string) => !collapsed && <span className="flex-1 truncate">{text}</span>;
  const count = (n: number) => !collapsed && n > 0 && <span className="font-mono text-xs text-faint font-normal">{n}</span>;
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
          className="nav"
          aria-current={inSessions && p.space === "code" && !p.folder ? "page" : undefined}
          onClick={p.onSessions}
          title="Sessions : l'agent travaille dans tes dossiers"
        >
          <Chat className="text-faint" />
          {label("Sessions")}
          {count(codeCount)}
        </button>
        {p.assistant && (
          <button
            className="nav"
            aria-current={inSessions && p.space === "assistant" ? "page" : undefined}
            onClick={p.onAssistant}
            title="Assistant : un chat pour le quotidien, l'agent travaille dans sa machine"
          >
            <Bot className="text-faint" />
            {label("Assistant")}
            {count(chatCount)}
          </button>
        )}

        {heading(
          "Dossiers",
          <button className="btn-icon btn-icon-sm rounded-md border border-line-strong bg-bg" onClick={p.onAddProject} aria-label="Ajouter un dossier" title="Ajouter un dossier">
            <Plus />
          </button>,
        )}
        {p.projects.map((proj, i) => (
          <FolderRow key={proj.id} proj={proj} p={p} collapsed={collapsed} dot={FOLDER_DOTS[i % FOLDER_DOTS.length]} />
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
            <span className="flex items-center justify-center size-8 shrink-0 rounded-full border border-edge bg-bg text-faint">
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

