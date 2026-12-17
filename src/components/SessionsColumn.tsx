import { useState } from "react";
import { ASSISTANT_PROJECT, type AgentInfo, type Bot, type Project, type Session, type Space } from "../api";
import { clockOrAgo, dayGroup, formatWork } from "../appHelpers";
import { botOf, leadName } from "../bots";
import { BotFace } from "../speaker";
import { Branch, Clock, Plus, Terminal, Trash } from "./icons";

/** Filtre de la liste : tout, ou le dossier choisi dans la barre latérale. */
export type SessionFilter = "all" | "folder";

interface Props {
  space: Space;
  projects: Project[];
  sessions: Record<string, Session[]>;
  /** Dossier du filtre « folder ». */
  folder: string | null;
  filter: SessionFilter;
  /** « Nouvelle session » ou « Nouvelle conversation ». */
  newLabel: string;
  onNew: () => void;
  activeSession: string | null;
  running: Set<string>;
  waiting: Set<string>;
  /** Sessions qui ont fini un tour que tu n'as pas encore vu. */
  unread: Set<string>;
  bots: Bot[];
  /** Id du bot par défaut : on ne nomme que les autres. */
  usual: string;
  agents: AgentInfo[];
  /** Conversations qui portent un objectif. */
  objectives: Set<string>;
  /** Session dont le titre est en cours de modification. */
  renaming: string | null;
  onStartRename: (id: string) => void;
  /** Nouveau titre, ou null pour abandonner. */
  onRename: (s: Session, title: string | null) => void;
  onSelectSession: (s: Session) => void;
  onDeleteSession: (s: Session) => void;
}

/** Couleur de tuile de chaque dossier, dans l'ordre de la barre latérale. */
export const FOLDER_TILES = ["tile-y", "tile-b", "tile-g"];
/** La même, en point (barre latérale, en-tête de session). */
export const FOLDER_DOTS = ["bg-accent", "bg-info", "bg-ok"];

function RenameInput({ s, onRename }: { s: Session; onRename: Props["onRename"] }) {
  const [value, setValue] = useState(s.title);
  const done = (title: string | null) => onRename(s, title && title.trim() && title.trim() !== s.title ? title.trim() : null);
  return (
    <input
      autoFocus
      value={value}
      aria-label="Titre de la session"
      className="field h-8 px-2 flex-1 min-w-0"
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

/** Une session : son titre, puis en mono son dossier et son état (ou l'heure). */
function SessionRow({ s, p, folderName }: { s: Session; p: Props; folderName: string | null }) {
  const active = s.id === p.activeSession;
  const isRunning = p.running.has(s.id);
  const isUnread = !active && p.unread.has(s.id);
  // Un CLI qui a fini d'écrire attend qu'on lui réponde : même marque qu'une demande d'accord.
  // Dans son terminal, un agent qui s'arrête attend une réponse ; dans le fil, il a fini.
  const isWaiting = p.waiting.has(s.id) || (isUnread && !!s.agent);
  // Dans l'Assistant, c'est Willy qui parle ; le bot par défaut, lui, va de soi.
  const lead = s.project_id === ASSISTANT_PROJECT ? "Willy" : leadName(s, p.bots, p.agents);
  const guest = s.lead && s.lead !== p.usual && s.project_id !== ASSISTANT_PROJECT ? botOf(p.bots, s.lead) : null;
  const state = isWaiting
    ? "attend ta réponse"
    : isRunning
      ? "en cours"
      : s.supervisor && !s.supervision_off
        ? `pilotée par ${s.supervisor}`
        : clockOrAgo(s.updated_at);
  const meta = [folderName, s.agent || guest ? lead : null, state].filter(Boolean).join(" · ");
  const work = formatWork(s.work_ms);

  return (
    <div
      role="button"
      tabIndex={0}
      aria-current={active ? "page" : undefined}
      onClick={() => p.onSelectSession(s)}
      onDoubleClick={() => p.onStartRename(s.id)}
      title={`${lead}${work ? ` · ${work} de travail` : ""} · double-clic pour renommer`}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          p.onSelectSession(s);
        }
      }}
      className={`group flex flex-col gap-1 px-3 py-2 rounded-md cursor-default ${active ? "bg-fg/7" : "hover:bg-fg/4"}`}
    >
      <div className="flex items-center gap-2 min-h-5">
        {guest ? (
          <BotFace face={guest} tinted />
        ) : s.agent ? (
          <Terminal className="text-faint shrink-0" />
        ) : s.branch ? (
          <Branch className="text-faint shrink-0" />
        ) : (
          p.objectives.has(s.id) && <Clock className="text-faint shrink-0" />
        )}
        {p.renaming === s.id ? (
          <RenameInput s={s} onRename={p.onRename} />
        ) : (
          <span className={`flex-1 min-w-0 text-sm truncate ${active || isUnread ? "font-semibold" : "font-medium"}`}>{s.title}</span>
        )}
        {isWaiting && <span className="shrink-0 h-5 px-2 rounded-full bg-accent-soft text-accent-ink text-xs font-medium leading-5">À toi</span>}
        <button
          title="Supprimer la session"
          aria-label={`Supprimer « ${s.title} »`}
          className="btn-icon btn-icon-sm -my-1 -mr-1 hidden group-hover:inline-flex group-has-[:focus-visible]:inline-flex hover:text-bad"
          onClick={(e) => {
            e.stopPropagation();
            p.onDeleteSession(s);
          }}
          onKeyDown={(e) => e.stopPropagation()}
        >
          <Trash />
        </button>
      </div>
      <span className="flex items-center gap-2 font-mono text-xs text-faint truncate">
        {isRunning && <span className="mark bg-accent dot-pulse" />}
        <span className="truncate">{meta}</span>
      </span>
    </div>
  );
}

/**
 * Liste des sessions (ou des conversations de l'Assistant), à plat dans le panneau : le bouton de
 * nouvelle session, puis les sessions groupées par jour. Marge de 8 : bouton et lignes arrondis à 8,
 * pour le panneau arrondi à 16.
 */
export function SessionsColumn(p: Props) {
  const chat = p.space === "assistant";
  const nameOf = new Map(p.projects.map((proj) => [proj.id, proj.name]));
  const all = chat
    ? (p.sessions[ASSISTANT_PROJECT] ?? [])
    : p.projects.flatMap((proj) => p.sessions[proj.id] ?? []);
  const list = all
    .filter((s) => chat || p.filter === "all" || s.project_id === p.folder)
    .sort((a, b) => b.updated_at - a.updated_at);
  const groups: { label: string; items: Session[] }[] = [];
  for (const s of list) {
    const label = dayGroup(s.updated_at);
    if (groups.at(-1)?.label !== label) groups.push({ label, items: [] });
    groups.at(-1)!.items.push(s);
  }
  // Dans un dossier choisi, son nom est déjà en tête : inutile de le répéter sur chaque ligne.
  const showFolder = !chat && p.filter === "all";

  return (
    <section
      aria-label={chat ? "Conversations" : "Liste des sessions"}
      className="w-68 shrink-0 min-h-0 flex flex-col gap-1 p-2 bg-panel rule-r overflow-y-auto"
    >
      <button className="btn h-10 shrink-0" onClick={p.onNew}>
        <Plus /> {p.newLabel}
      </button>
      {list.length === 0 && (
        <p className="px-3 pt-4 text-sm text-faint">
          {chat
            ? "Demande ce que tu veux à l'Assistant : écrire, organiser, chercher une idée. Tes conversations s'affichent ici."
            : p.projects.length === 0
              ? "Ajoute un dossier de travail (un dépôt de code, un dossier de documents…) pour commencer."
              : "Aucune session ici pour l'instant."}
        </p>
      )}
      {groups.map((g) => (
        <div key={g.label} role="group" aria-label={g.label} className="flex flex-col gap-1">
          <h2 className="label px-3 pt-4 pb-1">{g.label}</h2>
          {g.items.map((s) => (
            <SessionRow key={s.id} s={s} p={p} folderName={showFolder ? (nameOf.get(s.project_id) ?? null) : null} />
          ))}
        </div>
      ))}
    </section>
  );
}
