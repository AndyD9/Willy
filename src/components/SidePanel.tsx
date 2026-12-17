import type { ReactNode } from "react";
import type { Project, Session, Spent, Stats } from "../api";
import type { Block, SessionView } from "../blocks";
import { approxTokens, formatTokens } from "../appHelpers";
import { formatWork } from "../time";
import { HOME_DIR } from "../appId";
import { Steps } from "./PlanPanel";
import { Branch, Clock, Cross, FileIcon, Folder, Gear, Laptop, Note, Pin, Reply } from "./icons";

interface Props {
  view: SessionView;
  session: Session;
  project: Project;
  /** Nom de qui la mène, et son IA (un modèle ou un agent CLI). */
  lead: string;
  ai: string;
  serverName: string;
  /** Ce que les fournisseurs en ligne ont lu et écrit ici (voir `paidUse`), et le nom d'un bot. */
  paid: Spent[];
  nameOf: (bot: string) => string;
  /** Elle est menée par cet agent CLI : il gère lui-même son contexte et son plan. */
  agent?: string;
  onOpenSettings: () => void;
  onOpenChanges: () => void;
  onOpenFile: (path: string) => void;
  /** Ouvrir le fichier d'instructions du projet, ou celui de tous les projets, en le créant s'il n'existe pas. */
  onOpenInstructions: (global: boolean) => void;
  onRemovePin: (index: number) => void;
  /** Session dont celle-ci est la suite, si elle existe encore. */
  origin?: Session;
  onOpenSession: (session: Session) => void;
  onSkipStep: (index: number) => void;
}

function shortPath(p: string) {
  const home = p.match(/^\/Users\/[^/]+/)?.[0];
  const rel = home ? `~${p.slice(home.length)}` : p;
  const parent = rel.split("/").slice(0, -1).join("/");
  return parent || rel;
}

function Section({ title, children, aside }: { title: string; children: ReactNode; aside?: ReactNode }) {
  return (
    <section className="px-4 py-3 rule-b">
      <div className="flex items-center h-8">
        <h3 className="text-sm font-semibold">{title}</h3>
        {aside && <span className="ml-auto">{aside}</span>}
      </div>
      <div className="mt-1">{children}</div>
    </section>
  );
}

function Row({ icon, children, value, title }: { icon: ReactNode; children: ReactNode; value?: ReactNode; title?: string }) {
  return (
    <div className="flex items-center gap-2 h-8 text-xs min-w-0" title={title}>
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
        <button className="h-6 px-2 rounded-sm hover:text-fg hover:bg-hover" onClick={onOpen}>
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

export function SidePanel({ view, session, project, lead, ai, serverName, paid, nameOf, agent, onOpenSettings, onOpenChanges, onOpenFile, onOpenInstructions, onRemovePin, origin, onOpenSession, onSkipStep }: Props) {
  // Une suite de session montre aussi les fichiers modifiés dans celle qu'elle continue.
  const files = [...changedFiles(view.blocks, new Set(view.carriedFiles))];
  const done = view.plan.filter((i) => i.status === "completed").length;

  return (
    <aside aria-label="Panneau de la session" className="w-64 shrink-0 min-h-0 flex flex-col rule-l bg-panel overflow-y-auto">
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
          {lead} <span className={`text-faint ${agent ? "" : "font-mono text-xs"}`}>· {ai || "aucun modèle"}</span>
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
              <button className="h-6 px-2 rounded-sm hover:text-fg hover:bg-hover" onClick={() => onOpenSession(origin)}>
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
                  <Pin className="size-3" />
                </span>
                <span className="flex-1 min-w-0 line-clamp-3 whitespace-pre-wrap text-muted">{pin}</span>
                <button
                  className="btn-icon btn-icon-sm -my-1 opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
                  title="Ne plus épingler"
                  aria-label="Ne plus épingler ce passage"
                  onClick={() => onRemovePin(i)}
                >
                  <Cross className="size-3" />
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

      {paid.length > 0 && (
        <Section title="Payé à l'usage" aside={<span className="text-xs text-faint">tokens</span>}>
          {paid.map((x) => (
            <div
              key={`${x.bot} ${x.server} ${x.model}`}
              className="py-1 text-xs"
              title={`${x.read.toLocaleString("fr-FR")} tokens lus, dont ${x.cached.toLocaleString("fr-FR")} repris du cache, et ${x.written.toLocaleString("fr-FR")} écrits depuis le début de la session, d'après le fournisseur`}
            >
              <div className="flex items-center h-6 gap-2">
                <span className="shrink-0">{nameOf(x.bot)}</span>
                <span className="truncate font-mono text-faint">{x.model}</span>
              </div>
              <div className="flex items-center h-6 text-muted">
                {formatTokens(x.read)} lus <span className="ml-auto">{formatTokens(x.written)} écrits</span>
              </div>
            </div>
          ))}
        </Section>
      )}

      {files.length > 0 && (
        <Section
          title="Résultats"
          aside={
            <button className="btn btn-sm btn-ghost font-normal -mr-1" onClick={onOpenChanges}>
              Voir les changements
            </button>
          }
        >
          {files.map((f) => (
            <button
              key={f}
              className="w-full text-left rounded-sm hover:bg-hover -mx-1 px-1"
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
