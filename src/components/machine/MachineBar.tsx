// La machine dans une conversation de l'Assistant : son état dans l'en-tête (mémoire, disque,
// réseau), l'écran en direct, et la main que l'utilisateur prend et rend.
import { useEffect, useState } from "react";
import { follow } from "../../backend";
import { machineApi, stateDot, stateLabel, usage, type MachineStats, type MachineStatus } from "./machineApi";

export interface Machine {
  status: MachineStatus | null;
  stats: MachineStats | null;
}

/** État de la machine, suivi par le signal « machine » ; mémoire et disque relus toutes les
 *  5 secondes tant qu'elle est allumée. */
export function useMachine(): Machine {
  const [status, setStatus] = useState<MachineStatus | null>(null);
  const [stats, setStats] = useState<MachineStats | null>(null);
  useEffect(() => {
    const refresh = () => machineApi.status().then(setStatus, () => setStatus(null));
    refresh();
    return follow("machine", refresh);
  }, []);
  const on = status?.state === "running" && status.ready;
  useEffect(() => {
    if (!on) {
      setStats(null);
      return;
    }
    const read = () => machineApi.stats().then(setStats, () => setStats(null));
    read();
    const timer = setInterval(read, 5000);
    return () => clearInterval(timer);
  }, [on]);
  return { status, stats };
}

/** Dans l'en-tête d'une conversation de l'Assistant. */
export function MachineBar({ status: s, stats, onOpenSettings }: { status: MachineStatus; stats: MachineStats | null; onOpenSettings: () => void }) {
  const [failure, setFailure] = useState<string | null>(null);
  const run = (action: () => Promise<unknown>) => {
    setFailure(null);
    action().catch((e) => setFailure(String(e)));
  };
  if (!s.supported) return null;
  const on = s.state === "running" && s.ready;
  return (
    <div className="min-w-0 flex flex-wrap items-center gap-3 text-xs text-muted">
      <span className="flex items-center gap-2" title={failure ?? s.error ?? s.step ?? undefined}>
        <span className={`mark ${failure ? "bg-bad" : stateDot(s)}`} aria-hidden="true" />
        Machine : {stateLabel(s).toLowerCase()}
      </span>
      {on && stats && (
        <>
          <span className="font-mono" title="Mémoire prise dans la machine">
            RAM {usage(stats.mem_used, stats.mem_total)}
          </span>
          <span className="font-mono" title="Disque pris dans la machine">
            Disque {usage(stats.disk_used, stats.disk_total)}
          </span>
        </>
      )}
      {s.state !== "absent" && (
        <button
          className={`btn btn-sm ${s.config.internet ? "" : "text-bad"}`}
          onClick={() => run(() => machineApi.setInternet(!s.config.internet))}
          title={s.config.internet ? "Couper Internet dans la machine (journal : Réglages → Réseau)" : "Rebrancher Internet dans la machine"}
        >
          {s.config.internet ? "Internet" : "Internet coupé"}
        </button>
      )}
      {s.state === "absent" && (
        <button className="btn btn-sm" onClick={onOpenSettings} title="Réglages → Machine">
          La préparer…
        </button>
      )}
      {(s.state === "stopped" || s.state === "error") && (
        <button className="btn btn-sm" onClick={() => run(machineApi.start)} title="Willy l'allume aussi de lui-même quand il en a besoin">
          Allumer
        </button>
      )}
      {s.state === "paused" && (
        <button className="btn btn-sm" onClick={() => run(machineApi.resume)}>
          Reprendre
        </button>
      )}
      {on && (
        <>
          <button className="btn btn-sm" onClick={() => run(machineApi.showScreen)} title="L'écran de la machine en direct, dans une fenêtre">
            Voir l'écran
          </button>
          {!s.control && (
            <button className="btn btn-sm" onClick={() => run(machineApi.takeControl)} title="Ton clavier et ta souris passent à la machine ; Willy attend que tu rendes la main">
              Prendre la main
            </button>
          )}
        </>
      )}
    </div>
  );
}

/** Sous l'en-tête tant que l'utilisateur a la main : ce qu'il a fait, pour Willy, et « Rendre la
 *  main ». Fermer la fenêtre de l'écran rend aussi la main, sans message. */
export function HandBack() {
  const [note, setNote] = useState("");
  const [failed, setFailed] = useState<string | null>(null);
  const give = () =>
    machineApi.giveBack(note).then(
      () => {
        setNote("");
        setFailed(null);
      },
      (e) => setFailed(String(e)),
    );
  return (
    <form
      className="shrink-0 flex items-center gap-3 px-4 py-2 rule-b bg-accent/10"
      onSubmit={(e) => {
        e.preventDefault();
        give();
      }}
    >
      <span className="text-sm shrink-0">Tu as la main sur la machine : Willy attend.</span>
      <input
        className="field flex-1 min-w-0"
        value={note}
        onChange={(e) => setNote(e.target.value)}
        placeholder="Ce que tu as fait, pour Willy (facultatif)"
        aria-label="Ce que tu as fait, pour Willy"
      />
      {failed && <span className="text-xs text-bad">{failed}</span>}
      <button type="submit" className="btn btn-sm btn-primary shrink-0">
        Rendre la main
      </button>
    </form>
  );
}
