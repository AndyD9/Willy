// « Système » : ce que Willy règle sur le poste, pour travailler sans quelqu'un devant.
import { useEffect, useState } from "react";
import { api, type Settings, type SystemStatus } from "../../api";
import { isMac } from "../Kbd";
import { Group, Note, Row, Toggle } from "./fields";

export function SystemSection({ settings: s, onChange }: { settings: Settings; onChange: (patch: Partial<Settings>) => void }) {
  const [status, setStatus] = useState<SystemStatus | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const read = () => api.systemStatus().then(setStatus, (e) => setFailure(String(e)));
  useEffect(() => void read(), []);

  async function setOpenAtLogin(on: boolean) {
    setFailure(null);
    await api.setOpenAtLogin(on).catch((e) => setFailure(String(e)));
    await read();
  }

  return (
    <Group title={isMac ? "Ce Mac" : "Cet ordinateur"}>
      {status?.can_keep_awake && (
        <Row
          label="Garder ce Mac éveillé"
          desc="Tant que Willy est ouvert. L'écran peut s'éteindre."
          more="Un Mac qui dort arrête Willy au milieu de son travail et ne répond plus à distance. Un portable s'endort quand même si tu fermes l'écran."
        >
          <Toggle label="Garder ce Mac éveillé" on={s.keep_awake} onChange={(keep_awake) => onChange({ keep_awake })} />
        </Row>
      )}
      {status && (
        <Row
          label="Ouvrir Willy à la connexion"
          desc={status.open_at_login === null ? "Indisponible dans une version de développement." : "Il revient seul après un redémarrage, une fois ta session ouverte."}
        >
          <Toggle
            label="Ouvrir Willy à la connexion"
            on={status.open_at_login === true}
            disabled={status.open_at_login === null}
            onChange={setOpenAtLogin}
          />
        </Row>
      )}
      {failure && <Note tone="bad">{failure}</Note>}
    </Group>
  );
}
