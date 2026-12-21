import { useState, type KeyboardEvent } from "react";
import type { PermissionMode, Project, Session } from "../api";
import { formatTokens } from "../appHelpers";
import { formatWork, since } from "../time";
import type { ServerStatus } from "../hooks/useServer";
import { ModeSelect } from "./ModeSelect";
import { isMac, Kbd, MOD } from "./Kbd";
import { FOLDER_TILES } from "./SessionList";
import { SelectBox } from "./SelectBox";
import { ArrowRight, Check, Folder, Plus, Refresh, Spinner } from "./icons";

/** Ligne libellé / valeur d'une carte. */
function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-3 h-8 text-sm">
      <span className="text-muted">{label}</span>
      <span className="truncate">{children}</span>
    </div>
  );
}

/** Lance une session dans ce dossier (null : sans dossier), avec ce mode d'autorisation, et y envoie la demande. */
type Launch = (projectId: string | null, text: string, mode: PermissionMode) => Promise<void>;

/** Valeur du choix « Sans dossier » dans le lanceur. */
const LOOSE = "";

/** Le bot par défaut, qui mènera la session : son nom, son IA et par où elle passe. */
export interface Who {
  name: string;
  ai: string;
  where: string;
}

/** Lancer une session : la demande, le dossier (ou aucun), le mode, et c'est parti. */
function Launcher({ projects, initial, defaultMode, who, onLaunch }: {
  projects: Project[];
  initial: string | null;
  defaultMode: PermissionMode;
  who: Who;
  onLaunch: Launch;
}) {
  const [text, setText] = useState("");
  const [mode, setMode] = useState(defaultMode);
  const [pid, setPid] = useState(initial ?? projects[0]?.id ?? LOOSE);
  const [busy, setBusy] = useState(false);
  // Un dossier retiré entre-temps : le premier, sinon aucun.
  const project = pid === LOOSE ? null : (projects.find((p) => p.id === pid) ?? projects[0] ?? null);
  const ready = !!text.trim() && !busy;

  async function launch() {
    if (!ready) return;
    setBusy(true);
    try {
      await onLaunch(project?.id ?? null, text.trim(), mode);
      setText("");
    } finally {
      setBusy(false);
    }
  }
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      launch();
    }
  };

  return (
    <section className="card overflow-hidden">
      <div className="p-6 pb-4">
        <h2 className="text-xl font-semibold tracking-tight">Sur quoi on travaille ?</h2>
        <p className="mt-1 text-sm text-muted">Choisis un dossier, ou aucun, décris la tâche. {who.name} s'en charge{who.ai && `, avec ${who.ai} (${who.where})`}.</p>
      </div>
      {/* Bas de la carte, d'un bord à l'autre : les contrôles des coins sont à 8 px (`md` dans `xl`). */}
      <div className="rule-t bg-panel">
        <textarea
          rows={3}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={onKeyDown}
          aria-label="Demande pour la nouvelle session"
          placeholder={`Demande quelque chose à ${who.name}…`}
          className="block w-full resize-none bg-transparent outline-none focus-visible:outline-none focus-visible:shadow-none px-4 py-3 text-sm placeholder:text-faint"
        />
        <div className="flex items-center gap-2 px-2 pb-2">
          <SelectBox
            aria-label="Dossier"
            icon={<Folder />}
            box="min-w-0 max-w-64"
            className="ctl font-medium"
            value={project?.id ?? LOOSE}
            onChange={(e) => setPid(e.target.value)}
          >
            {projects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
            <option value={LOOSE} title="Willy lui crée un dossier dans ~/Willy/Sessions">
              Sans dossier
            </option>
          </SelectBox>
          <ModeSelect mode={mode} onMode={setMode} label="Mode d'autorisation de la nouvelle session" />
          <span className="flex-1" />
          <button className="btn btn-primary" disabled={!ready} onClick={launch}>
            {busy ? <Spinner /> : null}
            Lancer la session <ArrowRight />
          </button>
        </div>
      </div>
    </section>
  );
}

/**
 * Accueil : lancer une session, les dossiers, les sessions récentes ; à droite, l'état du serveur
 * de modèles et les raccourcis.
 */
export function Home(p: {
  projects: Project[];
  /** Les projets cachés des sessions sans dossier. */
  loose: Project[];
  sessions: Record<string, Session[]>;
  /** Dossier proposé dans le lanceur (celui de la dernière session ouverte). */
  folder: string | null;
  server: ServerStatus | null;
  /** Mode d'autorisation des nouvelles sessions (celui des réglages). */
  defaultMode: PermissionMode;
  who: Who;
  onLaunch: Launch;
  onAddProject: () => void;
  onOpenFolder: (projectId: string) => void;
  onSelectSession: (s: Session) => void;
  onSeeAll: () => void;
  onTestServer: () => void;
  onOpenModels: () => void;
}) {
  const nameOf = new Map([...p.projects, ...p.loose].map((proj) => [proj.id, proj.name]));
  const recent = [...p.projects, ...p.loose]
    .flatMap((proj) => p.sessions[proj.id] ?? [])
    .sort((a, b) => b.updated_at - a.updated_at)
    .slice(0, 6);
  const server = p.server;

  return (
    <div className="flex-1 min-h-0 overflow-y-auto">
      <div className="flex flex-wrap items-start gap-6 p-6">
        <div className="flex-[999_1_32rem] min-w-0 flex flex-col gap-6">
          <Launcher projects={p.projects} initial={p.folder} defaultMode={p.defaultMode} who={p.who} onLaunch={p.onLaunch} />

          <section className="flex flex-col gap-3">
            <div className="flex items-center justify-between">
              <h2 className="text-base font-semibold">Dossiers</h2>
              <button className="btn btn-sm btn-ghost -mr-3 text-fg underline underline-offset-4" onClick={p.onAddProject}>
                <Plus /> Ajouter un dossier
              </button>
            </div>
            {p.projects.length === 0 ? (
              <div className="card p-4 text-sm text-muted">
                Ajoute un dossier de travail (un dépôt de code, un dossier de documents…) pour commencer.
              </div>
            ) : (
              <div className="grid grid-cols-[repeat(auto-fill,minmax(12rem,1fr))] gap-3">
                {p.projects.map((proj, i) => {
                  const list = p.sessions[proj.id] ?? [];
                  const last = Math.max(0, ...list.map((s) => s.updated_at));
                  return (
                    <button
                      key={proj.id}
                      onClick={() => p.onOpenFolder(proj.id)}
                      title={proj.path}
                      className="flex flex-col gap-3 p-3 rounded-lg frame bg-panel text-left hover:frame-accent-edge hover:shadow-[0_0_0_4px_var(--color-accent-soft)]"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <span className={`tile rounded-sm ${FOLDER_TILES[i % FOLDER_TILES.length]}`}>
                          <Folder />
                        </span>
                        <span className={`pill ${list.length ? "" : "before:hidden"}`}>
                          {list.length} session{list.length > 1 ? "s" : ""}
                        </span>
                      </div>
                      <div className="min-w-0">
                        <div className="text-sm font-semibold truncate">{proj.name}</div>
                        <div className="text-xs text-faint truncate">{last ? `Dernière activité ${since(last)}` : "Pas encore de session"}</div>
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </section>

          {recent.length > 0 && (
            <section className="flex flex-col gap-3">
              <div className="flex items-center justify-between">
                <h2 className="text-base font-semibold">Sessions récentes</h2>
                <button className="btn btn-sm btn-ghost -mr-3 text-fg underline underline-offset-4" onClick={p.onSeeAll}>
                  Tout voir
                </button>
              </div>
              <div className="card overflow-hidden">
                <table className="w-full text-sm">
                  <thead className="bg-panel text-xs text-faint">
                    <tr>
                      <th scope="col" className="px-4 py-3 text-left font-medium">Session</th>
                      <th scope="col" className="px-4 py-3 text-left font-medium">Dossier</th>
                      <th scope="col" className="px-4 py-3 text-left font-medium">Travail</th>
                      <th scope="col" className="px-4 py-3 text-right font-medium">Activité</th>
                    </tr>
                  </thead>
                  <tbody>
                    {recent.map((s) => (
                      <tr key={s.id} className="[&>td]:rule-t hover:bg-hover cursor-default" onClick={() => p.onSelectSession(s)}>
                        <td className="px-4 py-3 max-w-0 w-1/2">
                          <span className="flex items-center gap-2 min-w-0">
                            {/* Le titre porte le bouton : la ligne entière reste cliquable à la souris. */}
                            <button className="font-medium truncate text-left" onClick={(e) => (e.stopPropagation(), p.onSelectSession(s))}>
                              {s.title}
                            </button>
                            {s.branch && <span className="pill pill-y shrink-0">Branche</span>}
                          </span>
                        </td>
                        <td className="px-4 py-3 text-muted truncate">{nameOf.get(s.project_id)}</td>
                        <td className="px-4 py-3">{formatWork(s.work_ms) ? <span className="pill pill-g">{formatWork(s.work_ms)}</span> : <span className="text-faint">—</span>}</td>
                        <td className="px-4 py-3 text-right text-muted whitespace-nowrap">{since(s.updated_at)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </section>
          )}
        </div>

        <aside className="flex-[1_1_18rem] max-w-sm flex flex-col gap-4">
          {server && (
            <section className="card p-4 flex flex-col gap-2">
              <div className="flex items-center justify-between mb-1">
                <h2 className="text-base font-semibold">Serveur</h2>
                <span className={`pill ${server.ok ? "pill-g" : "pill-r"}`}>{server.ok ? "Connecté" : "Injoignable"}</span>
              </div>
              <Row label="Moteur">{server.name}</Row>
              <Row label="API">{server.provider === "ollama" ? "Ollama" : "Compatible OpenAI"}</Row>
              <Row label="Adresse">
                <span className="font-mono text-xs" title={server.url}>
                  {server.url.replace(/^https?:\/\//, "")}
                </span>
              </Row>
              <Row label="Slots">{server.slots}</Row>
              <div className="flex items-baseline justify-between pt-3 mt-1 rule-t">
                <span className="text-sm font-medium">Contexte</span>
                <span className="text-xl font-semibold tracking-tight">{formatTokens(server.contextWindow)}</span>
              </div>
              {/* À 8 px des bords : `md` dans la carte `xl`. */}
              <div className="-mx-2 -mb-2 mt-2 flex flex-col gap-2">
                <button className="btn btn-primary" disabled={server.checking} onClick={p.onTestServer}>
                  {server.checking ? <Spinner /> : server.ok ? <Check /> : <Refresh />}
                  Tester la connexion
                </button>
                <button className="btn" onClick={p.onOpenModels}>
                  Réglages des modèles
                </button>
              </div>
            </section>
          )}
          {/* Touches à 12 px du bord droit : `sm` dans la carte `xl`. */}
          <section className="card pt-4 pl-4 pr-3 pb-3 flex flex-col gap-2">
            <h2 className="text-base font-semibold mb-1">Raccourcis</h2>
            {[
              ["Palette de commandes", `${MOD}K`],
              ["Nouvelle session", `${MOD}N`],
              ["Réglages", `${MOD},`],
              ["Modifier le dernier message", "↑"],
              ["Afficher le terminal", "Ctrl+`"],
              // MOD vaut « Ctrl+ » hors Mac : « Ctrl++ » se lirait mal.
              ["Agrandir ou réduire", isMac ? "⌘+ ⌘−" : "Ctrl + / −"],
            ].map(([label, key]) => (
              <div key={label} className="flex items-center justify-between h-8 text-sm">
                <span>{label}</span>
                <Kbd>{key}</Kbd>
              </div>
            ))}
          </section>
        </aside>
      </div>
    </div>
  );
}
