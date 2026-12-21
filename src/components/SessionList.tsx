import { useState, type ReactNode } from "react";
import { ASSISTANT_PROJECT, type AgentInfo, type Bot, type Session } from "../api";
import { awaitsYou, shortList } from "../appHelpers";
import { botOf, leadName } from "../bots";
import { clockOrAgo, formatWork } from "../time";
import { BotFace } from "../speaker";
import { Dots } from "./Dots";
import { Branch, Clock, Folder, Terminal, Trash } from "./icons";

/** Ce que les lignes de sessions de la barre latérale ont besoin de savoir, et ce qu'on peut y faire. */
export interface SessionRows {
  /** La session affichée ; null sur l'accueil et dans les réglages. */
  shown: string | null;
  running: Set<string>;
  /** Sessions où l'on demande un accord ou une réponse. */
  waiting: Set<string>;
  /** Sessions qui ont fini un tour pas encore vu. */
  unread: Set<string>;
  bots: Bot[];
  /** Id du bot par défaut : on ne montre que les autres. */
  usual: string;
  agents: AgentInfo[];
  /** Conversations qui portent un objectif. */
  objectives: Set<string>;
  /** Session dont le titre est en cours de modification. */
  renaming: string | null;
  onStartRename: (id: string) => void;
  /** Nouveau titre, ou null pour abandonner. */
  onRename: (s: Session, title: string | null) => void;
  onSelect: (s: Session) => void;
  onDelete: (s: Session) => void;
}

/** Couleur de tuile de chaque dossier, dans l'ordre de la barre latérale. */
export const FOLDER_TILES = ["tile-y", "tile-b", "tile-g"];
/** La même, en point (barre latérale, en-tête de session). */
export const FOLDER_DOTS = ["bg-accent", "bg-info", "bg-ok"];
/** Le point des sessions sans dossier : vide, faute de dossier à colorer. */
export const LOOSE_DOT = "border border-line-strong";

/** Retrait d'une ligne : sous un dossier, ou sous son salon. */
const INDENT = { folder: "pl-6", room: "pl-10" } as const;
export type Depth = keyof typeof INDENT;

/** Sessions montrées d'office : au-delà, la liste se déplie. */
const FEW = 5;

/**
 * Ce qui se passe dans ces sessions : trois points verts quand l'une travaille, jaunes quand l'une
 * attend l'utilisateur ; un point jaune fixe pour une réponse pas encore lue. Rien sinon.
 */
export function Activity({ list, rows, className = "" }: { list: Session[]; rows: SessionRows; className?: string }) {
  const others = list.filter((s) => !awaitsYou(s, rows.waiting, rows.unread));
  const waits = list.length - others.length;
  const busy = others.filter((s) => rows.running.has(s.id)).length;
  const unread = others.some((s) => rows.unread.has(s.id));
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

function RenameInput({ s, onRename }: { s: Session; onRename: SessionRows["onRename"] }) {
  const [value, setValue] = useState(s.title);
  const done = (title: string | null) => onRename(s, title && title.trim() && title.trim() !== s.title ? title.trim() : null);
  return (
    <input
      autoFocus
      value={value}
      aria-label="Titre de la session"
      className="field h-6 px-2 flex-1 min-w-0 rounded-sm"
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

/** Une session sur une ligne : qui la mène (ou ce qu'elle a de particulier), son titre, ce qui s'y passe. Le reste est dans l'infobulle. */
function SessionRow({ s, rows, depth, onKeep }: { s: Session; rows: SessionRows; depth: Depth; onKeep?: (s: Session) => void }) {
  const active = s.id === rows.shown;
  // Dans l'Assistant, c'est Willy qui parle ; le bot par défaut, lui, va de soi.
  const chat = s.project_id === ASSISTANT_PROJECT;
  const lead = chat ? "Willy" : leadName(s, rows.bots, rows.agents);
  const guest = s.lead && s.lead !== rows.usual && !chat ? botOf(rows.bots, s.lead) : null;
  const work = formatWork(s.work_ms);
  const about = [
    lead,
    clockOrAgo(s.updated_at),
    work && `${work} de travail`,
    s.branch && `branche ${s.branch}`,
    s.supervisor && !s.supervision_off && `pilotée par ${s.supervisor}`,
  ].filter(Boolean);
  const icon = guest ? <BotFace face={guest} tinted /> : s.agent ? <Terminal /> : s.branch ? <Branch /> : rows.objectives.has(s.id) ? <Clock /> : null;

  return (
    <div
      title={`${s.title}\n${about.join(" · ")}\nDouble-clic pour renommer`}
      className={`nav group/row h-8 gap-2 pr-1 cursor-default ${INDENT[depth]} ${active ? "" : "text-muted hover:text-fg"}`}
      onClick={() => rows.onSelect(s)}
      onDoubleClick={() => rows.onStartRename(s.id)}
    >
      <span className="flex size-4 shrink-0 text-faint">{icon}</span>
      {rows.renaming === s.id ? (
        <RenameInput s={s} onRename={rows.onRename} />
      ) : (
        // Toute la ligne se clique à la souris ; au clavier, c'est le titre.
        <button
          aria-current={active ? "page" : undefined}
          className={`flex-1 min-w-0 text-left truncate cursor-default rounded-sm ${!active && rows.unread.has(s.id) ? "font-semibold text-fg" : ""}`}
        >
          {s.title}
        </button>
      )}
      <Activity list={[s]} rows={rows} className="pr-2 group-hover/row:hidden group-has-[:focus-visible]/row:hidden" />
      {onKeep && (
        <button
          title="Ranger dans Dossiers, avec son dossier"
          aria-label={`Ranger « ${s.title} » dans Dossiers`}
          className="btn-icon btn-icon-sm hidden group-hover/row:inline-flex group-has-[:focus-visible]/row:inline-flex"
          onClick={(e) => {
            e.stopPropagation();
            onKeep(s);
          }}
        >
          <Folder />
        </button>
      )}
      <button
        title="Supprimer la session"
        aria-label={`Supprimer « ${s.title} »`}
        className="btn-icon btn-icon-sm hidden group-hover/row:inline-flex group-has-[:focus-visible]/row:inline-flex hover:text-bad"
        onClick={(e) => {
          e.stopPropagation();
          rows.onDelete(s);
        }}
      >
        <Trash />
      </button>
    </div>
  );
}

/**
 * Des sessions, la plus récente en tête : quelques-unes, puis les autres à la demande. `empty` : quand il
 * n'y en a pas. `onKeep` : chacune se range dans Dossiers (sessions sans dossier).
 */
export function SessionList({ list, rows, depth, empty, onKeep }: { list: Session[]; rows: SessionRows; depth: Depth; empty?: ReactNode; onKeep?: (s: Session) => void }) {
  const [all, setAll] = useState(false);
  const keep = (s: Session) => s.id === rows.shown || s.id === rows.renaming || rows.running.has(s.id) || rows.waiting.has(s.id) || rows.unread.has(s.id);
  const { shown, hidden } = shortList(list, all ? Infinity : FEW, keep);
  if (list.length === 0) return empty ? <p className={`pr-3 py-1 text-xs text-faint ${INDENT[depth]}`}>{empty}</p> : null;
  return (
    <>
      {shown.map((s) => (
        <SessionRow key={s.id} s={s} rows={rows} depth={depth} onKeep={onKeep} />
      ))}
      {(hidden > 0 || (all && list.length > FEW)) && (
        <button className={`nav h-8 gap-2 text-xs text-faint hover:text-fg ${INDENT[depth]}`} aria-expanded={all} onClick={() => setAll(!all)}>
          <span className="size-4 shrink-0" />
          {all ? "Afficher moins" : `Afficher ${hidden} de plus`}
        </button>
      )}
    </>
  );
}
