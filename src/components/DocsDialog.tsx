import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { follow } from "../backend";
import { api, type DocHit, type IndexProgress, type IndexStatus, type Project, type Settings } from "../api";
import { Book, FileIcon, Folder, Plus, Search, Spinner, Trash } from "./icons";
import { Dialog } from "./Dialog";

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

  const fail = (e: unknown) => setError(String(e));
  const refresh = () => api.indexStatus(project.id).then(setStatus, fail);

  useEffect(() => {
    refresh();
    api.indexRunning(project.id).then(setRunning, fail);
    const stop = follow<IndexProgress>("index", (payload) => {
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
      stop();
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
    await changeSources(api.addDocSource(project.id, picked));
  }

  async function changeSources(change: Promise<void>) {
    try {
      await change;
    } catch (e) {
      return fail(e);
    }
    await refresh();
    reindex();
  }

  const removeSource = (path: string) => changeSources(api.removeDocSource(project.id, path));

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
    <Dialog title={`Documents de ${project.name}`} icon={<Book />} onClose={onClose}>
        {/* Marge de 8 : les contrôles et blocs arrondis `md` tiennent dans le dialogue `xl` ; le texte a 8 de plus. */}
        <div className="p-2 space-y-6 overflow-y-auto">
          <p className="px-2 pt-2 text-xs text-muted leading-5">
            Willy indexe les fichiers texte, PDF et DOCX de ce dossier et des sources ajoutées. L'agent y cherche avec
            l'outil <span className="font-mono text-fg">search_docs</span> au lieu de tout charger dans le contexte.{" "}
            {semantic ? (
              <>
                Recherche par mots et par le sens (modèle <span className="font-mono text-fg">{embedModel}</span>).
              </>
            ) : (
              <>Recherche par mots seulement : choisis un modèle dans Réglages → Modèles → « Recherche par le sens » pour chercher aussi par le sens.</>
            )}
          </p>

          <section className="rounded-xl frame bg-panel p-2">
            <div className="flex items-center gap-4 pl-2 text-xs">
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
              <button disabled={running} onClick={reindex} className="ml-auto btn btn-primary">
                {running ? "Indexation…" : status?.indexed_at ? "Mettre à jour" : "Indexer"}
              </button>
            </div>
            <div className="mt-2 px-2 pb-1 text-xs text-faint">
              {running && progress ? (
                <span className="flex items-center gap-2">
                  <Spinner className="size-4" />
                  {PHASES[progress.phase] ?? progress.phase}
                  {progress.total > 0 && ` ${progress.done}/${progress.total}`}
                  {progress.current && <span className="font-mono truncate">{progress.current}</span>}
                </span>
              ) : (
                <>Dernière indexation : {when(status?.indexed_at ?? null)}. Seuls les fichiers modifiés sont relus.</>
              )}
            </div>
            {(error || status?.embed_error) && (
              <div className="mt-2 px-2 pb-1 text-xs text-bad">{error ?? `Embeddings : ${status?.embed_error}`}</div>
            )}
          </section>

          <section>
            <h3 className="label px-2 mb-2">Sources</h3>
            <div className="space-y-1">
              <div className="flex items-center gap-2 px-3 h-8 rounded-md bg-raised text-xs">
                <Folder className="text-link/80" />
                <span className="font-mono truncate">{project.path}</span>
                <span className="ml-auto text-faint text-xs">dossier du projet</span>
              </div>
              {status?.sources.map((s) => (
                <div key={s} className="group flex items-center gap-2 pl-3 pr-1 h-8 rounded-md bg-raised text-xs">
                  {s.match(/\.[a-z0-9]+$/i) ? <FileIcon /> : <Folder className="text-link/80" />}
                  <span className="font-mono truncate">{s}</span>
                  <button
                    className="ml-auto btn-icon btn-icon-sm hover:text-bad"
                    title="Retirer cette source"
                    aria-label="Retirer cette source"
                    onClick={() => removeSource(s)}
                  >
                    <Trash />
                  </button>
                </div>
              ))}
            </div>
            <div className="flex gap-2 mt-2">
              <button onClick={() => addSource(true)} className="btn">
                <Plus /> Dossier
              </button>
              <button onClick={() => addSource(false)} className="btn">
                <Plus /> Fichier
              </button>
            </div>
          </section>

          <section>
            <h3 className="label px-2 mb-2">Tester une recherche</h3>
            <div className="flex gap-2">
              <input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && search()}
                placeholder="Ce que l'agent chercherait…"
                className="field flex-1"
              />
              <button onClick={search} className="btn px-2" title="Chercher" aria-label="Chercher">
                {searching ? <Spinner /> : <Search />}
              </button>
            </div>
            {hits && (
              <div className="mt-3 space-y-2">
                {hits.length === 0 && <div className="px-2 text-xs text-faint">Aucun résultat.</div>}
                {hits.map((h, i) => (
                  <div key={i} className="rounded-md frame p-3">
                    <div className="flex items-center gap-2 text-xs mb-1">
                      <span className="font-mono text-fg truncate">{h.path}</span>
                      <span className="text-faint">extrait {h.chunk + 1}</span>
                      <span className="ml-auto h-5 inline-flex items-center px-2 bg-raised text-xs text-muted">{h.via}</span>
                    </div>
                    <div className="selectable text-xs text-muted whitespace-pre-wrap line-clamp-5">{h.text}</div>
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>
    </Dialog>
  );
}
