import { Fragment, useEffect, useState, type ReactNode } from "react";
import type { AgentInfo, Project, Session } from "../api";
import { agentChats, agentName, formatWork } from "../appHelpers";
import { Branch, Chat, Chevron, Clock, Eye, Folder, Gear, More, Plus, Refresh, Spinner, Terminal, Trash } from "./icons";
import { AgentIcon } from "../speaker";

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

/** Masqué au survol ou au focus de la ligne, quand ses boutons apparaissent à la place. */
const HIDE_ON_HOVER = "group-hover:hidden group-focus-visible:hidden group-has-[:focus-visible]:hidden";

function ago(ms: number) {
  const s = (Date.now() - ms) / 1000;
  if (s < 60) return "à l'instant";
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} j`;
}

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
    <aside className="w-56 shrink-0 h-full flex flex-col bg-panel border-r border-line">
      {/* Zone de déplacement de la fenêtre (barre de titre masquée sur macOS) */}
      <div data-tauri-drag-region className="h-11 shrink-0 flex items-end px-3 pb-1">
        <span data-tauri-drag-region className="ml-auto text-xs font-semibold tracking-wide text-muted">
          Willy
        </span>
      </div>

      <div className="px-3 pt-2">
        <button onClick={p.onAddProject} className="btn w-full justify-start bg-raised text-fg">
          <Plus />
          Ajouter un dossier
        </button>
      </div>

      <div className="flex-1 overflow-y-auto px-3 py-2 space-y-1">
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
              <div className="group relative flex items-center gap-1 h-8 pl-2 pr-1 rounded hover:bg-raised">
                <button
                  className="flex-1 min-w-0 h-full flex items-center gap-2 text-left rounded"
                  aria-expanded={!isCollapsed}
                  onClick={() => setCollapsed({ ...collapsed, [proj.id]: !isCollapsed })}
                  title={proj.path}
                >
                  <Chevron open={!isCollapsed} className="text-faint" />
                  <Folder className="text-link" />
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
                      <div role="menu" className="absolute right-0 top-8 z-40 w-48 rounded-lg border border-line bg-raised shadow-2xl p-1">
                        <button
                          role="menuitem"
                          className="w-full flex items-center gap-2 h-8 px-3 rounded text-xs text-left hover:bg-hover"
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
                          className="w-full flex items-center gap-2 h-8 px-3 rounded text-xs text-left text-bad hover:bg-bad/10"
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
                      <div role="menu" className="absolute right-0 top-8 z-40 w-48 rounded-lg border border-line bg-raised shadow-2xl p-1">
                        <button
                          role="menuitem"
                          className="w-full text-left px-3 py-2 rounded hover:bg-hover"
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
                            className="w-full text-left px-3 py-2 rounded hover:bg-hover"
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
                            className="w-full flex items-center gap-2 h-8 px-3 rounded text-xs text-left hover:bg-hover"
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
                <div className="ml-4 pl-2 border-l border-line space-y-1 my-1">
                  {list.length === 0 && <div className="px-2 py-1 text-xs text-faint">Aucune session</div>}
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
                        <div className={`px-2 flex items-end text-xs text-faint ${i > 0 ? "h-8 pt-2" : "h-6"}`}>{label}</div>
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
                        className={`group flex items-center gap-2 pl-2 pr-1 h-7 rounded cursor-default ${
                          active ? "bg-hover text-fg" : "text-muted hover:bg-raised hover:text-fg"
                        }`}
                      >
                        {isWaiting ? (
                          <span className="w-4 flex justify-center" title="Attend ta réponse">
                            <span className="size-2 rounded-full bg-warn ring-4 ring-warn/20" />
                          </span>
                        ) : isRunning ? (
                          <span className="w-4 flex justify-center" title="En cours">
                            <span className="size-2 rounded-full bg-ok ring-4 ring-ok/20 dot-pulse" />
                          </span>
                        ) : isUnread ? (
                          <span className="w-4 flex justify-center" title="Terminé, pas encore vu">
                            <span className="size-2 rounded-full bg-accent" />
                          </span>
                        ) : s.agent ? (
                          <span title={`Menée par ${agentName(p.agents, s.agent)}${s.branch ? ` · branche ${s.branch}` : ""}`}>
                            {inChat ? (
                              <AgentIcon agent={s.agent} tinted />
                            ) : (
                              <Terminal className="text-link" />
                            )}
                          </span>
                        ) : s.branch ? (
                          <span title={`Session isolée : branche ${s.branch}`}>
                            <Branch className="text-link" />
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
                </div>
              )}
            </div>
          );
        })}
      </div>

      <div className="p-3 space-y-2">
        {p.notice}
        {p.version && (
          <button
            onClick={p.onOpenChangelog}
            title="Nouveautés de cette version"
            className="w-full h-6 px-2 flex items-center rounded font-mono text-xs text-faint hover:text-fg hover:bg-hover"
          >
            WillyAlpha-{p.version}
          </button>
        )}
        {p.server && (
          <div
            onClick={p.onOpenSettings}
            title="Serveur de modèles : ouvrir les réglages"
            className="dots w-full rounded-lg border border-line bg-panel p-3 space-y-1 text-left font-mono text-xs hover:border-faint cursor-default"
          >
            <div className="flex items-center gap-2 h-6">
              <span className={`size-2 rounded-full ${p.server.ok ? "bg-ok ring-4 ring-ok/20" : "bg-bad ring-4 ring-bad/20"}`} />
              <span className="truncate">{p.server.name}</span>
              <span className="ml-auto text-faint">{p.server.ok ? "connecté" : "injoignable"}</span>
            </div>
            {p.server.ok ? (
              <>
                <div className="flex items-center h-5 text-muted">
                  Contexte<span className="ml-auto text-faint">{formatK(p.server.contextWindow)}</span>
                </div>
                <div className="flex items-center h-5 text-muted">
                  Slots<span className="ml-auto text-faint">{p.server.slots}</span>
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
        <button onClick={p.onOpenSettings} className="btn btn-ghost w-full justify-start px-2">
          <Gear />
          Réglages
        </button>
      </div>
    </aside>
  );
}
