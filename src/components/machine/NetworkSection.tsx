// Réglages → Réseau : l'interrupteur Internet de la machine, et le journal de ce qu'elle a
// demandé (domaines, par heure et par conversation), tenu par le proxy de l'app.
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import { Group, Note, Row, Select, Toggle } from "../settings/fields";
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
      <Group title="Accès">
        <Row
          label="Internet dans la machine"
          desc={on ? "Branché." : "Coupé. Willy te demande avant de le rebrancher."}
          more="Couper Internet débranche la carte réseau de la machine et ferme le proxy de l'app. L'agent est administrateur de sa machine : tant qu'Internet est branché, il pourrait se passer du proxy, et donc du journal."
        >
          <Toggle label="Internet dans la machine" on={on} onChange={toggle} />
        </Row>
        {failure && <Note tone="bad">{failure}</Note>}
      </Group>

      <Group
        title="Domaines demandés"
        actions={
          <>
            <Select label="Période" value={String(hours)} onChange={(v) => setHours(Number(v))}>
              {PERIODS.map((p) => (
                <option key={p.hours} value={p.hours}>
                  {p.label}
                </option>
              ))}
            </Select>
            <Select label="Conversation" value={session} onChange={setSession}>
              <option value={ALL}>Toutes les conversations</option>
              {[...sessions].map(([id, title]) => (
                <option key={id} value={id}>
                  {title}
                </option>
              ))}
            </Select>
          </>
        }
      >
        {shown.length === 0 && <Note>Rien sur cette période.</Note>}
        {byHour(shown).map(([hour, group]) => (
          <div key={hour} className="py-2">
            <h3 className="px-4 py-1 text-xs text-faint">{hourLabel(hour)}</h3>
            <ul>
              {group.map((r) => (
                <li key={`${r.host} ${r.session}`} className="flex items-center gap-2 h-8 px-4 text-xs">
                  <span className="flex-1 min-w-0 truncate font-mono selectable">{r.host}</span>
                  {session === ALL && <span className="max-w-2/5 truncate text-faint">{sessions.get(r.session ?? "")}</span>}
                  {r.blocked > 0 && <span className="text-bad">{r.blocked} refusée{r.blocked > 1 ? "s" : ""}</span>}
                  <span className="w-12 text-right font-mono text-muted" title="Requêtes">
                    {r.requests}
                  </span>
                </li>
              ))}
            </ul>
          </div>
        ))}
      </Group>
    </>
  );
}
