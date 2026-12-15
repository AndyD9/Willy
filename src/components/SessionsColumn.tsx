import { useState, type ReactNode } from "react";
import { ASSISTANT_PROJECT, type AgentInfo, type Project, type Session, type Space } from "../api";
import { ago, agentChats, agentName, formatWork } from "../appHelpers";
import { AgentIcon } from "../speaker";
import { Branch, Chat, Clock, Terminal, Trash } from "./icons";

/** Filtre de la liste : tout, le dossier choisi, ou les sessions isolées sur leur branche. */
export type SessionFilter = "all" | "folder" | "branch";

interface Props {
  space: Space;
  projects: Project[];
  sessions: Record<string, Session[]>;
  /** Dossier du filtre « Ce dossier ». */
  folder: string | null;
  filter: SessionFilter;
  onFilter: (f: SessionFilter) => void;
  activeSession: string | null;
  running: Set<string>;
  waiting: Set<string>;
  /** Sessions qui ont fini un tour que tu n'as pas encore vu. */
  unread: Set<string>;
  agents: AgentInfo[];
  /** Conversations qui portent un objectif. */
  objectives: Set<string>;
  /** Modèle local, montré sous le titre des sessions qu'il mène. */
  model: string | undefined;
  /** Session dont le titre est en cours de modification. */
  renaming: string | null;
  onStartRename: (id: string) => void;
  /** Nouveau titre, ou null pour abandonner. */
  onRename: (s: Session, title: string | null) => void;
  onSelectSession: (s: Session) => void;
  onDeleteSession: (s: Session) => void;
  /** Sous la liste : le contexte de la session ouverte. */
  children?: ReactNode;
}

/** Couleur de tuile de chaque dossier, dans l'ordre de la barre latérale (le jaune reste à la session ouverte). */
export const FOLDER_TILES = ["", "tile-b", "tile-g"];

const FILTERS: { id: SessionFilter; label: string }[] = [
  { id: "all", label: "Toutes" },
  { id: "folder", label: "Ce dossier" },
  { id: "branch", label: "Avec branche" },
];

function RenameInput({ s, onRename }: { s: Session; onRename: Props["onRename"] }) {
  const [value, setValue] = useState(s.title);
  const done = (title: string | null) => onRename(s, title && title.trim() && title.trim() !== s.title ? title.trim() : null);
  return (
    <input
      autoFocus
      value={value}
      aria-label="Titre de la session"
      className="field h-7 px-2 flex-1 min-w-0"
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

/** Une session : son dossier et son âge, puis son titre, qui la mène, et son état. */
function SessionCard({ s, p, tile, folderName }: { s: Session; p: Props; tile: string; folderName: string | null }) {
  const active = s.id === p.activeSession;
  const isRunning = p.running.has(s.id);
  const isUnread = !active && p.unread.has(s.id);
  // Un CLI qui a fini d'écrire attend qu'on lui réponde : même marque qu'une demande d'accord.
  // Dans son terminal, un agent qui s'arrête attend une réponse ; dans le fil, il a fini.
  const inChat = agentChats(p.agents, s.agent);
  const isWaiting = p.waiting.has(s.id) || (isUnread && !!s.agent && !inChat);
  const engine = s.agent ? agentName(p.agents, s.agent) : (p.model ?? "Modèle local");
  const work = formatWork(s.work_ms);

  const icon = s.agent ? (
    inChat ? <AgentIcon agent={s.agent} tinted /> : <Terminal />
  ) : s.branch ? (
    <Branch />
  ) : p.objectives.has(s.id) ? (
    <Clock />
  ) : (
    <Chat />
  );
  const status = isWaiting ? (
    <span className="pill pill-y before:dot-pulse" title="Attend ta réponse">
      À toi
    </span>
  ) : isRunning ? (
    <span className="pill pill-g before:dot-pulse" title="En cours">
      En cours
    </span>
  ) : s.branch ? (
    <span className="pill pill-y" title={`Session isolée : branche ${s.branch}`}>
      Branche
    </span>
  ) : work ? (
    <span className="pill pill-g" title="Temps de travail de l'agent dans cette session (sans l'attente des autorisations)">
      {work}
    </span>
  ) : null;

  return (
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
      className={`group flex flex-col gap-3 p-3 rounded-xl border cursor-default ${
        active
          ? "bg-bg border-accent-edge shadow-[0_0_0_4px_var(--color-accent-soft)]"
          : "bg-panel border-line hover:border-line-strong"
      }`}
    >
      <div className="flex items-center justify-between gap-2 h-4 text-xs">
        <span className="font-mono text-muted truncate">{folderName ?? "Assistant"}</span>
        <span className="text-faint shrink-0 group-hover:hidden group-has-[:focus-visible]:hidden" title="Dernière activité">
          {ago(s.updated_at)}
        </span>
        <button
          title="Supprimer la session"
          aria-label={`Supprimer « ${s.title} »`}
          className="btn-icon btn-icon-sm -my-1 hidden group-hover:inline-flex group-has-[:focus-visible]:inline-flex hover:text-bad"
          onClick={(e) => {
            e.stopPropagation();
            p.onDeleteSession(s);
          }}
          onKeyDown={(e) => e.stopPropagation()}
        >
          <Trash />
        </button>
      </div>
      <div className="flex items-center gap-3">
        <span className={`tile rounded-sm ${active ? "tile-y" : tile}`}>{icon}</span>
        <span className="flex-1 min-w-0 flex flex-col">
          {p.renaming === s.id ? (
            <RenameInput s={s} onRename={p.onRename} />
          ) : (
            <span className={`text-sm truncate ${isUnread ? "font-semibold" : "font-medium"}`}>{s.title}</span>
          )}
          <span className="text-xs text-faint truncate">
            {s.supervisor && !s.supervision_off ? `Pilotée par ${s.supervisor}` : engine}
          </span>
        </span>
        {status}
      </div>
    </div>
  );
}

/** Colonne des sessions de la page Sessions (ou des conversations de l'Assistant), avec le contexte dessous. */
export function SessionsColumn(p: Props) {
  const chat = p.space === "assistant";
  const tileOf = new Map(p.projects.map((proj, i) => [proj.id, FOLDER_TILES[i % FOLDER_TILES.length]]));
  const nameOf = new Map(p.projects.map((proj) => [proj.id, proj.name]));
  const all = chat
    ? (p.sessions[ASSISTANT_PROJECT] ?? [])
    : p.projects.flatMap((proj) => p.sessions[proj.id] ?? []);
  const list = all
    .filter((s) => chat || p.filter === "all" || (p.filter === "folder" ? s.project_id === p.folder : !!s.branch))
    .sort((a, b) => b.updated_at - a.updated_at);
  const noun = chat ? "conversation" : "session";

  return (
    <section aria-label={chat ? "Conversations" : "Liste des sessions"} className="w-88 shrink-0 min-h-0 flex flex-col gap-3 overflow-y-auto">
      <div className="flex items-center justify-between">
        <h2 className="text-base font-semibold">{chat ? "Conversations" : "Sessions"}</h2>
        {list.length > 0 && (
          <span className="pill pill-y">
            {list.length} {list.length > 1 ? `${noun}s` : noun}
          </span>
        )}
      </div>
      {!chat && (
        <div role="tablist" aria-label="Filtrer les sessions" className="seg mb-1">
          {FILTERS.map((f) => (
            <button
              key={f.id}
              role="tab"
              aria-selected={p.filter === f.id}
              disabled={f.id === "folder" && !p.folder}
              className="seg-item disabled:opacity-50"
              title={f.id === "folder" && p.folder ? nameOf.get(p.folder) : undefined}
              onClick={() => p.onFilter(f.id)}
            >
              {p.filter === f.id && <span className="mark bg-accent" />}
              {f.label}
            </button>
          ))}
        </div>
      )}
      {list.length === 0 && (
        <div className="px-1 text-sm text-faint">
          {chat
            ? "Demande ce que tu veux à l'Assistant : écrire, organiser, chercher une idée. Tes conversations s'affichent ici."
            : p.projects.length === 0
              ? "Ajoute un dossier de travail (un dépôt de code, un dossier de documents…) pour commencer."
              : "Aucune session ici pour l'instant."}
        </div>
      )}
      {list.map((s) => (
        <SessionCard key={s.id} s={s} p={p} tile={tileOf.get(s.project_id) ?? ""} folderName={nameOf.get(s.project_id) ?? null} />
      ))}
      {p.children}
    </section>
  );
}
