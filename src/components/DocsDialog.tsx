import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { api, type DocHit, type IndexProgress, type IndexStatus, type Project, type Settings } from "../api";
import { Book, Cross, FileIcon, Folder, Plus, Search, Spinner, Trash } from "./icons";

function when(ms: number | null) {
  if (!ms) return "jamais";
  return new Date(ms).toLocaleString("fr-FR", { dateStyle: "short", timeStyle: "short" });
}

const PHASES: Record<string, string> = {
  scan: "Recherche des fichiers…",
  read: "Lecture",
  embed: "Calcul des embeddings",
};

export function DocsDialog({ project, settings, onClose }: { project: Project; settings: Settings; onClose: () => void }) {
  const [status, setStatus] = useState<IndexStatus | null>(null);
  const [progress, setProgress] = useState<IndexProgress | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<DocHit[] | null>(null);
  const [searching, setSearching] = useState(false);

  const refresh = () => api.indexStatus(project.id).then(setStatus);

  useEffect(() => {
    refresh();
    api.indexRunning(project.id).then(setRunning);
    const un = listen<IndexProgress>("index", ({ payload }) => {
      if (payload.project_id !== project.id) return;
      if (payload.phase === "done") {
        setRunning(false);
        setProgress(null);
        refresh();
      } else if (payload.phase.startsWith("error:")) {
        setRunning(false);
        setProgress(null);
        setError(payload.phase.slice(6));
        refresh();
      } else {
        setRunning(true);
        setProgress(payload);
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [project.id]);

  async function reindex() {
    setError(null);
    try {
      await api.indexProject(project.id);
      setRunning(true);
    } catch (e) {
      setError(String(e));
    }
  }

  async function addSource(directory: boolean) {
    const picked = await open({ directory, multiple: false });
    if (!picked || Array.isArray(picked)) return;
    await api.addDocSource(project.id, picked);
    await refresh();
    reindex();
  }

  async function removeSource(path: string) {
    await api.removeDocSource(project.id, path);
    await refresh();
    reindex();
  }

  async function search() {
    if (!query.trim()) return;
    setSearching(true);
    try {
      setHits(await api.searchDocs(project.id, query));
    } catch (e) {
      setError(String(e));
    }
    setSearching(false);
  }

  const embedModel = settings.roles.embed.model.trim();
  const semantic = embedModel !== "";

  return (
    <div className="fixed inset-0 z-50 bg-black/60 flex items-center justify-center p-8" onMouseDown={onClose}>
      <div
        className="w-160 max-h-[88vh] flex flex-col rounded-lg bg-bg border border-line shadow-2xl"
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2 px-3 py-2 border-b border-line">
          <Book className="text-muted" />
          <h2 className="text-sm font-medium tracking-tight">Documents de {project.name}</h2>
          <button className="ml-auto text-muted hover:text-fg" onClick={onClose}>
            <Cross />
          </button>
        </div>

        <div className="p-4 space-y-4 overflow-y-auto">
          <p className="text-xs text-muted leading-5">
            Willy indexe les fichiers texte, PDF et DOCX de ce dossier et des sources ajoutées. L'agent y cherche avec
            l'outil <span className="font-mono text-fg">search_docs</span> au lieu de tout charger dans le contexte.{" "}
            {semantic ? (
              <>
                Recherche par mots et par le sens (modèle <span className="font-mono text-fg">{embedModel}</span>).
              </>
            ) : (
              <>Recherche par mots seulement : ajoute un modèle d'embeddings dans les réglages pour chercher aussi par le sens.</>
            )}
          </p>

          <section className="rounded-lg border border-line bg-bg/50 p-4">
            <div className="flex items-center gap-4 text-xs">
              {status && (
                <>
                  <span>
                    <b>{status.files}</b> <span className="text-muted">fichiers</span>
                  </span>
                  <span>
                    <b>{status.chunks}</b> <span className="text-muted">extraits</span>
                  </span>
                  {semantic && (
                    <span>
                      <b>{status.embedded}</b> <span className="text-muted">avec embeddings</span>
                    </span>
                  )}
                  {status.errors > 0 && <span className="text-warn">{status.errors} illisibles</span>}
                </>
              )}
              <button
                disabled={running}
                onClick={reindex}
                className="ml-auto h-7 px-3 rounded bg-fg text-bg text-xs font-medium disabled:opacity-50 hover:opacity-90"
              >
                {running ? "Indexation…" : status?.indexed_at ? "Mettre à jour" : "Indexer"}
              </button>
            </div>
            <div className="mt-2 text-xs text-faint">
              {running && progress ? (
                <span className="flex items-center gap-2">
                  <Spinner className="w-4 h-4" />
                  {PHASES[progress.phase] ?? progress.phase}
                  {progress.total > 0 && ` ${progress.done}/${progress.total}`}
                  {progress.current && <span className="font-mono truncate">{progress.current}</span>}
                </span>
              ) : (
                <>Dernière indexation : {when(status?.indexed_at ?? null)}. Seuls les fichiers modifiés sont relus.</>
              )}
            </div>
            {(error || status?.embed_error) && (
              <div className="mt-2 text-xs text-bad">{error ?? `Embeddings : ${status?.embed_error}`}</div>
            )}
          </section>

          <section>
            <div className="text-xs text-muted mb-2">Sources</div>
            <div className="space-y-1">
              <div className="flex items-center gap-2 px-3 py-2 rounded bg-raised text-xs">
                <Folder className="text-link/80" />
                <span className="font-mono truncate">{project.path}</span>
                <span className="ml-auto text-faint text-xs">dossier du projet</span>
              </div>
              {status?.sources.map((s) => (
                <div key={s} className="group flex items-center gap-2 px-3 py-2 rounded bg-raised text-xs">
                  {s.match(/\.[a-z0-9]+$/i) ? <FileIcon /> : <Folder className="text-link/80" />}
                  <span className="font-mono truncate">{s}</span>
                  <button className="ml-auto text-faint hover:text-bad" onClick={() => removeSource(s)}>
                    <Trash className="w-4 h-4" />
                  </button>
                </div>
              ))}
            </div>
            <div className="flex gap-2 mt-2">
              <button
                onClick={() => addSource(true)}
                className="flex items-center gap-2 h-7 px-3 rounded border border-line text-xs text-muted hover:text-fg"
              >
                <Plus className="w-4 h-4" /> Dossier
              </button>
              <button
                onClick={() => addSource(false)}
                className="flex items-center gap-2 h-7 px-3 rounded border border-line text-xs text-muted hover:text-fg"
              >
                <Plus className="w-4 h-4" /> Fichier
              </button>
            </div>
          </section>

          <section>
            <div className="text-xs text-muted mb-2">Tester une recherche</div>
            <div className="flex gap-2">
              <input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && search()}
                placeholder="Ce que l'agent chercherait…"
                className="flex-1 h-7 bg-bg border border-line rounded px-3 text-xs outline-none focus:border-faint"
              />
              <button onClick={search} className="size-8 flex items-center justify-center rounded bg-raised border border-line text-muted hover:text-fg">
                {searching ? <Spinner /> : <Search />}
              </button>
            </div>
            {hits && (
              <div className="mt-3 space-y-2">
                {hits.length === 0 && <div className="text-xs text-faint">Aucun résultat.</div>}
                {hits.map((h, i) => (
                  <div key={i} className="rounded border border-line p-3">
                    <div className="flex items-center gap-2 text-xs mb-1">
                      <span className="font-mono text-fg truncate">{h.path}</span>
                      <span className="text-faint">extrait {h.chunk + 1}</span>
                      <span className="ml-auto text-xs px-2 rounded bg-raised text-muted">{h.via}</span>
                    </div>
                    <div className="selectable text-xs text-muted whitespace-pre-wrap line-clamp-5">{h.text}</div>
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>
      </div>
    </div>
  );
}
