import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, type Project, type Session } from "../api";
import { fold } from "../mentions";
import { ago } from "../time";
import { Branch, Chat, FileIcon, Room, Search } from "./icons";
import { Kbd } from "./Kbd";

export interface PaletteAction {
  id: string;
  label: string;
  icon: ReactNode;
  hint?: string;
  /** Passage trouvé dans la conversation, à la suite du titre. */
  detail?: string;
  /** Intertitre de la liste (rempli par la palette). */
  group?: string;
  run: () => void;
}

interface Props {
  projects: Project[];
  sessions: Record<string, Session[]>;
  /** La dernière session ouverte : c'est dans son dossier qu'on cherche les fichiers. */
  activeSession: string | null;
  /** Celle qui est à l'écran, qu'il est inutile de proposer. */
  shownSession: string | null;
  actions: PaletteAction[];
  onSelectSession: (s: Session) => void;
  /** Ouvrir dans l'éditeur un fichier de la session affichée. */
  onOpenFile: (path: string) => void;
  onClose: () => void;
}

/** Tous les mots de la recherche doivent apparaître. */
function matches(query: string, ...fields: string[]) {
  const hay = fold(fields.join(" "));
  return fold(query)
    .split(/\s+/)
    .filter(Boolean)
    .every((w) => hay.includes(w));
}

/** Ce qui est cherché un instant après la dernière frappe, pas à chacune. */
function useDeferredSearch<T>(query: string, min: number, search: ((q: string) => Promise<T[]>) | null) {
  const [found, setFound] = useState<T[]>([]);
  const run = useRef(search);
  run.current = search;
  const on = !!search;
  useEffect(() => {
    if (!on || query.trim().length < min) {
      setFound([]);
      return;
    }
    let stale = false;
    const timer = setTimeout(() => run.current?.(query.trim()).then((r) => !stale && setFound(r), () => {}), 200);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [query, min, on]);
  return found;
}

/** ⌘K : aller à une session, ouvrir un fichier ou lancer une action, au clavier. */
export function CommandPalette({ projects, sessions, activeSession, shownSession, actions, onSelectSession, onOpenFile, onClose }: Props) {
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);

  useEffect(() => input.current?.focus(), []);

  const hits = useDeferredSearch(query, 3, api.searchMessages);
  const files = useDeferredSearch(query, 2, activeSession ? (q) => api.findFiles(activeSession, q) : null);

  const items = useMemo(() => {
    const names = new Map(projects.map((p) => [p.id, p.name]));
    const all = Object.values(sessions)
      .flat()
      .filter((s) => s.id !== shownSession)
      .sort((a, b) => b.updated_at - a.updated_at);
    const found = all
      .filter((s) => matches(query, s.title, names.get(s.project_id) ?? "", s.branch ?? ""))
      .slice(0, 30)
      .map(
        (s): PaletteAction => ({
          id: s.id,
          label: s.title,
          icon: s.room ? <Room /> : s.branch ? <Branch /> : <Chat />,
          hint: `${names.get(s.project_id) ?? ""} · ${ago(s.updated_at)}`,
          run: () => onSelectSession(s),
        }),
      );
    const acts = actions.filter((a) => matches(query, a.label));
    // Les sessions qui en parlent sans le dire dans leur titre.
    const inText = hits.flatMap((h): PaletteAction[] => {
      const s = all.find((s) => s.id === h.session_id);
      if (!s || found.some((f) => f.id === s.id)) return [];
      return [{ id: `text-${s.id}`, label: s.title, icon: <Search />, detail: h.snippet, run: () => onSelectSession(s) }];
    });
    const toEdit = files.slice(0, 8).map(
      (f): PaletteAction => ({ id: `file-${f}`, label: f, icon: <FileIcon />, hint: "Modifier", run: () => onOpenFile(f) }),
    );
    const tag = (list: PaletteAction[], group: string) => list.map((a) => ({ ...a, group }));
    const S = tag(found, "Sessions");
    const A = tag(acts, "Actions");
    // Sans recherche : les actions d'abord, puis les sessions récentes.
    return query.trim() ? [...S, ...A, ...tag(toEdit, "Fichiers"), ...tag(inText, "Passages")] : [...A, ...S];
  }, [query, projects, sessions, shownSession, actions, hits, files]);

  useEffect(() => setSelected(0), [query]);
  useEffect(() => {
    list.current?.querySelector(`[data-index="${selected}"]`)?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  function run(i: number) {
    const it = items[i];
    if (!it) return;
    onClose();
    it.run();
  }

  return (
    <div className="fixed inset-0 z-50 bg-black/40 flex justify-center pt-[15vh]" onMouseDown={onClose}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Palette de commandes"
        className="w-full max-w-2xl h-fit max-h-[60vh] flex flex-col rounded-xl ring ring-edge bg-bg shadow-2xl overflow-hidden"
        onMouseDown={(e) => e.stopPropagation()}
      >
        {/* Arrondis imbriqués (palette `xl`) : entrées `md`, à 8 px des bords. */}
        <div className="flex items-center gap-3 pl-4 pr-2 h-12 shrink-0 rule-b">
          <Search className="text-faint size-5" />
          <input
            ref={input}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Chercher une session, un fichier, un passage ou une action…"
            aria-label="Chercher une session, un fichier, un passage ou une action"
            role="combobox"
            aria-expanded="true"
            aria-controls="palette"
            aria-activedescendant={items.length > 0 ? `palette-${selected}` : undefined}
            className="flex-1 bg-transparent outline-none focus-visible:shadow-none focus-visible:outline-none text-base placeholder:text-faint"
            onKeyDown={(e) => {
              if (e.key === "ArrowDown") {
                e.preventDefault();
                setSelected((s) => Math.min(s + 1, items.length - 1));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setSelected((s) => Math.max(s - 1, 0));
              } else if (e.key === "Enter") {
                e.preventDefault();
                run(selected);
              } else if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              }
            }}
          />
          <Kbd className="h-6">Échap</Kbd>
        </div>
        <div ref={list} id="palette" role="listbox" aria-label="Résultats" className="overflow-y-auto p-2">
          {items.length === 0 && <div className="px-3 py-3 text-sm text-faint">Aucun résultat.</div>}
          {items.map((it, i) => (
            <div key={it.id}>
              {it.group && it.group !== items[i - 1]?.group && <div className="label px-3 pt-3 pb-2">{it.group}</div>}
              <button
                id={`palette-${i}`}
                data-index={i}
                onMouseEnter={() => setSelected(i)}
                onClick={() => run(i)}
                role="option"
                aria-selected={i === selected}
                tabIndex={-1}
                className={`w-full flex items-center gap-3 px-2 h-12 rounded-md text-left text-sm ${
                  i === selected ? "bg-accent-soft shadow-[inset_0_0_0_1px_var(--color-accent-line)] font-medium" : ""
                }`}
              >
                <span className={`tile size-8 rounded-sm ${i === selected ? "bg-accent text-accent-fg" : ""}`}>{it.icon}</span>
                <span className={it.detail ? "shrink-0 max-w-48 truncate" : "flex-1 truncate"}>{it.label}</span>
                {it.detail && <span className="flex-1 min-w-0 truncate text-faint font-normal">{it.detail}</span>}
                {it.hint && <span className="ml-auto shrink-0 text-xs text-faint font-mono font-normal">{it.hint}</span>}
              </button>
            </div>
          ))}
        </div>
        <div className="h-12 shrink-0 flex items-center gap-6 px-3 rule-t bg-panel text-xs text-muted">
          <span className="flex items-center gap-2">
            <Kbd>↑↓</Kbd> naviguer
          </span>
          <span className="flex items-center gap-2">
            <Kbd>↵</Kbd> ouvrir
          </span>
        </div>
      </div>
    </div>
  );
}
