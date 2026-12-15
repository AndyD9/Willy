import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, type Role, type RoleName, type Server, type Settings } from "../api";
import { Check } from "./icons";
import { Kbd } from "./Kbd";
import { MachineSection } from "./machine/MachineSection";
import { NetworkSection } from "./machine/NetworkSection";
import { ParallelSection, TranscriptSection, UsefulContextSection } from "./settings/AgentSections";
import { AgentsSection } from "./settings/AgentsSection";
import { ConnectorsSection } from "./settings/ConnectorsSection";
import { RolesSection } from "./settings/RolesSection";
import { ServersSection } from "./settings/ServersSection";
import { SkillsSection } from "./settings/SkillsSection";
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
  /** Projet de la session ouverte, pour ses connecteurs et ses skills. */
  projectId: string | null;
  /** La liste des skills a changé. */
  onSkillsChange: () => void;
  /** L'Assistant tourne ici (sa machine est possible) : montre Machine et Réseau. */
  assistant: boolean;
  /** Enregistre ; la page reste ouverte. */
  onSave: (s: Settings) => Promise<void>;
  /** Des modifications ne sont pas enregistrées : l'application prévient avant de quitter la page. */
  onDirty: (dirty: boolean) => void;
  onClose: () => void;
}

type TabId = "models" | "agent" | "skills" | "mcp" | "cli" | "supervise" | "machine" | "network";

const TABS: { id: TabId; label: string; hint: string }[] = [
  { id: "models", label: "Modèles", hint: "Les serveurs qui font tourner tes modèles, et le modèle de chaque rôle." },
  { id: "agent", label: "Agent", hint: "Comment Willy gère son contexte, ses sous-agents et le fil de la session." },
  { id: "skills", label: "Skills", hint: "Des instructions prêtes à l'emploi, que le modèle charge quand la tâche s'y prête." },
  { id: "mcp", label: "Connecteurs", hint: "Les outils en plus : Figma, Notion, un navigateur… par des serveurs MCP." },
  { id: "cli", label: "Agents CLI", hint: "Les agents en ligne de commande qui peuvent mener une conversation." },
  { id: "supervise", label: "Pilotage", hint: "Laisser une app qui parle MCP (Claude, ChatGPT…) piloter le modèle local." },
  { id: "machine", label: "Machine", hint: "L'ordinateur de l'Assistant : une machine Linux à lui, sur ton Mac." },
  { id: "network", label: "Réseau", hint: "Ce que la machine demande sur Internet, et l'interrupteur pour le couper." },
];
const ASSISTANT_TABS: TabId[] = ["machine", "network"];

/**
 * Réglages, en page pleine à la place de la session : sections à gauche, contenu au centre,
 * Enregistrer dans la barre du haut. La barre latérale de l'application reste utilisable.
 */
export function SettingsPage({ settings, projectId, onSkillsChange, assistant, onSave, onDirty, onClose }: Props) {
  /** Machine et Réseau ne servent qu'à l'Assistant : absents là où il ne tourne pas. */
  const tabs = assistant ? TABS : TABS.filter((t) => !ASSISTANT_TABS.includes(t.id));
  const [s, setS] = useState<Settings>(settings);
  const [probes, setProbes] = useState<Record<string, Probe>>({});
  const [tab, setTab] = useState<TabId>("models");
  /** L'utilisateur a modifié quelque chose (les valeurs reprises du serveur ne comptent pas). */
  const [dirty, setDirty] = useState(false);
  const [saved, setSaved] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    onDirty(dirty);
    return () => onDirty(false);
  }, [dirty]);

  /** Modification faite par l'utilisateur. */
  function edit(update: (cur: Settings) => Settings) {
    setS(update);
    setDirty(true);
    setSaved(false);
  }

  async function save() {
    setSaving(true);
    try {
      await onSave(withoutEmptyAgents(s));
      setDirty(false);
      setSaved(true);
    } finally {
      setSaving(false);
    }
  }

  function reset() {
    setS(settings);
    setDirty(false);
  }

  // Échap revient à la session (les fenêtres ouvertes par-dessus le prennent avant, en capture).
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || e.isComposing) return;
      e.preventDefault();
      close.current();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Un tour lancé pendant que la page est ouverte a repris des valeurs sur le serveur :
  // on les suit, pour ne pas les écraser à l'enregistrement.
  useEffect(() => {
    setS((cur) => takeDetected(cur, settings));
  }, [settings]);

  const withServer = (cur: Settings, id: string, patch: Partial<Server>): Settings => ({
    ...cur,
    servers: cur.servers.map((x) => (x.id === id ? { ...x, ...patch } : x)),
  });
  const setServer = (id: string, patch: Partial<Server>) => edit((cur) => withServer(cur, id, patch));
  const setRole = (name: RoleName, patch: Partial<Role>) =>
    edit((cur) => ({ ...cur, roles: { ...cur.roles, [name]: { ...cur.roles[name], ...patch } } }));
  /** Champs simples des réglages. */
  const patch = (p: Partial<Settings>) => edit((cur) => ({ ...cur, ...p }));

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
      // Valeurs lues sur le serveur, pas une modification de l'utilisateur.
      setS((cur) =>
        withServer(cur, server.id, {
          context_window: detectedContext(info, server.context_window),
          slots: info.slots ?? server.slots,
        }),
      );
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
    edit((cur) => ({ ...cur, servers: [...cur.servers, server] }));
    probe(server);
  }

  function removeServer(id: string) {
    edit((cur) => withoutServer(cur, id));
  }

  const mainId = mainServerId(s);
  const serverFor = (r: RoleName) => roleServer(s, r);

  const current = tabs.find((t) => t.id === tab) ?? tabs[0];
  const sections: Record<TabId, ReactNode> = {
    models: (
      <>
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
      </>
    ),
    agent: (
      <>
        <UsefulContextSection value={s.useful_context} onChange={patch} />
        <ParallelSection settings={s} subServer={serverFor("subagent")} onChange={patch} />
        <TranscriptSection settings={s} onChange={patch} />
      </>
    ),
    skills: <SkillsSection projectId={projectId} onChange={onSkillsChange} />,
    mcp: <ConnectorsSection projectId={projectId} />,
    cli: <AgentsSection settings={s} onChange={patch} />,
    supervise: <SuperviseSection settings={s} onChange={patch} />,
    machine: <MachineSection />,
    network: <NetworkSection />,
  };

  return (
    <div className="absolute inset-0 z-20 flex flex-col bg-bg">
      <header data-tauri-drag-region className="h-10 shrink-0 flex items-stretch border-b border-line">
        <button className="cell border-r" onClick={onClose} title="Revenir à la session">
          <span aria-hidden="true">←</span> Retour <Kbd>Échap</Kbd>
        </button>
        <div data-tauri-drag-region className="flex-1 min-w-0 flex items-center gap-3 px-4">
          <h1 data-tauri-drag-region className="text-sm font-medium">
            Réglages
          </h1>
          {dirty ? (
            <span className="flex items-center gap-2 text-xs text-muted" role="status">
              <span className="mark bg-fg" /> Modifications non enregistrées
            </span>
          ) : (
            saved && (
              <span className="flex items-center gap-2 text-xs text-muted" role="status">
                <Check className="text-ok" /> Enregistré
              </span>
            )
          )}
        </div>
        <button className="cell border-l" disabled={!dirty || saving} onClick={reset} title="Revenir aux réglages enregistrés">
          Annuler les modifications
        </button>
        <button
          className="flex items-center px-4 text-xs font-semibold bg-accent text-accent-fg hover:bg-accent-hover disabled:bg-raised disabled:text-faint"
          disabled={!dirty || saving}
          onClick={save}
        >
          Enregistrer
        </button>
      </header>

      <div className="flex-1 min-h-0 flex">
        <nav className="w-56 shrink-0 py-2 border-r border-line bg-panel overflow-y-auto" aria-label="Sections des réglages">
          {tabs.map((t, i) => (
            <button
              key={t.id}
              aria-current={t.id === tab ? "page" : undefined}
              className={`w-full h-8 flex items-center gap-3 pl-3 pr-4 border-l-4 text-xs text-left ${
                t.id === tab ? "border-fg bg-raised text-fg" : "border-transparent text-muted hover:bg-hover hover:text-fg"
              }`}
              onClick={() => setTab(t.id)}
            >
              <span className="font-mono text-faint">{String(i + 1).padStart(2, "0")}</span>
              {t.label}
            </button>
          ))}
        </nav>
        {/* key : chaque section repart du haut. */}
        <div key={tab} className="flex-1 min-w-0 overflow-y-auto">
          <div className="max-w-2xl mx-auto px-8 py-8">
            <div className="label mb-2">Réglages · {String(tabs.indexOf(current) + 1).padStart(2, "0")}</div>
            <h2 className="text-lg font-medium tracking-tight">{current.label}</h2>
            <p className="mt-1 mb-8 pb-8 border-b border-line text-sm text-muted">{current.hint}</p>
            <div className="space-y-8">{sections[current.id]}</div>
          </div>
        </div>
      </div>
    </div>
  );
}
