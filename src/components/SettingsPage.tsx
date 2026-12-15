import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, type Role, type RoleName, type Server, type Settings } from "../api";
import { themeChoice, setThemeChoice, type ThemeChoice } from "../theme";
import { Check, Info } from "./icons";
import { PageHeader } from "./PageHeader";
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
  /** Onglet affiché : choisi ici, ou depuis la barre latérale (Outils). */
  tab: SettingsTab;
  onTab: (tab: SettingsTab) => void;
}

export type SettingsTab = "models" | "agent" | "skills" | "mcp" | "cli" | "supervise" | "machine" | "network" | "look";
type TabId = SettingsTab;

const TABS: { id: TabId; label: string; hint: string }[] = [
  { id: "models", label: "Modèles", hint: "Les serveurs qui font tourner tes modèles, et le modèle de chaque rôle." },
  { id: "agent", label: "Agent", hint: "Comment Willy gère son contexte, ses sous-agents et le fil de la session." },
  { id: "skills", label: "Skills", hint: "Des instructions prêtes à l'emploi, que le modèle charge quand la tâche s'y prête." },
  { id: "mcp", label: "Connecteurs", hint: "Les outils en plus : Figma, Notion, un navigateur… par des serveurs MCP." },
  { id: "cli", label: "Agents CLI", hint: "Les agents en ligne de commande qui peuvent mener une conversation." },
  { id: "supervise", label: "Pilotage", hint: "Laisser une app qui parle MCP (Claude, ChatGPT…) piloter le modèle local." },
  { id: "machine", label: "Machine", hint: "L'ordinateur de l'Assistant : une machine Linux à lui, sur ton Mac." },
  { id: "network", label: "Réseau", hint: "Ce que la machine demande sur Internet, et l'interrupteur pour le couper." },
  { id: "look", label: "Apparence", hint: "Clair, sombre, ou comme le système." },
];
const ASSISTANT_TABS: TabId[] = ["machine", "network"];

/**
 * Réglages, en page pleine à la place de la session : sections à gauche, contenu au centre,
 * Enregistrer dans la barre du haut. La barre latérale de l'application reste utilisable.
 */
export function SettingsPage({ settings, projectId, onSkillsChange, assistant, onSave, onDirty, onClose, tab, onTab: setTab }: Props) {
  /** Machine et Réseau ne servent qu'à l'Assistant : absents là où il ne tourne pas. */
  const tabs = assistant ? TABS : TABS.filter((t) => !ASSISTANT_TABS.includes(t.id));
  const [s, setS] = useState<Settings>(settings);
  const [probes, setProbes] = useState<Record<string, Probe>>({});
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
    look: <LookSection />,
  };
  const mainServer = s.servers.find((x) => x.id === mainId);
  const activeRoles = Object.values(s.roles).filter((r) => r.model).length;

  return (
    <div className="absolute inset-0 z-20 flex flex-col bg-canvas">
      <PageHeader over="Réglages" title={current.label}>
        {dirty ? (
          <span className="hidden lg:flex items-center gap-2 text-xs text-muted" role="status">
            <span className="mark bg-accent" /> Non enregistré
          </span>
        ) : (
          saved && (
            <span className="hidden lg:flex items-center gap-2 text-xs text-muted" role="status">
              <Check className="text-ok" /> Enregistré
            </span>
          )
        )}
        <button className="btn btn-lg" onClick={dirty ? reset : onClose} disabled={saving} title={dirty ? "Revenir aux réglages enregistrés" : "Revenir à la session (Échap)"}>
          {dirty ? "Annuler les modifications" : "Fermer"}
        </button>
        <button className="btn btn-primary btn-lg" disabled={!dirty || saving} onClick={save}>
          <Check /> Enregistrer
        </button>
      </PageHeader>

      {/* key : chaque section repart du haut. */}
      <div key={tab} className="flex-1 min-h-0 overflow-y-auto">
        <div className="px-1 pt-2 pb-1 flex flex-col gap-6">
          <nav role="tablist" aria-label="Sections des réglages" className="seg overflow-x-auto">
            {tabs.map((t) => (
              <button
                key={t.id}
                role="tab"
                aria-selected={t.id === tab}
                title={t.hint}
                className="seg-item"
                onClick={() => setTab(t.id)}
              >
                {t.id === tab && <span className="mark bg-accent" />}
                {t.label}
              </button>
            ))}
          </nav>
          <div className="flex flex-wrap items-start gap-6">
            <div className="flex-[999_1_32rem] min-w-0">
              <p className="mb-6 text-sm text-muted">{current.hint}</p>
              <div className="space-y-8">{sections[current.id]}</div>
            </div>
            <aside className="flex-[1_1_16rem] max-w-xs flex flex-col gap-4">
              <section className="card p-5 flex flex-col gap-2">
                <h2 className="text-base font-semibold mb-1">En un coup d'œil</h2>
                <Glance label="Serveurs">{s.servers.length}</Glance>
                <Glance label="Modèle">
                  <span className="font-mono text-xs">{s.roles.main.model || "aucun"}</span>
                </Glance>
                {mainServer && <Glance label="Contexte">{mainServer.context_window.toLocaleString("fr-FR")}</Glance>}
                {mainServer && <Glance label="Slots">{mainServer.slots}</Glance>}
                <div className="flex items-baseline justify-between pt-3 mt-1 border-t border-line">
                  <span className="text-sm font-medium" title="Rôles qui ont un modèle">Rôles actifs</span>
                  <span className="text-xl font-semibold tracking-tight">
                    {activeRoles} sur {Object.keys(s.roles).length}
                  </span>
                </div>
              </section>
              {dirty && (
                <section className="flex gap-3 p-4 rounded-xl border border-accent-line bg-accent-soft text-accent-ink" role="status">
                  <span className="h-5 flex items-center"><Info /></span>
                  <div className="text-sm">
                    <div className="font-semibold">Modifications non enregistrées</div>
                    <div className="mt-1 opacity-90">Les sessions en cours gardent l'ancien réglage jusqu'à ce que tu enregistres.</div>
                  </div>
                </section>
              )}
            </aside>
          </div>
        </div>
      </div>
    </div>
  );
}

function Glance({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-3 h-7 text-sm">
      <span className="text-muted">{label}</span>
      <span className="truncate">{children}</span>
    </div>
  );
}

const LOOKS: { id: ThemeChoice; label: string; hint: string }[] = [
  { id: "system", label: "Système", hint: "Suit macOS : clair le jour, sombre le soir si tu l'as réglé ainsi." },
  { id: "light", label: "Clair", hint: "Papier chaud et cartes blanches." },
  { id: "dark", label: "Sombre", hint: "Fond presque noir, mêmes repères jaunes." },
];

/** Thème de l'interface : s'applique tout de suite, sans passer par Enregistrer. */
function LookSection() {
  const [choice, setChoice] = useState<ThemeChoice>(themeChoice);
  return (
    <section className="card p-5 flex flex-col gap-3">
      <h3 className="text-base font-semibold">Thème</h3>
      <div role="radiogroup" aria-label="Thème" className="grid grid-cols-3 gap-3">
        {LOOKS.map((l) => (
          <button
            key={l.id}
            role="radio"
            aria-checked={choice === l.id}
            onClick={() => {
              setThemeChoice(l.id);
              setChoice(l.id);
            }}
            className={`flex flex-col gap-1 p-4 rounded-lg border text-left ${
              choice === l.id ? "border-accent-edge shadow-[0_0_0_4px_var(--color-accent-soft)]" : "border-line hover:border-line-strong"
            }`}
          >
            <span className="text-sm font-semibold">{l.label}</span>
            <span className="text-xs text-faint">{l.hint}</span>
          </button>
        ))}
      </div>
      <p className="text-xs text-faint">S'applique tout de suite, sans enregistrer.</p>
    </section>
  );
}
