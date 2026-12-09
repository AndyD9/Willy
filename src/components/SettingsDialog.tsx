import { useEffect, useState } from "react";
import { api, type Role, type RoleName, type Server, type Settings } from "../api";
import { Dialog } from "./Dialog";
import { McpSection } from "./McpSection";
import { ParallelSection, UsefulContextSection } from "./settings/AgentSections";
import { AgentsSection } from "./settings/AgentsSection";
import { RolesSection } from "./settings/RolesSection";
import { ServersSection } from "./settings/ServersSection";
import { SuperviseSection } from "./settings/SuperviseSection";
import {
  detectedContext,
  mainServerId,
  modelOn,
  modelWarnings,
  roleServer,
  takeDetected,
  withoutEmptyAgents,
  withoutServer,
  type Probe,
} from "./settings/logic";

interface Props {
  settings: Settings;
  /** Projet de la session ouverte, pour ses serveurs MCP. */
  projectId: string | null;
  onSave: (s: Settings) => void;
  onClose: () => void;
}

export function SettingsDialog({ settings, projectId, onSave, onClose }: Props) {
  const [s, setS] = useState<Settings>(settings);
  const [probes, setProbes] = useState<Record<string, Probe>>({});

  // Un tour lancé pendant que la fenêtre est ouverte a repris des valeurs sur le serveur :
  // on les suit, pour ne pas les écraser à l'enregistrement.
  useEffect(() => {
    setS((cur) => takeDetected(cur, settings));
  }, [settings]);

  const setServer = (id: string, patch: Partial<Server>) =>
    setS((cur) => ({ ...cur, servers: cur.servers.map((x) => (x.id === id ? { ...x, ...patch } : x)) }));
  const setRole = (name: RoleName, patch: Partial<Role>) =>
    setS((cur) => ({ ...cur, roles: { ...cur.roles, [name]: { ...cur.roles[name], ...patch } } }));
  /** Champs simples des réglages, modifiés d'après l'état de ce rendu. */
  const patch = (p: Partial<Settings>) => setS({ ...s, ...p });

  async function probe(server: Server) {
    setProbes((p) => ({ ...p, [server.id]: { loading: true, error: null, models: p[server.id]?.models ?? [], info: null } }));
    try {
      const models = await api.listModels(server);
      // On reprend la taille du contexte et le nombre de slots que le serveur annonce.
      const info = await api.serverInfo(server, modelOn(s, server.id));
      setProbes((p) => ({
        ...p,
        [server.id]: { loading: false, error: models.length ? null : "Le serveur répond mais n'a aucun modèle.", models, info },
      }));
      setServer(server.id, {
        context_window: detectedContext(info, server.context_window),
        slots: info.slots ?? server.slots,
      });
    } catch (e) {
      setProbes((p) => ({ ...p, [server.id]: { loading: false, error: `Connexion impossible : ${String(e)}`, models: [], info: null } }));
    }
  }

  useEffect(() => {
    settings.servers.forEach(probe);
  }, []);

  function addServer() {
    const server: Server = {
      id: `srv-${Date.now().toString(36)}`,
      name: `Serveur ${s.servers.length + 1}`,
      provider: "openai",
      base_url: "http://localhost:8081/v1",
      api_key: "",
      context_window: 8192,
      slots: 1,
    };
    setS((cur) => ({ ...cur, servers: [...cur.servers, server] }));
    probe(server);
  }

  function removeServer(id: string) {
    setS((cur) => withoutServer(cur, id));
  }

  const mainId = mainServerId(s);
  const serverFor = (r: RoleName) => roleServer(s, r);

  return (
    <Dialog
      title="Réglages"
      size="w-160 max-h-[90vh]"
      onClose={onClose}
      footer={
        <>
          <button className="btn btn-ghost" onClick={onClose}>
            Annuler
          </button>
          <button className="btn btn-primary" onClick={() => onSave(withoutEmptyAgents(s))}>
            Enregistrer
          </button>
        </>
      }
    >
        <div className="p-4 space-y-8 overflow-y-auto">
          <ServersSection
            servers={s.servers}
            probes={probes}
            onChange={setServer}
            onProbe={probe}
            onRemove={removeServer}
            onAdd={addServer}
          />
          <RolesSection
            roles={s.roles}
            servers={s.servers}
            mainId={mainId}
            modelsFor={(r) => probes[serverFor(r).id]?.models ?? []}
            warnings={modelWarnings(s, probes)}
            onChange={setRole}
          />
          <UsefulContextSection value={s.useful_context} onChange={patch} />
          <ParallelSection settings={s} subServer={serverFor("subagent")} onChange={patch} />
          <McpSection projectId={projectId} />
          <AgentsSection settings={s} onChange={patch} />
          <SuperviseSection settings={s} onChange={patch} />
        </div>
    </Dialog>
  );
}
