import { useEffect, useState } from "react";
import { api, type Changes, type Session } from "../api";
import { changeTotals } from "../diff";
import { formatWork } from "../time";
import { SpeakerBadge, type Speaker } from "../speaker";
import { Dialog } from "./Dialog";
import { Columns, Diff, Refresh, Spinner } from "./icons";

/**
 * Les sessions d'une comparaison côte à côte : qui a fait quoi, en combien de temps, et le choix
 * de celle dont on garde le travail.
 */
export function CompareDialog(p: {
  /** Les sessions lancées ensemble sur la même demande. */
  sessions: Session[];
  /** Session ouverte derrière la fenêtre. */
  activeId: string;
  running: Set<string>;
  waiting: Set<string>;
  /** Qui mène cette session. */
  speakerOf: (s: Session) => Speaker;
  onOpen: (s: Session) => void;
  onDiff: (s: Session) => void;
  onKeep: (s: Session) => void;
  onClose: () => void;
}) {
  const [changes, setChanges] = useState<Record<string, Changes | null>>({});
  const [loading, setLoading] = useState(true);
  const ids = p.sessions.map((s) => s.id).join(" ");
  // Relu quand un tour se termine : le travail d'un bot vient de changer.
  const busy = p.sessions.filter((s) => p.running.has(s.id)).length;

  async function load() {
    setLoading(true);
    const all = await Promise.all(p.sessions.map((s) => api.sessionChanges(s.id).catch(() => null)));
    setChanges(Object.fromEntries(p.sessions.map((s, i) => [s.id, all[i]])));
    setLoading(false);
  }
  useEffect(() => {
    load();
  }, [ids, busy]);

  return (
    <Dialog
      title="Comparer les bots"
      icon={<Columns />}
      size="w-184 max-h-[88vh]"
      actions={
        <button className="btn-icon" title="Relire les modifications" aria-label="Relire les modifications" onClick={load}>
          {loading ? <Spinner /> : <Refresh />}
        </button>
      }
      onClose={p.onClose}
    >
      <div className="overflow-y-auto">
        {p.sessions.map((s) => {
          const speaker = p.speakerOf(s);
          const total = changeTotals(changes[s.id]);
          const working = p.running.has(s.id);
          return (
            <div key={s.id} className="flex items-center gap-3 px-4 py-3 rule-b last:shadow-none">
              <SpeakerBadge speaker={speaker} />
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2 text-sm font-medium">
                  <span className="truncate">{speaker.name}</span>
                  {s.id === p.activeId && <span className="text-xs font-normal text-faint">ouverte</span>}
                </div>
                <div className="flex items-center gap-3 text-xs text-muted mt-1">
                  {working ? (
                    <span className="flex items-center gap-1">
                      <Spinner /> Au travail
                    </span>
                  ) : p.waiting.has(s.id) ? (
                    <span className="text-warn">Attend ton accord</span>
                  ) : (
                    <span>A terminé</span>
                  )}
                  {total.files > 0 ? (
                    <span>
                      {total.files} fichier{total.files > 1 ? "s" : ""} <span className="font-mono text-ok">+{total.added}</span>{" "}
                      <span className="font-mono text-bad">−{total.removed}</span>
                    </span>
                  ) : (
                    <span className="text-faint">Aucune modification</span>
                  )}
                  {formatWork(s.work_ms) && <span className="font-mono text-faint">{formatWork(s.work_ms)}</span>}
                  <span className="font-mono text-faint truncate">{s.branch}</span>
                </div>
              </div>
              <button className="btn" onClick={() => p.onOpen(s)}>
                Ouvrir
              </button>
              <button className="btn" disabled={total.files === 0} onClick={() => p.onDiff(s)}>
                <Diff /> Diff
              </button>
              <button
                className="btn btn-primary"
                disabled={working || (total.files === 0 && !changes[s.id]?.commits)}
                title={`Fusionner ${s.branch} dans la branche courante du projet`}
                onClick={() => p.onKeep(s)}
              >
                Garder
              </button>
            </div>
          );
        })}
      </div>
    </Dialog>
  );
}
