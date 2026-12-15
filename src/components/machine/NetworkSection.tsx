// Réglages → Réseau : l'interrupteur Internet de la machine, et le journal de ce qu'elle a
// demandé (domaines, par heure et par conversation), tenu par le proxy de l'app.
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { SectionTitle, field } from "../settings/fields";
import { byHour, hourLabel, machineApi, type MachineStatus, type NetworkRow } from "./machineApi";

const PERIODS = [
  { hours: 1, label: "Dernière heure" },
  { hours: 24, label: "24 dernières heures" },
  { hours: 24 * 7, label: "7 derniers jours" },
];
/** Filtre « toutes les conversations » ; une conversation absente du journal se note "". */
const ALL = "*";

export function NetworkSection() {
  const [status, setStatus] = useState<MachineStatus | null>(null);
  const [rows, setRows] = useState<NetworkRow[]>([]);
  const [hours, setHours] = useState(24);
  const [session, setSession] = useState(ALL);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    const refresh = () => machineApi.status().then(setStatus, (e) => setFailure(String(e)));
    refresh();
    const un = listen("machine", refresh);
    return () => {
      un.then((f) => f());
    };
  }, []);
  useEffect(() => {
    const read = () => machineApi.network(hours).then(setRows, (e) => setFailure(String(e)));
    read();
    // Le journal grandit sans signal : relu de temps en temps (il peut peser quelques Mo).
    const timer = setInterval(read, 15000);
    return () => clearInterval(timer);
  }, [hours]);

  if (!status) return null;
  const on = status.config.internet;
  const sessions = new Map<string, string>();
  for (const r of rows) sessions.set(r.session ?? "", r.title ?? (r.session ? "Conversation supprimée" : "Hors conversation"));
  const shown = session === ALL ? rows : rows.filter((r) => (r.session ?? "") === session);
  const toggle = () => {
    setFailure(null);
    machineApi.setInternet(!on).catch((e) => setFailure(String(e)));
  };

  return (
    <>
      <section className="space-y-3">
        <SectionTitle hint="Couper Internet débranche la carte réseau de la machine et ferme le proxy de l'app. Sans Internet, Willy peut te demander de le rebrancher, en disant pourquoi.">
          Internet
        </SectionTitle>
        <div className="flex items-center gap-3 rounded-lg border border-line bg-panel px-3 py-3">
          <span className={`mark ${on ? "bg-ok" : "bg-faint"}`} aria-hidden="true" />
          <span className="flex-1 text-sm">{on ? "Branché" : "Coupé"}</span>
          <button className={`btn btn-sm ${on ? "" : "btn-primary"}`} onClick={toggle}>
            {on ? "Couper Internet" : "Rebrancher Internet"}
          </button>
        </div>
        {failure && <p className="text-xs text-bad leading-5 selectable">{failure}</p>}
      </section>

      <section className="space-y-3">
        <SectionTitle hint="Les domaines que la machine a demandés, par le proxy de l'app : on voit le domaine, pas le contenu. L'agent est administrateur de sa machine : il pourrait se passer du proxy tant qu'Internet est branché.">
          Journal
        </SectionTitle>
        <div className="flex gap-2">
          <select className={field} value={hours} onChange={(e) => setHours(Number(e.target.value))} aria-label="Période">
            {PERIODS.map((p) => (
              <option key={p.hours} value={p.hours}>
                {p.label}
              </option>
            ))}
          </select>
          <select className={field} value={session} onChange={(e) => setSession(e.target.value)} aria-label="Conversation">
            <option value={ALL}>Toutes les conversations</option>
            {[...sessions].map(([id, title]) => (
              <option key={id} value={id}>
                {title}
              </option>
            ))}
          </select>
        </div>
        {shown.length === 0 ? (
          <p className="text-xs text-faint">Rien sur cette période.</p>
        ) : (
          <div className="space-y-3">
            {byHour(shown).map(([hour, group]) => (
              <div key={hour} className="space-y-1">
                <div className="text-xs text-muted">{hourLabel(hour)}</div>
                <ul className="rounded-lg overflow-hidden border border-line divide-y divide-line">
                  {group.map((r) => (
                    <li key={`${r.host} ${r.session}`} className="flex items-center gap-3 px-3 py-1 text-sm">
                      <span className="flex-1 min-w-0 truncate font-mono text-xs selectable">{r.host}</span>
                      {session === ALL && (
                        <span className="max-w-[40%] truncate text-xs text-faint">{sessions.get(r.session ?? "")}</span>
                      )}
                      {r.blocked > 0 && <span className="text-xs text-bad">{r.blocked} refusée{r.blocked > 1 ? "s" : ""}</span>}
                      <span className="w-12 text-right font-mono text-xs text-muted">{r.requests}</span>
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </div>
        )}
      </section>
    </>
  );
}
