import { useEffect, useMemo, useState } from "react";
import { api, type Changes, type Session } from "../api";
import { Branch, Cross, FileIcon, Refresh, Spinner } from "./icons";

interface FileDiff {
  path: string;
  lines: string[];
}

/** Découpe un diff unifié en un bloc par fichier. */
function parseDiff(diff: string): FileDiff[] {
  const files: FileDiff[] = [];
  let cur: FileDiff | null = null;
  for (const line of diff.split("\n")) {
    if (line.startsWith("diff --git ")) {
      const m = / b\/(.+)$/.exec(line);
      cur = { path: m ? m[1] : line, lines: [] };
      files.push(cur);
      continue;
    }
    if (!cur) continue;
    if (line.startsWith("+++ b/")) cur.path = line.slice(6);
    if (/^(index |--- |\+\+\+ |new file mode|deleted file mode|similarity|rename )/.test(line)) continue;
    cur.lines.push(line);
  }
  return files;
}

const STATUS: Record<string, { label: string; cls: string }> = {
  A: { label: "A", cls: "text-ok" },
  "?": { label: "N", cls: "text-ok" },
  M: { label: "M", cls: "text-warn" },
  D: { label: "S", cls: "text-bad" },
  R: { label: "R", cls: "text-link" },
};

export function ChangesDialog({ session, onClose }: { session: Session; onClose: () => void }) {
  const [changes, setChanges] = useState<Changes | null>(null);
  const [diff, setDiff] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  async function load() {
    setLoading(true);
    setError(null);
    try {
      const [c, d] = await Promise.all([api.sessionChanges(session.id), api.sessionDiff(session.id)]);
      setChanges(c);
      setDiff(d);
      if (c && c.files.length && !c.files.some((f) => f.path === selected)) setSelected(c.files[0].path);
    } catch (e) {
      setError(String(e));
    }
    setLoading(false);
  }

  useEffect(() => {
    load();
  }, [session.id]);

  const files = useMemo(() => parseDiff(diff), [diff]);
  const current = files.find((f) => f.path === selected);

  return (
    <div className="fixed inset-0 z-50 bg-black/60 flex items-center justify-center p-8" onMouseDown={onClose}>
      <div
        className="w-full max-w-6xl h-full max-h-[85vh] flex flex-col rounded-lg bg-bg border border-line shadow-2xl overflow-hidden"
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-3 px-5 py-3 border-b border-line">
          <h2 className="text-lg font-medium tracking-tight">Modifications</h2>
          {changes && (
            <span className="flex items-center gap-2 text-xs text-muted font-mono">
              <Branch className="w-4 h-4" />
              {changes.branch}
              <span className="text-faint">
                depuis {session.base ? changes.base : "le dernier commit"}
                {changes.commits > 0 && ` · ${changes.commits} commit${changes.commits > 1 ? "s" : ""}`}
              </span>
            </span>
          )}
          <button className="ml-auto p-1 text-muted hover:text-fg" title="Rafraîchir" onClick={load}>
            {loading ? <Spinner /> : <Refresh />}
          </button>
          <button className="p-1 text-muted hover:text-fg" onClick={onClose}>
            <Cross />
          </button>
        </div>

        {error ? (
          <div className="p-5 text-bad text-sm">{error}</div>
        ) : changes && changes.files.length === 0 ? (
          <div className="flex-1 flex items-center justify-center text-sm text-muted">Aucune modification.</div>
        ) : (
          <div className="flex-1 min-h-0 flex">
            <div className="w-72 shrink-0 border-r border-line overflow-y-auto py-1">
              {changes?.files.map((f) => {
                const st = STATUS[f.status] ?? { label: f.status, cls: "text-muted" };
                return (
                  <button
                    key={f.path}
                    onClick={() => setSelected(f.path)}
                    className={`w-full flex items-center gap-2 px-3 py-2 text-left text-sm ${
                      selected === f.path ? "bg-raised text-fg" : "text-muted hover:bg-hover"
                    }`}
                    title={f.path}
                  >
                    <span className={`w-3 font-mono font-bold ${st.cls}`}>{st.label}</span>
                    <FileIcon className="w-4 h-4" />
                    <span className="flex-1 truncate font-mono">{f.path}</span>
                    <span className="text-xs font-mono text-ok">+{f.added}</span>
                    {f.removed > 0 && <span className="text-xs font-mono text-bad">−{f.removed}</span>}
                  </button>
                );
              })}
            </div>
            <div className="flex-1 min-w-0 overflow-auto bg-bg">
              {current ? (
                <pre className="selectable font-mono text-xs leading-5 py-2">
                  {current.lines.map((l, i) => (
                    <div
                      key={i}
                      className={`px-4 ${
                        l.startsWith("@@")
                          ? "text-link/80 bg-accent/5 mt-2"
                          : l.startsWith("+")
                            ? "bg-ok/10 text-ok"
                            : l.startsWith("-")
                              ? "bg-bad/10 text-bad"
                              : "text-muted"
                      }`}
                    >
                      {l || " "}
                    </div>
                  ))}
                </pre>
              ) : (
                <div className="p-5 text-sm text-faint">Sélectionne un fichier.</div>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
