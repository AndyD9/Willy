import type { ReactNode } from "react";
import type { Bot, Session } from "../api";
import { homePath, listOf } from "../appHelpers";
import { ago } from "../time";
import { Chat, Clock } from "./icons";
import { SinceLastVisit } from "./objectives/SinceLastVisit";
import type { Objective } from "./objectives/objectivesApi";
import { APP_NAME } from "../appId";
import { Kbd, MOD } from "./Kbd";

/** Accueil d'une partie sans session ouverte : logo, titre, phrase, modèle actuel, puis le bouton. */
function Intro(p: { label: string; title: string; text: string; model: string | undefined; children: ReactNode; below?: ReactNode }) {
  return (
    <div className="flex-1 flex flex-col items-center justify-center overflow-y-auto p-8">
      <div className="text-center max-w-sm">
        <div className="brand mx-auto mb-4 size-12 rounded-lg text-xl">W</div>
        <div className="label mb-2">{p.label}</div>
        <h1 className="text-xl font-medium tracking-tight mb-2">{p.title}</h1>
        <p className="text-sm text-muted mb-6">
          {p.text}
          {p.model && (
            <>
              {" "}
              Modèle actuel : <span className="font-mono text-fg">{p.model}</span>.
            </>
          )}
        </p>
        {p.children}
      </div>
      {p.below}
    </div>
  );
}

/** Partie Assistant, aucune conversation ouverte. */
export function AssistantWelcome(p: {
  model: string | undefined;
  onNewChat: () => void;
  onNewObjective: () => void;
  objectives: Objective[];
  onOpenObjective: (sessionId: string) => void;
}) {
  return (
    <Intro
      label="Assistant"
      title="Un assistant pour tous les jours"
      text="Écrire, organiser, chercher une idée : il répond avec tes modèles locaux."
      model={p.model}
      below={<SinceLastVisit objectives={p.objectives} onOpen={p.onOpenObjective} />}
    >
      <div className="flex justify-center gap-2">
        <button onClick={p.onNewChat} className="btn btn-primary">
          <Chat />
          Nouvelle conversation
        </button>
        <button onClick={p.onNewObjective} className="btn" title="Un travail qu'il mène seul, sur la durée">
          <Clock />
          Nouvel objectif
        </button>
      </div>
    </Intro>
  );
}

/** Conversation de l'Assistant encore vide. */
export function EmptyChat() {
  return (
    <div className="pt-[12vh] pb-4 text-center">
      <div className="label mb-3">Assistant</div>
      <h1 className="text-2xl font-medium tracking-tight mb-2">Qu'est-ce qu'on fait aujourd'hui ?</h1>
      <div className="text-sm text-muted">
        Il travaille dans son propre ordinateur, avec le web. Pour lui passer des fichiers : ~/{APP_NAME}/Échange.
      </div>
    </div>
  );
}

/** Salon encore vide. `online` : les bots à qui part ce qui s'y dit. */
export function EmptyRoom({ projectName, online }: { projectName: string; online: Bot[] }) {
  return (
    <div className="pt-[12vh] pb-4 text-center">
      <div className="label mb-3">Salon · {projectName}</div>
      <h1 className="text-2xl font-medium tracking-tight mb-2">De quoi parle-t-on ?</h1>
      <div className="max-w-lg mx-auto text-sm text-muted">
        Ici, tes bots lisent le projet et en discutent, sans rien modifier. Quand il y a un travail à faire, ils te proposent une session.
        {online.length > 0 && ` ${listOf(online.map((b) => b.name))} ${online.length > 1 ? "répondent" : "répond"} en ligne : ce qui se dit ici sort de ta machine.`}
      </div>
    </div>
  );
}

/**
 * Session ouverte mais encore vide : le titre, au-dessus de la zone de saisie. `looseDir` : le dossier
 * que Willy a créé pour une session sans dossier.
 */
export function EmptySession({ projectName, branch, looseDir }: { projectName: string; branch: string | null; looseDir?: string }) {
  return (
    <div className="pt-[12vh] pb-4 text-center">
      <div className="label mb-3">
        Session · {projectName}
        {branch && ` · ${branch}`}
      </div>
      <h1 className="text-2xl font-medium tracking-tight mb-2">
        {looseDir ? (
          "Sur quoi on part ?"
        ) : (
          <>
            Que fait-on dans <span className="font-mono tracking-tighter">{projectName}</span> ?
          </>
        )}
      </h1>
      <div className="text-sm text-muted">
        {looseDir ? (
          <>
            Ce que les bots écrivent va dans <span className="font-mono text-fg">{homePath(looseDir)}</span>.
          </>
        ) : (
          <>
            Tape <span className="font-mono text-fg">@</span> pour joindre un fichier ou un dossier, ou glisse-les depuis le
            Finder.
          </>
        )}
      </div>
    </div>
  );
}

/** Raccourci proposé sous la zone de saisie d'une session vide. */
export interface StartAction {
  label: string;
  icon: ReactNode;
  /** Libellé en mono (une commande). */
  mono?: boolean;
  run: () => void;
}

/** Rangée de tuiles de largeurs égales. */
const CELLS = "grid grid-flow-col auto-cols-fr gap-2";

/** Sous la zone de saisie d'une session vide : raccourcis, touches, et les dernières sessions du dossier. */
export function SessionStart(p: {
  actions: StartAction[];
  /** Sessions récentes du même dossier, la plus récente d'abord. */
  recent: Session[];
  /** Nom de qui mène cette session. */
  leadOf: (s: Session) => string;
  onSelectSession: (s: Session) => void;
  /** Conversation de l'Assistant : on y parle de conversations, pas de sessions. */
  chat?: boolean;
}) {
  const noun = p.chat ? "conversation" : "session";
  return (
    <>
      {p.actions.length > 0 && (
        <div className={CELLS}>
          {p.actions.map((a) => (
            <button
              key={a.label}
              className="h-10 min-w-0 flex items-center justify-center gap-2 px-3 rounded-md frame bg-panel text-xs text-muted hover:frame-line-strong hover:text-fg"
              onClick={a.run}
            >
              {a.icon}
              <span className={`truncate ${a.mono ? "font-mono" : ""}`}>{a.label}</span>
            </button>
          ))}
        </div>
      )}
      <div className="mt-6 flex items-center justify-center gap-6 text-xs text-faint">
        <span className="flex items-center gap-2">
          <Kbd>{MOD}K</Kbd> chercher
        </span>
        <span className="flex items-center gap-2">
          <Kbd>{MOD}N</Kbd> nouvelle {noun}
        </span>
        <span className="flex items-center gap-2">
          <Kbd>Échap</Kbd> interrompre
        </span>
      </div>
      {p.recent.length > 0 && (
        <div className="mt-auto pt-8">
          <div className="label h-8 flex items-center">{noun}s récentes</div>
          <div className={CELLS}>
            {p.recent.map((s) => (
              <button
                key={s.id}
                className="h-20 min-w-0 flex flex-col p-3 rounded-lg frame bg-panel text-left text-xs hover:frame-line-strong"
                title={s.title}
                onClick={() => p.onSelectSession(s)}
              >
                <span className="line-clamp-2">{s.title}</span>
                <span className="mt-auto flex justify-between gap-2 font-mono text-faint">
                  <span className="truncate">{p.leadOf(s)}</span>
                  <span className="shrink-0">{ago(s.updated_at)}</span>
                </span>
              </button>
            ))}
          </div>
        </div>
      )}
    </>
  );
}
