import { Fragment, useEffect, useState, type ReactNode } from "react";
import { ASSISTANT_PROJECT, type AgentInfo, type Project, type Session, type Space } from "../api";
import { ago, agentChats, agentName, formatWork } from "../appHelpers";
import { APP_NAME } from "../appId";
import { Branch, Chat, Chevron, Clock, Code, Eye, Folder, Gear, More, Plus, Refresh, Search, Spinner, Terminal, Trash } from "./icons";
import { AgentIcon } from "../speaker";
import { Kbd, MOD } from "./Kbd";

/** État du serveur de modèles, affiché en bas de la barre latérale. */
export interface ServerStatus {
  ok: boolean;
  name: string;
  contextWindow: number;
  slots: number;
  /** Vérification en cours. */
  checking: boolean;
}

interface Props {
  /** Partie affichée : les conversations de l'Assistant, ou les projets de Code. */
  space: Space;
  /** L'Assistant est possible ici : sans lui, pas de bascule, Willy n'a que Code. */
  assistant: boolean;
  onSpace: (space: Space) => void;
  /** Nouvelle conversation de l'Assistant. */
  onNewChat: () => void;
  /** Nouvel objectif de l'Assistant. */
  onNewObjective: () => void;
  /** Conversations qui portent un objectif. */
  objectives: Set<string>;
  projects: Project[];
  sessions: Record<string, Session[]>;
  activeSession: string | null;
  running: Set<string>;
  waiting: Set<string>;
  /** Sessions qui ont fini un tour que tu n'as pas encore vu. */
  unread: Set<string>;
  /** Agents CLI des réglages ; ceux qui sont installés sont proposés pour une nouvelle session. */
  agents: AgentInfo[];
  onAddProject: () => void;
  onRemoveProject: (p: Project) => void;
  /** `agent` : la session est menée par cet agent CLI au lieu du modèle local. */
  onNewSession: (projectId: string, isolated: boolean, agent?: string) => void;
  onSelectSession: (s: Session) => void;
  onDeleteSession: (s: Session) => void;
  /** Session dont le titre est en cours de modification. */
  renaming: string | null;
  onStartRename: (id: string) => void;
  /** Nouveau titre, ou null pour abandonner. */
  onRename: (s: Session, title: string | null) => void;
  onRevealProject: (p: Project) => void;
  onOpenSettings: () => void;
  /** La page des réglages est affichée. */
  settingsOpen?: boolean;
  /** Ouvre la palette de recherche. */
  onSearch: () => void;
  onRetryServer: () => void;
  server: ServerStatus | null;
  /** Encart au-dessus de l'état du serveur (mise à jour disponible…). */
  notice?: ReactNode;
  /** Version de Willy (vide tant qu'elle n'est pas lue). */
  version?: string;
  onOpenChangelog: () => void;
}

function formatK(n: number) {
  return n >= 1000 ? `${Math.round(n / 1000)}k` : String(n);
}

/** Ligne d'action pleine largeur, en tête et en pied de la barre latérale. */
const ROW = "shrink-0 w-full h-10 flex items-center gap-2 px-3 border-b border-line text-xs text-muted text-left hover:bg-hover hover:text-fg";

/** Masqué au survol ou au focus de la ligne, quand ses boutons apparaissent à la place. */
const HIDE_ON_HOVER = "group-hover:hidden group-focus-visible:hidden group-has-[:focus-visible]:hidden";

/** Tranche de date d'une session, pour les intertitres de la liste. */
function period(ms: number) {
  const day = new Date();
  day.setHours(0, 0, 0, 0);
  const today = day.getTime();
  if (ms >= today) return "Aujourd'hui";
  if (ms >= today - 86400e3) return "Hier";
  if (ms >= today - 7 * 86400e3) return "7 derniers jours";
  if (ms >= today - 30 * 86400e3) return "30 derniers jours";
  return "Plus ancien";
}

function RenameInput({ s, onRename }: { s: Session; onRename: Props["onRename"] }) {
  const [value, setValue] = useState(s.title);
  const done = (title: string | null) => onRename(s, title && title.trim() && title.trim() !== s.title ? title.trim() : null);
  return (
    <input
      autoFocus
      value={value}
      aria-label="Titre de la session"
      className="field h-6 px-2 flex-1 min-w-0"
      onFocus={(e) => e.currentTarget.select()}
      onChange={(e) => setValue(e.target.value)}
      onClick={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") done(value);
        if (e.key === "Escape") {
          e.preventDefault();
          done(null);
        }
      }}
      onBlur={() => done(value)}
    />
  );
}

/** Bascule entre l'Assistant et Code, dans la barre de titre. */
function SpaceSwitch({ space, onSpace }: { space: Space; onSpace: (space: Space) => void }) {
  const item = (value: Space, label: string, hint: string, icon: ReactNode) => (
    <button
      title={hint}
      aria-label={label}
      aria-pressed={space === value}
      onClick={() => onSpace(value)}
      className={`h-6 w-8 flex items-center justify-center ${
        space === value ? "bg-raised text-fg" : "text-faint hover:bg-hover hover:text-fg"
      }`}
    >
      {icon}
    </button>
  );
  // Après les boutons de la fenêtre de macOS, posés par-dessus la barre.
  return (
    <div className="ml-16 mr-auto flex border border-line divide-x divide-line">
      {item("assistant", "Assistant", "Assistant : un chat pour le quotidien, l'agent travaille dans sa machine", <Chat />)}
      {item("code", "Code", "Code : l'agent travaille dans tes dossiers", <Code />)}
    </div>
  );
}

/** Conversations de l'Assistant, les plus récentes d'abord. */
function AssistantList({ p }: { p: Props }) {
  const list = [...(p.sessions[ASSISTANT_PROJECT] ?? [])].sort((a, b) => b.updated_at - a.updated_at);
  if (list.length === 0)
    return (
      <div className="px-3 py-2 text-xs text-faint leading-5">
        Demande ce que tu veux à l'Assistant : écrire, organiser, chercher une idée. Tes conversations s'affichent ici.
      </div>
    );
  return <SessionList list={list} p={p} />;
}

/** Sessions d'un projet ou conversations de l'Assistant, avec un intertitre quand la date change. */
function SessionList({ list, p }: { list: Session[]; p: Props }) {
  return (
    <>
      {list.map((s, i) => {
        const active = s.id === p.activeSession;
        // Intertitre de date quand la tranche change (seulement s'il y en a plusieurs).
        const label = period(s.updated_at);
        const showLabel =
          list.some((x) => period(x.updated_at) !== label) &&
          (i === 0 || period(list[i - 1].updated_at) !== label);
        const isRunning = p.running.has(s.id);
        const isUnread = !active && p.unread.has(s.id);
        // Un CLI qui a fini d'écrire attend qu'on lui réponde : même marque qu'une demande d'accord.
        // Dans son terminal, un agent qui s'arrête attend une réponse ; dans le fil, il a fini.
        const inChat = agentChats(p.agents, s.agent);
        const isWaiting = p.waiting.has(s.id) || (isUnread && !!s.agent && !inChat);
        return (
          <Fragment key={s.id}>
          {showLabel && (
            <div className="label h-8 flex items-end pb-1 pl-9 pr-3">{label}</div>
          )}
          <div
            role="button"
            tabIndex={0}
            aria-current={active ? "page" : undefined}
            onClick={() => p.onSelectSession(s)}
            onDoubleClick={() => p.onStartRename(s.id)}
            title="Double-clic pour renommer"
            onKeyDown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                p.onSelectSession(s);
              }
            }}
            className={`group flex items-center gap-2 pl-2 pr-2 h-8 border-l-4 cursor-default ${
              active ? "border-fg bg-raised text-fg" : "border-transparent text-muted hover:bg-hover hover:text-fg"
            }`}
          >
            {isWaiting ? (
              <span className="w-4 flex justify-center" title="Attend ta réponse">
                <span className="mark bg-fg dot-pulse" />
              </span>
            ) : isRunning ? (
              <span className="w-4 flex justify-center" title="En cours">
                <span className="mark bg-ok dot-pulse" />
              </span>
            ) : isUnread ? (
              <span className="w-4 flex justify-center" title="Terminé, pas encore vu">
                <span className="mark bg-fg" />
              </span>
            ) : s.agent ? (
              <span title={`Menée par ${agentName(p.agents, s.agent)}${s.branch ? ` · branche ${s.branch}` : ""}`}>
                {inChat ? (
                  <AgentIcon agent={s.agent} tinted />
                ) : (
                  <Terminal className="text-muted" />
                )}
              </span>
            ) : s.branch ? (
              <span title={`Session isolée : branche ${s.branch}`}>
                <Branch className="text-muted" />
              </span>
            ) : p.objectives.has(s.id) ? (
              <span title="Objectif : il y travaille seul, à ses heures">
                <Clock className="text-muted" />
              </span>
            ) : (
              <Chat className="text-faint" />
            )}
            {p.renaming === s.id ? (
              <RenameInput s={s} onRename={p.onRename} />
            ) : (
              <span className={`flex-1 truncate text-xs ${isUnread ? "text-fg font-medium" : ""}`}>
                {s.title}
              </span>
            )}
            {s.supervisor && !s.supervision_off && p.renaming !== s.id && (
              <span
                className="shrink-0 max-w-20 truncate text-xs text-link group-hover:hidden"
                title={`Pilotée par ${s.supervisor}`}
              >
                {s.supervisor}
              </span>
            )}
            {formatWork(s.work_ms) && (
              <span
                className={`flex items-center gap-1 text-xs text-faint font-mono ${HIDE_ON_HOVER}`}
                title="Temps de travail de l'agent dans cette session (sans l'attente des autorisations)"
              >
                <Clock className="w-3 h-3" />
                {formatWork(s.work_ms)}
              </span>
            )}
            <span
              className={`pr-1 text-xs text-faint font-mono ${HIDE_ON_HOVER}`}
              title="Dernière activité"
            >
              {ago(s.updated_at)}
            </span>
            <button
              title="Supprimer la session"
              aria-label={`Supprimer « ${s.title} »`}
              className="btn-icon btn-icon-sm hidden group-hover:inline-flex group-focus-visible:inline-flex group-has-[:focus-visible]:inline-flex text-faint hover:text-bad"
              onClick={(e) => {
                e.stopPropagation();
                p.onDeleteSession(s);
              }}
              onKeyDown={(e) => e.stopPropagation()}
            >
              <Trash />
            </button>
          </div>
          </Fragment>
        );
      })}
    </>
  );
}

export function Sidebar(p: Props) {
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const [menu, setMenu] = useState<string | null>(null);
  const [projMenu, setProjMenu] = useState<string | null>(null);
  const installed = p.agents.filter((a) => a.found);

  // Échap ferme les menus ouverts.
  const menuOpen = menu != null || projMenu != null;
  useEffect(() => {
    if (!menuOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      setMenu(null);
      setProjMenu(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [menuOpen]);

  return (
    <aside className="w-64 shrink-0 h-full flex flex-col bg-panel border-r border-line">
      {/* Zone de déplacement de la fenêtre (barre de titre masquée sur macOS) */}
      <div data-tauri-drag-region className="h-10 shrink-0 flex items-center justify-end gap-2 px-3 border-b border-line">
        {p.assistant && <SpaceSwitch space={p.space} onSpace={p.onSpace} />}
        <span data-tauri-drag-region className="size-4 bg-fg text-bg font-mono text-xs leading-4 font-semibold text-center" aria-hidden="true">
          W
        </span>
        <span data-tauri-drag-region className="label text-fg">
          {APP_NAME}
        </span>
      </div>

      <button onClick={p.onSearch} className={ROW}>
        <Search />
        Chercher
        <span className="ml-auto">
          <Kbd>{MOD}K</Kbd>
        </span>
      </button>
      {p.space === "assistant" ? (
        <>
          <button onClick={p.onNewChat} className={ROW}>
            <Plus />
            Nouvelle conversation
            <span className="ml-auto">
              <Kbd>{MOD}N</Kbd>
            </span>
          </button>
          <button onClick={p.onNewObjective} className={ROW}>
            <Clock />
            Nouvel objectif
          </button>
          <div className="flex-1 overflow-y-auto py-2">
            <AssistantList p={p} />
          </div>
        </>
      ) : (
      <>
      <button onClick={p.onAddProject} className={ROW}>
        <Plus />
        Ajouter un dossier
      </button>

      <div className="flex-1 overflow-y-auto py-2">
        {p.projects.length === 0 && (
          <div className="px-3 py-2 text-xs text-faint leading-5">
            Ajoute un dossier de travail (un dépôt de code, un dossier de documents…) pour commencer.
          </div>
        )}
        {p.projects.map((proj) => {
          const isCollapsed = collapsed[proj.id];
          // Plus récentes d'abord : les intertitres de date en dépendent.
          const list = [...(p.sessions[proj.id] ?? [])].sort((a, b) => b.updated_at - a.updated_at);
          return (
            <div key={proj.id}>
              <div className="group relative flex items-center gap-1 h-8 pl-3 pr-2 hover:bg-hover">
                <button
                  className="flex-1 min-w-0 h-full flex items-center gap-2 text-left"
                  aria-expanded={!isCollapsed}
                  onClick={() => setCollapsed({ ...collapsed, [proj.id]: !isCollapsed })}
                  title={proj.path}
                >
                  <Chevron open={!isCollapsed} className="text-faint" />
                  <Folder className="text-muted" />
                  <span className="text-xs font-medium truncate">{proj.name}</span>
                </button>
                <div>
                  <button
                    title="Plus d'actions"
                    aria-label={`Actions pour ${proj.name}`}
                    aria-haspopup="menu"
                    aria-expanded={projMenu === proj.id}
                    className={`btn-icon btn-icon-sm text-faint ${
                      projMenu === proj.id ? "opacity-100" : "opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
                    }`}
                    onClick={() => setProjMenu(projMenu === proj.id ? null : proj.id)}
                  >
                    <More />
                  </button>
                  {projMenu === proj.id && (
                    <>
                      <div className="fixed inset-0 z-30" onClick={() => setProjMenu(null)} />
                      <div role="menu" className="absolute right-0 top-8 z-40 w-48 menu p-1">
                        <button
                          role="menuitem"
                          className="w-full flex items-center gap-2 h-8 px-3 text-xs text-left hover:bg-hover"
                          onClick={() => {
                            setProjMenu(null);
                            p.onRevealProject(proj);
                          }}
                        >
                          <Eye /> Afficher dans le Finder
                        </button>
                        <div className="my-1 border-t border-line" />
                        <button
                          role="menuitem"
                          className="w-full flex items-center gap-2 h-8 px-3 text-xs text-left text-bad hover:bg-bad/10"
                          onClick={() => {
                            setProjMenu(null);
                            p.onRemoveProject(proj);
                          }}
                        >
                          <Trash /> Retirer de Willy…
                        </button>
                      </div>
                    </>
                  )}
                </div>
                <div>
                  <button
                    title="Nouvelle session"
                    aria-label={`Nouvelle session dans ${proj.name}`}
                    aria-haspopup={proj.is_git || installed.length > 0 ? "menu" : undefined}
                    aria-expanded={proj.is_git || installed.length > 0 ? menu === proj.id : undefined}
                    className="btn-icon btn-icon-sm"
                    onClick={() =>
                      proj.is_git || installed.length > 0
                        ? setMenu(menu === proj.id ? null : proj.id)
                        : p.onNewSession(proj.id, false)
                    }
                  >
                    <Plus />
                  </button>
                  {menu === proj.id && (
                    <>
                      <div className="fixed inset-0 z-30" onClick={() => setMenu(null)} />
                      <div role="menu" className="absolute right-0 top-8 z-40 w-48 menu p-1">
                        <button
                          role="menuitem"
                          className="w-full text-left px-3 py-2 hover:bg-hover"
                          onClick={() => {
                            setMenu(null);
                            p.onNewSession(proj.id, false);
                          }}
                        >
                          <div className="flex items-center gap-2 text-xs">
                            <Chat /> Dans le dossier
                          </div>
                          <div className="text-xs text-faint mt-1 pl-6">Travaille directement sur ta copie.</div>
                        </button>
                        {proj.is_git && (
                          <button
                            role="menuitem"
                            className="w-full text-left px-3 py-2 hover:bg-hover"
                            onClick={() => {
                              setMenu(null);
                              p.onNewSession(proj.id, true);
                            }}
                          >
                            <div className="flex items-center gap-2 text-xs">
                              <Branch /> Isolée (worktree git)
                            </div>
                            <div className="text-xs text-faint mt-1 pl-6">
                              Copie séparée sur sa propre branche, sans toucher à ton dossier.
                            </div>
                          </button>
                        )}
                        {installed.length > 0 && <div className="my-1 border-t border-line" />}
                        {installed.map((a) => (
                          <button
                            key={a.id}
                            role="menuitem"
                            className="w-full flex items-center gap-2 h-8 px-3 text-xs text-left hover:bg-hover"
                            title={
                              proj.is_git
                                ? `${a.name} ${a.chat ? "répond dans le fil" : "travaille dans son terminal"}, sur une copie isolée, avec ton abonnement`
                                : `${a.name} ${a.chat ? "répond dans le fil" : "travaille dans son terminal"}, avec ton abonnement`
                            }
                            onClick={() => {
                              setMenu(null);
                              p.onNewSession(proj.id, proj.is_git, a.id);
                            }}
                          >
                            <Terminal /> Avec {a.name}
                          </button>
                        ))}
                      </div>
                    </>
                  )}
                </div>
              </div>
              {!isCollapsed && (
                <div className="mb-2">
                  {list.length === 0 && <div className="h-8 flex items-center pl-9 text-xs text-faint">Aucune session</div>}
                  <SessionList list={list} p={p} />
                </div>
              )}
            </div>
          );
        })}
      </div>
      </>
      )}

      <div className="shrink-0 border-t border-line">
        {p.notice}
        {p.server && (
          <div
            onClick={p.onOpenSettings}
            title="Serveur de modèles : ouvrir les réglages"
            className="p-3 border-b border-line font-mono text-xs hover:bg-hover cursor-default"
          >
            <div className="flex items-center gap-2 h-6">
              <span className={`mark ${p.server.ok ? "bg-ok" : "bg-bad"}`} />
              <span className="truncate">{p.server.name}</span>
              <span className="ml-auto text-faint">{p.server.ok ? "connecté" : "injoignable"}</span>
            </div>
            {p.server.ok ? (
              <>
                <div className="flex items-center h-5 text-faint">
                  Contexte<span className="ml-auto text-muted">{formatK(p.server.contextWindow)}</span>
                </div>
                <div className="flex items-center h-5 text-faint">
                  Slots<span className="ml-auto text-muted">{p.server.slots}</span>
                </div>
              </>
            ) : (
              <div className="flex items-center gap-2 text-faint" title="Willy réessaie toutes les 15 s">
                <span className="truncate">Essai auto</span>
                <button
                  disabled={p.server.checking}
                  title="Réessayer maintenant"
                  className="btn btn-sm ml-auto shrink-0 font-sans"
                  onClick={(e) => {
                    e.stopPropagation();
                    p.onRetryServer();
                  }}
                >
                  {p.server.checking ? <Spinner className="w-3 h-3" /> : <Refresh className="w-3 h-3" />}
                  Réessayer
                </button>
              </div>
            )}
          </div>
        )}
        <div className="h-10 flex items-stretch text-xs text-muted">
          <button
            onClick={p.onOpenSettings}
            aria-current={p.settingsOpen ? "page" : undefined}
            className={`flex-1 flex items-center gap-2 px-3 text-left hover:bg-hover hover:text-fg ${p.settingsOpen ? "bg-raised text-fg" : ""}`}
          >
            <Gear />
            Réglages
            <span className="ml-auto">
              <Kbd>{MOD},</Kbd>
            </span>
          </button>
          {p.version && (
            <button
              onClick={p.onOpenChangelog}
              title="Nouveautés de cette version"
              className="flex items-center px-3 border-l border-line font-mono text-faint hover:bg-hover hover:text-fg"
            >
              v{p.version}
            </button>
          )}
        </div>
      </div>
    </aside>
  );
}
