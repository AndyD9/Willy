// Terminal de l'agent CLI d'une session, à la place du fil et du champ de saisie : la seule vue
// d'un agent qui ne sait pas converser dans le fil, la seconde pour les autres (`onBackToChat`).
import { useEffect, useRef, useSyncExternalStore } from "react";
import { api, type AgentStatus, type Bot, type Session } from "../api";
import { bind, decode, dispose, entryFor, mount, stop, type TermEntry } from "../terminals";
import { Chat, Refresh, Terminal as TermIcon } from "./icons";

/** Où en est le CLI d'une session, vu de l'interface. */
type Phase = "loading" | "running" | "stopped";

const phases = new Map<string, Phase>();
/** Sessions dont le CLI a été lancé depuis l'ouverture de l'app (`agent_started` peut dater). */
const launched = new Set<string>();
const listeners = new Set<() => void>();

function setPhase(sessionId: string, phase: Phase) {
  phases.set(sessionId, phase);
  listeners.forEach((l) => l());
}

function subscribe(l: () => void) {
  listeners.add(l);
  return () => void listeners.delete(l);
}

function agentTerm(sessionId: string) {
  return entryFor(`agent:${sessionId}`, () => setPhase(sessionId, "stopped"));
}

/** Lance le CLI : une nouvelle conversation, ou la reprise de la sienne. */
async function launch(sessionId: string, bot: Bot | null, e: TermEntry, resume: boolean, onStarted: () => void) {
  if (e.starting) return;
  e.starting = true;
  setPhase(sessionId, "loading");
  stop(e);
  e.term.reset();
  try {
    bind(e, await api.agentOpen(sessionId, bot?.id ?? null, e.term.cols, e.term.rows, resume));
    launched.add(sessionId);
    setPhase(sessionId, "running");
    onStarted();
  } catch (err) {
    e.term.write(`\x1b[31m${String(err)}\x1b[0m\r\n`);
    setPhase(sessionId, "stopped");
  }
  e.starting = false;
}

/**
 * À l'affichage : retrouve le CLI déjà en route, ou lance celui d'une session neuve. `resume` :
 * reprendre aussi d'office une conversation commencée (on arrive du fil pour la continuer ici).
 */
async function connect({ session, bot, started }: Props, e: TermEntry, resume: boolean, onStarted: () => void) {
  if (e.id) return setPhase(session.id, "running");
  if (e.starting) return;
  e.starting = true;
  // L'état affiché peut dater d'un passage précédent (CLI arrêté depuis).
  setPhase(session.id, "loading");
  const attached = await api.agentAttach(session.id).catch(() => null);
  e.starting = false;
  if (attached) {
    e.term.reset();
    e.term.write(decode(attached.replay));
    bind(e, attached.id);
    return setPhase(session.id, "running");
  }
  const known = started || launched.has(session.id);
  if (known && !resume) return setPhase(session.id, "stopped");
  await launch(session.id, bot, e, known, onStarted);
}

/** Ferme le terminal de l'agent d'une session supprimée (son CLI est arrêté par le backend). */
export function disposeAgentTerminal(sessionId: string) {
  dispose(`agent:${sessionId}`);
  phases.delete(sessionId);
  launched.delete(sessionId);
}

const STATUS_LABEL: Record<AgentStatus, string> = {
  working: "travaille",
  waiting: "attend ta réponse",
  exited: "arrêté",
};

interface Props {
  session: Session;
  /** Le bot dont on ouvre l'agent CLI ; null : l'agent en terminal de la session. */
  bot: Bot | null;
  /** Nom de l'agent (Claude Code, Codex…). */
  name: string;
  /** L'agent a déjà une conversation ici : la relancer la reprend. */
  started: boolean;
  status: AgentStatus | undefined;
  /** Le CLI vient d'être lancé : la session a changé (déjà lancée, dernière activité). */
  onStarted: () => void;
  /**
   * L'agent converse aussi dans le fil : on vient de là pour continuer la même conversation ici,
   * et on y retourne (le CLI du terminal est alors arrêté).
   */
  onBackToChat?: () => void;
}

export function AgentTerminal(p: Props) {
  const { session, bot, name, status, onStarted, onBackToChat } = p;
  const box = useRef<HTMLDivElement>(null);
  const phase = useSyncExternalStore(subscribe, () => phases.get(session.id) ?? "loading");
  const started = p.started || launched.has(session.id);

  useEffect(() => {
    const e = agentTerm(session.id);
    const unmount = mount(e, box.current!);
    connect(p, e, !!onBackToChat, onStarted);
    return unmount;
    // La session est relue après le lancement : seul son id compte ici.
  }, [session.id]);

  const run = (resume: boolean) => launch(session.id, bot, agentTerm(session.id), resume, onStarted);
  const back = onBackToChat && (
    <button
      className="btn btn-sm"
      title={`Arrête ${name} ici et reprend la conversation dans le fil. Ce qui s'est dit dans le terminal n'y apparaît pas, mais ${name} s'en souvient.`}
      onClick={async () => {
        await api.agentClose(session.id).catch(() => {});
        onBackToChat();
      }}
    >
      <Chat /> Revenir au chat
    </button>
  );

  return (
    <div className="flex-1 min-h-0 flex flex-col bg-bg">
      <div className="flex items-center gap-2 pl-4 pr-2 h-8 shrink-0 text-xs text-muted rule-b">
        <TermIcon />
        <span className="text-fg">{name}</span>
        {phase === "running" && status && <span className="text-faint">{STATUS_LABEL[status]}</span>}
        <span className="ml-auto" />
        {phase !== "stopped" && back}
        {phase === "running" && (
          <button
            className="btn-icon btn-icon-sm"
            title={`Redémarrer ${name} et reprendre sa conversation`}
            aria-label={`Redémarrer ${name}`}
            onClick={() => run(true)}
          >
            <Refresh />
          </button>
        )}
      </div>
      <div ref={box} className="flex-1 min-h-0 px-2 py-1" />
      {phase === "stopped" && (
        <div className="shrink-0 flex items-center gap-2 px-4 h-12 rule-t text-xs">
          <span className="text-muted">{name} ne tourne pas.</span>
          <div className="ml-auto flex items-center gap-2">
            {back}
            {started && (
              <button className={`btn ${back ? "" : "btn-primary"}`} onClick={() => run(true)}>
                <Refresh /> Relancer {name}
              </button>
            )}
            {/* Dans le fil, une conversation = une session : pas de seconde conversation ici. */}
            {!(back && started) && (
              <button
                className={`btn ${started || back ? "" : "btn-primary"}`}
                title={started ? "Sans reprendre la conversation précédente" : undefined}
                onClick={() => run(false)}
              >
                {started ? "Nouvelle conversation" : `Lancer ${name}`}
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
