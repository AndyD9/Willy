import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, type Project, type Session } from "../api";
import { Branch, Chat, Search } from "./icons";
import { Kbd } from "./Kbd";

export interface PaletteAction {
  id: string;
  label: string;
  icon: ReactNode;
  hint?: string;
  /** Passage trouvé dans la conversation, à la suite du titre. */
  detail?: string;
  run: () => void;
}

interface Props {
  projects: Project[];
  sessions: Record<string, Session[]>;
  activeSession: string | null;
  actions: PaletteAction[];
  onSelectSession: (s: Session) => void;
  onClose: () => void;
}

/** Minuscules sans accents, pour chercher « reglages » comme « Réglages ». */
const norm = (s: string) =>
  s
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();

/** Tous les mots de la recherche doivent apparaître. */
function matches(query: string, ...fields: string[]) {
  const hay = norm(fields.join(" "));
  return norm(query)
    .split(/\s+/)
    .filter(Boolean)
    .every((w) => hay.includes(w));
}

function ago(ms: number) {
  const s = (Date.now() - ms) / 1000;
  if (s < 3600) return `${Math.max(1, Math.floor(s / 60))} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} j`;
}

/** ⌘K : aller à une session ou lancer une action, au clavier. */
export function CommandPalette({ projects, sessions, activeSession, actions, onSelectSession, onClose }: Props) {
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);

  useEffect(() => input.current?.focus(), []);

  // Recherche dans le texte des conversations, un instant après la dernière frappe.
  const [hits, setHits] = useState<{ session_id: string; snippet: string }[]>([]);
  useEffect(() => {
    if (query.trim().length < 3) {
      setHits([]);
      return;
    }
    let stale = false;
    const timer = setTimeout(() => api.searchMessages(query).then((h) => !stale && setHits(h), () => {}), 200);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [query]);

  const items = useMemo(() => {
    const names = new Map(projects.map((p) => [p.id, p.name]));
    const all = Object.values(sessions)
      .flat()
      .filter((s) => s.id !== activeSession)
      .sort((a, b) => b.updated_at - a.updated_at);
    const found = all
      .filter((s) => matches(query, s.title, names.get(s.project_id) ?? "", s.branch ?? ""))
      .slice(0, 30)
      .map(
        (s): PaletteAction => ({
          id: s.id,
          label: s.title,
          icon: s.branch ? <Branch className="text-link" /> : <Chat className="text-faint" />,
          hint: `${names.get(s.project_id) ?? ""} · ${ago(s.updated_at)}`,
          run: () => onSelectSession(s),
        }),
      );
    const acts = actions.filter((a) => matches(query, a.label));
    // Les sessions qui en parlent sans le dire dans leur titre.
    const inText = hits.flatMap((h): PaletteAction[] => {
      const s = all.find((s) => s.id === h.session_id);
      if (!s || found.some((f) => f.id === s.id)) return [];
      return [{ id: `text-${s.id}`, label: s.title, icon: <Search className="text-faint" />, detail: h.snippet, run: () => onSelectSession(s) }];
    });
    // Sans recherche : les actions d'abord, puis les sessions récentes.
    return query.trim() ? [...found, ...inText, ...acts] : [...acts, ...found];
  }, [query, projects, sessions, activeSession, actions, hits]);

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
        className="w-full max-w-xl h-fit max-h-[60vh] flex flex-col menu overflow-hidden"
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2 px-4 h-12 border-b border-line">
          <Search className="text-faint" />
          <input
            ref={input}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Chercher une session, un passage ou une action…"
            aria-label="Chercher une session, un passage ou une action"
            className="flex-1 bg-transparent outline-none focus-visible:shadow-none focus-visible:outline-none text-sm placeholder:text-faint"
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
          <Kbd>Échap</Kbd>
        </div>
        <div ref={list} role="listbox" className="overflow-y-auto p-1">
          {items.length === 0 && <div className="px-4 py-3 text-xs text-faint">Aucun résultat.</div>}
          {items.map((it, i) => (
            <button
              key={it.id}
              data-index={i}
              onMouseEnter={() => setSelected(i)}
              onClick={() => run(i)}
              role="option"
              aria-selected={i === selected}
              tabIndex={-1}
              className={`w-full flex items-center gap-3 px-3 h-8 text-left text-xs ${
                i === selected ? "bg-hover text-fg" : "text-muted"
              }`}
            >
              <span className="text-muted">{it.icon}</span>
              <span className={it.detail ? "shrink-0 max-w-48 truncate" : "truncate"}>{it.label}</span>
              {it.detail && <span className="flex-1 min-w-0 truncate text-faint">{it.detail}</span>}
              {it.hint && <span className="ml-auto shrink-0 text-faint font-mono">{it.hint}</span>}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
