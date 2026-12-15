import { useEffect, useState, type ReactNode } from "react";
import type { ContextUsage, Project, Session, Stats } from "../api";
import type { Block, SessionView } from "../blocks";
import { approxTokens, formatWork } from "../appHelpers";
import { HOME_DIR } from "../appId";
import { Steps } from "./PlanPanel";
import { Branch, Clock, Cross, FileIcon, Folder, Gear, Laptop, Note, Pin, Reply } from "./icons";

interface Props {
  view: SessionView;
  session: Session;
  project: Project;
  model: string;
  serverName: string;
  /** La session est menée par cet agent CLI : il gère lui-même son contexte et son plan. */
  agent?: string;
  onOpenSettings: () => void;
  onOpenChanges: () => void;
  onOpenFile: (path: string) => void;
  /** Ouvrir le fichier d'instructions du projet, ou celui de tous les projets, en le créant s'il n'existe pas. */
  onOpenInstructions: (global: boolean) => void;
  onCompact: () => void;
  /** Résumer la session et ouvrir sa suite dans une session neuve. */
  onContinue: () => void;
  onRemovePin: (index: number) => void;
  /** Session dont celle-ci est la suite, si elle existe encore. */
  origin?: Session;
  onOpenSession: (session: Session) => void;
  onSkipStep: (index: number) => void;
}

const fmt = (n: number) =>
  n >= 1000 ? `${(n / 1000).toLocaleString("fr-FR", { maximumFractionDigits: 1 })} k` : n.toLocaleString("fr-FR");
const pct = (n: number, total: number) =>
  `${((n / Math.max(total, 1)) * 100).toLocaleString("fr-FR", { maximumFractionDigits: 1, minimumFractionDigits: 1 })} %`;

function shortPath(p: string) {
  const home = p.match(/^\/Users\/[^/]+/)?.[0];
  const rel = home ? `~${p.slice(home.length)}` : p;
  const parent = rel.split("/").slice(0, -1).join("/");
  return parent || rel;
}

function Section({ title, children, aside }: { title: string; children: ReactNode; aside?: ReactNode }) {
  return (
    <section className="px-4 py-3 border-b border-line last:border-b-0">
      <div className="flex items-center h-6">
        <h3 className="label">{title}</h3>
        {aside && <span className="ml-auto">{aside}</span>}
      </div>
      <div className="mt-1">{children}</div>
    </section>
  );
}

function Row({ icon, children, value, title }: { icon: ReactNode; children: ReactNode; value?: ReactNode; title?: string }) {
  return (
    <div className="flex items-center gap-2 h-7 text-xs min-w-0" title={title}>
      <span className="text-muted">{icon}</span>
      <span className="truncate min-w-0">{children}</span>
      {value !== undefined && <span className="ml-auto shrink-0 text-xs text-faint">{value}</span>}
    </div>
  );
}

/** Un fichier d'instructions : son nom, s'il est trop long, et le bouton qui l'ouvre ou le crée. */
function InstructionsRow({
  name,
  clipped,
  sent,
  empty,
  title,
  onOpen,
}: {
  name: string | null;
  clipped: boolean;
  /** Caractères envoyés au modèle à chaque tour. */
  sent: number;
  empty: string;
  title: string;
  onOpen: () => void;
}) {
  return (
    <Row
      icon={<Note />}
      value={
        <button className="h-6 px-1 hover:text-fg hover:bg-hover" onClick={onOpen}>
          {name ? "Ouvrir" : "Créer"}
        </button>
      }
      title={
        (clipped ? "Ce fichier est trop long : le modèle n'en reçoit que le début et la fin. Raccourcis-le." : title) +
        (name ? ` (${approxTokens(sent)} à chaque tour)` : "")
      }
    >
      {name ? (
        <span className={`font-mono text-xs ${clipped ? "text-warn" : ""}`}>
          {name}
          {clipped && " · coupé"}
        </span>
      ) : (
        empty
      )}
    </Row>
  );
}

const PARTS: { key: keyof Pick<ContextUsage, "messages" | "summary" | "tools" | "system">; label: string; color: string }[] = [
  { key: "messages", label: "Messages", color: "var(--color-part-messages)" },
  { key: "summary", label: "Résumé", color: "var(--color-part-summary)" },
  { key: "tools", label: "Outils", color: "var(--color-part-tools)" },
  { key: "system", label: "Invite système", color: "var(--color-part-system)" },
];

/** Nombre de cases de la jauge de contexte. */
const METER_CELLS = 32;

/** Couleur de chaque case de la jauge : celle de la part qui couvre son milieu, ou rien si elle est libre. */
function meterCells(usage: ContextUsage): (string | undefined)[] {
  let end = 0;
  const bounds = PARTS.map((p) => ({ end: (end += usage[p.key]), color: p.color }));
  return Array.from({ length: METER_CELLS }, (_, i) => {
    const mid = ((i + 0.5) / METER_CELLS) * usage.context_window;
    return bounds.find((b) => mid < b.end)?.color;
  });
}

function Context({
  usage,
  lastCompaction,
  busy,
  onCompact,
  onContinue,
}: {
  usage: ContextUsage;
  lastCompaction: number | null;
  busy: boolean;
  onCompact: () => void;
  /** Absent quand la session ne peut pas se continuer ailleurs (vide, ou isolée sur sa branche). */
  onContinue?: () => void;
}) {
  const win = usage.context_window;
  const used = usage.prompt_tokens;
  const free = Math.max(win - used, 0);
  const before = Math.max(Math.round(win * usage.threshold) - used, 0);
  const ratio = used / Math.max(win, 1);
  return (
    <div className="space-y-3">
      <div className="flex items-center text-xs">
        <span className={ratio > usage.threshold ? "text-warn" : "text-fg"}>
          {Math.round(ratio * 100)} % utilisé{usage.estimated ? " (estimé)" : ""}
        </span>
        <span className="ml-auto text-xs text-faint font-mono">
          {fmt(used)} / {fmt(win)}
        </span>
      </div>
      <div
        className="relative h-3 grid grid-flow-col auto-cols-fr gap-px"
        role="meter"
        aria-label="Contexte utilisé"
        aria-valuemin={0}
        aria-valuemax={win}
        aria-valuenow={used}
      >
        {meterCells(usage).map((color, i) => (
          <div key={i} className="bg-hover" style={color ? { background: color } : undefined} />
        ))}
        <div
          className="absolute -top-1 -bottom-1 w-px bg-fg"
          style={{ left: `${usage.threshold * 100}%` }}
          title={`Résumé automatique à ${Math.round(usage.threshold * 100)} %`}
        />
      </div>
      <div className="space-y-1">
        {PARTS.map((p) => (
          <div key={p.key} className="grid grid-cols-[1rem_1fr_auto_4rem] items-center gap-2 h-6 text-xs">
            <span className="size-2" style={{ background: p.color }} />
            <span className="text-muted truncate">{p.label}</span>
            <span className="text-faint font-mono">{fmt(usage[p.key])}</span>
            <span className="text-faint font-mono text-right">{pct(usage[p.key], win)}</span>
          </div>
        ))}
        <div className="grid grid-cols-[1rem_1fr_auto_4rem] items-center gap-2 h-6 text-xs">
          <span className="size-2 bg-hover" />
          <span className="text-muted">Espace libre</span>
          <span className="text-faint font-mono">{fmt(free)}</span>
          <span className="text-faint font-mono text-right">{pct(free, win)}</span>
        </div>
      </div>
      <div className="flex items-center gap-2">
        <span className="text-xs text-faint truncate" title={`Willy résume l'historique à ${Math.round(usage.threshold * 100)} % du contexte`}>
          {before > 0 ? `${fmt(before)} avant résumé` : "Résumé au prochain appel"}
        </span>
        <button disabled={busy} onClick={onCompact} className="btn btn-sm ml-auto shrink-0">
          Compacter
        </button>
      </div>
      {lastCompaction && <div className="text-xs text-faint">Dernier résumé : {ago(lastCompaction)}</div>}
      {onContinue && (
        <button
          disabled={busy}
          onClick={onContinue}
          className="btn btn-sm w-full"
          title="Résume cette session et ouvre une session neuve qui part de ce résumé, du plan et des passages épinglés : un contexte propre au lieu de résumés empilés"
        >
          Continuer dans une nouvelle session
        </button>
      )}
    </div>
  );
}

function ago(t: number) {
  const min = Math.round((Date.now() - t) / 60000);
  return min < 1 ? "à l'instant" : min === 1 ? "il y a 1 minute" : `il y a ${min} minutes`;
}

function Speed({ stats }: { stats: Stats }) {
  const rows: [string, string][] = [];
  if (stats.gen_tokens && stats.gen_ms) rows.push(["Génération", `${((stats.gen_tokens / stats.gen_ms) * 1000).toFixed(1)} tok/s`]);
  if (stats.prompt_ms != null) rows.push(["Lecture du prompt", `${(stats.prompt_ms / 1000).toFixed(1)} s`]);
  if (stats.cached_tokens != null && stats.prompt_tokens)
    rows.push(["Repris du cache", `${Math.round((stats.cached_tokens / stats.prompt_tokens) * 100)} %`]);
  if (rows.length === 0) return null;
  return (
    <div className="space-y-1">
      {rows.map(([k, v]) => (
        <div key={k} className="flex items-center h-6 text-xs">
          <span className="text-muted">{k}</span>
          <span className="ml-auto font-mono text-faint">{v}</span>
        </div>
      ))}
    </div>
  );
}

/** Fichiers créés ou modifiés par l'agent dans cette session, d'après les cartes d'outils. */
function changedFiles(blocks: Block[], out = new Set<string>()): Set<string> {
  for (const b of blocks) {
    if (b.kind !== "tool") continue;
    if ((b.name === "write_file" || b.name === "edit_file") && !b.isError && b.status === "done") {
      try {
        const path = JSON.parse(b.args).path;
        if (typeof path === "string") out.add(path);
      } catch {
        /* arguments illisibles */
      }
    }
    changedFiles(b.children, out);
  }
  return out;
}

export function SidePanel({ view, session, project, model, serverName, agent, onOpenSettings, onOpenChanges, onOpenFile, onOpenInstructions, onCompact, onContinue, onRemovePin, origin, onOpenSession, onSkipStep }: Props) {
  // Rafraîchit « il y a N minutes ».
  const [, tick] = useState(0);
  useEffect(() => {
    const id = setInterval(() => tick((n) => n + 1), 60000);
    return () => clearInterval(id);
  }, []);

  // Une suite de session montre aussi les fichiers modifiés dans celle qu'elle continue.
  const files = [...changedFiles(view.blocks, new Set(view.carriedFiles))];
  const done = view.plan.filter((i) => i.status === "completed").length;

  return (
    <aside className="hidden lg:flex w-64 shrink-0 flex-col bg-panel border-l border-line overflow-y-auto">
      <Section title="Environnement">
        <Row
          icon={<Laptop />}
          value={
            <button className="btn-icon btn-icon-sm" title="Réglages" aria-label="Réglages" onClick={onOpenSettings}>
              <Gear />
            </button>
          }
          title={agent ? "Sur ton abonnement, par son CLI" : serverName}
        >
          {agent ?? <span className="font-mono text-xs">{model || "aucun modèle"}</span>}
        </Row>
        <Row icon={<Folder />} title={project.path}>
          {project.name} <span className="text-faint">· {shortPath(project.path)}</span>
        </Row>
        <Row icon={<Branch />} title={session.worktree ?? undefined}>
          {session.branch ?? <span className="text-muted">Dossier du projet</span>}
        </Row>
        {origin && (
          <Row
            icon={<Reply />}
            value={
              <button className="h-6 px-1 hover:text-fg hover:bg-hover" onClick={() => onOpenSession(origin)}>
                Ouvrir
              </button>
            }
            title={`Cette session est partie de « ${origin.title} » : de son résumé, ou de la conversation jusqu'à un message`}
          >
            Issue de <span className="text-muted">{origin.title}</span>
          </Row>
        )}
        <InstructionsRow
          name={view.instructions.name}
          clipped={view.instructions.clipped}
          sent={view.instructions.sent}
          empty="Pas d'instructions"
          title="Instructions du projet, ajoutées à chaque tour : WILLY.md, AGENTS.md ou CLAUDE.md à la racine"
          onOpen={() => onOpenInstructions(false)}
        />
        <InstructionsRow
          name={view.instructions.global ? `${HOME_DIR}/WILLY.md` : null}
          clipped={view.instructions.global_clipped}
          sent={view.instructions.global_sent}
          empty="Pas d'instructions globales"
          title="Tes instructions pour tous les projets, ajoutées à chaque tour avant celles du projet"
          onOpen={() => onOpenInstructions(true)}
        />
        <Row
          icon={<Clock />}
          value={formatWork(session.work_ms) || "—"}
          title="Temps de travail de l'agent sur cette session, sans l'attente des autorisations. Compté à la fin de chaque tour."
        >
          Temps de travail
        </Row>
      </Section>

      {view.plan.length > 0 && (
        <Section title="Plan" aside={<span className="font-mono text-xs text-faint">{done}/{view.plan.length}</span>}>
          <div className="py-1">
            <Steps items={view.plan} onSkip={view.running && !agent ? onSkipStep : undefined} />
          </div>
        </Section>
      )}

      <Section title="Contexte">
        {agent ? (
          <div className="text-xs text-faint">Géré par {agent}.</div>
        ) : view.usage ? (
          <Context
            usage={view.usage}
            lastCompaction={view.lastCompaction}
            busy={view.running}
            onCompact={onCompact}
            onContinue={view.blocks.length > 0 && !session.worktree ? onContinue : undefined}
          />
        ) : (
          <div className="text-xs text-faint">Pas encore mesuré.</div>
        )}
      </Section>

      {!agent && view.pins.length > 0 && (
        <Section
          title="Épinglé"
          aside={
            <span className="font-mono text-xs text-faint" title="Ce que les passages épinglés occupent dans le contexte après un résumé">
              {view.pins.length} · {approxTokens(view.pins.join("\n").length)}
            </span>
          }
        >
          <div className="space-y-2 py-1">
            {view.pins.map((pin, i) => (
              <div key={pin} className="group flex items-start gap-2 text-xs" title="Gardé mot pour mot dans chaque résumé du contexte">
                <span className="h-4 flex items-center text-muted">
                  <Pin className="w-3 h-3" />
                </span>
                <span className="flex-1 min-w-0 line-clamp-3 whitespace-pre-wrap break-words text-muted">{pin}</span>
                <button
                  className="btn-icon btn-icon-sm -my-1 opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
                  title="Ne plus épingler"
                  aria-label="Ne plus épingler ce passage"
                  onClick={() => onRemovePin(i)}
                >
                  <Cross className="w-3 h-3" />
                </button>
              </div>
            ))}
          </div>
        </Section>
      )}

      {view.stats && (
        <Section title="Dernier appel">
          <Speed stats={view.stats} />
        </Section>
      )}

      {files.length > 0 && (
        <Section
          title="Résultats"
          aside={
            <button className="btn btn-sm btn-ghost font-normal -mr-2" onClick={onOpenChanges}>
              Voir les changements
            </button>
          }
        >
          {files.map((f) => (
            <button
              key={f}
              className="w-full text-left hover:bg-hover -mx-1 px-1"
              title={`${f} : voir le diff`}
              onClick={() => onOpenFile(f)}
            >
              <Row icon={<FileIcon />}>
                <span className="font-mono text-xs">{f.split("/").pop()}</span>
              </Row>
            </button>
          ))}
        </Section>
      )}
    </aside>
  );
}
