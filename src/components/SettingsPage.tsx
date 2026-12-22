import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, type Role, type RoleName, type Server, type Settings } from "../api";
import { patched, type Patch } from "../patch";
import { themeChoice, setThemeChoice, type ThemeChoice } from "../theme";
import { useConfirm } from "./Confirm";
import { Check, Cross } from "./icons";
import { PageHeader } from "./PageHeader";
import { MachineSection } from "./machine/MachineSection";
import { NetworkSection } from "./machine/NetworkSection";
import { AgentSections } from "./settings/AgentSections";
import { AgentsSection } from "./settings/AgentsSection";
import { BotsSection } from "./settings/BotsSection";
import { ConnectorsSection } from "./settings/ConnectorsSection";
import { Choice, Group, Row, Select } from "./settings/fields";
import { PhoneSection } from "./settings/PhoneSection";
import { RolesSection } from "./settings/RolesSection";
import { ServersSection } from "./settings/ServersSection";
import { SkillsSection } from "./settings/SkillsSection";
import { SuperviseSection } from "./settings/SuperviseSection";
import { SystemSection } from "./settings/SystemSection";
import { detectedContext, modelOn, withoutServer, type Probe } from "./settings/logic";

interface Props {
  settings: Settings;
  /** Projet de la session ouverte, pour ses connecteurs et ses skills. */
  projectId: string | null;
  /** La liste des skills a changé. */
  onSkillsChange: () => void;
  /** L'Assistant tourne ici (sa machine est possible) : montre Machine et Réseau. */
  assistant: boolean;
  /** Applique et enregistre les réglages ; échoue si l'écriture échoue. */
  onSave: (s: Settings) => Promise<void>;
  onClose: () => void;
  /** Essayer un bot dans une session neuve (absent sans projet). */
  onTry?: (bot: string) => void;
  /** Section affichée : choisie ici, ou depuis la barre latérale (Outils). */
  tab: SettingsTab;
  onTab: (tab: SettingsTab) => void;
}

export type SettingsTab = "models" | "bots" | "agent" | "skills" | "mcp" | "cli" | "supervise" | "machine" | "network" | "look" | "system" | "phone";

const SECTIONS: { label: string; assistant?: boolean; items: { id: SettingsTab; label: string }[] }[] = [
  {
    label: "Général",
    items: [
      { id: "models", label: "Modèles" },
      { id: "bots", label: "Bots" },
      { id: "agent", label: "Agent" },
      { id: "look", label: "Apparence" },
      { id: "system", label: "Système" },
      { id: "phone", label: "Téléphone" },
    ],
  },
  {
    label: "Outils",
    items: [
      { id: "skills", label: "Skills" },
      { id: "mcp", label: "Connecteurs" },
    ],
  },
  {
    label: "Autres agents",
    items: [
      { id: "cli", label: "Agents CLI" },
      { id: "supervise", label: "Pilotage" },
    ],
  },
  {
    // Ne sert qu'à l'Assistant : absent là où il ne tourne pas.
    label: "Assistant",
    assistant: true,
    items: [
      { id: "machine", label: "Machine" },
      { id: "network", label: "Réseau" },
    ],
  },
];

/** Durée d'affichage de « Enregistré ». */
const SAVED_MS = 2000;

/**
 * Réglages, posés sur le panneau à la place de la session : les sections à gauche, là où se tient la
 * liste des sessions, et une colonne de lignes au centre. Chaque changement s'applique tout de suite ;
 * seul un serveur se teste avant d'être enregistré.
 */
export function SettingsPage({ settings: s, projectId, onSkillsChange, assistant, onSave, onClose, onTry, tab, onTab }: Props) {
  const [probes, setProbes] = useState<Record<string, Probe>>({});
  const [saved, setSaved] = useState<"ok" | { error: string } | null>(null);
  const [confirm, confirmNode] = useConfirm();
  /** Les derniers réglages, pour enchaîner deux changements sans attendre l'affichage du premier. */
  const latest = useRef(s);
  latest.current = s;

  async function change(update: (cur: Settings) => Settings) {
    latest.current = update(latest.current);
    try {
      await onSave(latest.current);
      setSaved("ok");
    } catch (e) {
      setSaved({ error: String(e) });
    }
  }
  useEffect(() => {
    if (saved !== "ok") return;
    const timer = setTimeout(() => setSaved(null), SAVED_MS);
    return () => clearTimeout(timer);
  }, [saved]);

  const patch = (p: Patch<Settings>) => change((cur) => patched(cur, p));
  const setRole = (name: RoleName, p: Partial<Role>) =>
    change((cur) => ({ ...cur, roles: { ...cur.roles, [name]: { ...cur.roles[name], ...p } } }));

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

  /** Interroge un serveur : ses modèles, et ce qu'il annonce (contexte, slots). */
  async function test(server: Server): Promise<Probe> {
    try {
      const models = await api.listModels(server);
      const info = await api.serverInfo(server, modelOn(latest.current, server.id));
      return { loading: false, error: models.length ? null : "Le serveur répond mais n'a aucun modèle.", models, info };
    } catch (e) {
      return { loading: false, error: `Connexion impossible : ${String(e)}`, models: [], info: null };
    }
  }

  // À l'ouverture : l'état de chaque serveur, et les valeurs qu'il annonce si elles ont changé.
  useEffect(() => {
    let left = false;
    for (const server of latest.current.servers) {
      setProbes((p) => ({ ...p, [server.id]: { loading: true, error: null, models: [], info: null } }));
      test(server).then((probe) => {
        if (left) return;
        setProbes((p) => ({ ...p, [server.id]: probe }));
        const now = latest.current.servers.find((x) => x.id === server.id);
        if (!probe.info || !now) return;
        const read = { context_window: detectedContext(probe.info, now.context_window), slots: probe.info.slots ?? now.slots };
        if (read.context_window === now.context_window && read.slots === now.slots) return;
        latest.current = { ...latest.current, servers: latest.current.servers.map((x) => (x.id === server.id ? { ...x, ...read } : x)) };
        // Pas un choix de l'utilisateur : rien à lui annoncer, Willy relira ces valeurs avant un tour.
        onSave(latest.current).catch(() => {});
      });
    }
    return () => {
      left = true;
    };
  }, []);

  function saveServer(server: Server, probe: Probe) {
    setProbes((p) => ({ ...p, [server.id]: probe }));
    change((cur) => ({
      ...cur,
      servers: cur.servers.some((x) => x.id === server.id) ? cur.servers.map((x) => (x.id === server.id ? server : x)) : [...cur.servers, server],
    }));
  }

  async function removeServer(server: Server) {
    const ok = await confirm({
      title: `Retirer ${server.name} ?`,
      message: "Les rôles qui l'utilisaient reviennent au serveur principal.",
      confirmLabel: "Retirer",
      danger: true,
    });
    if (ok) change((cur) => withoutServer(cur, server.id));
  }

  const newServer = (): Server => ({
    id: `srv-${Date.now().toString(36)}`,
    name: `Serveur ${s.servers.length + 1}`,
    provider: "openai",
    base_url: "http://localhost:8080/v1",
    key: "",
    context_window: 8192,
    slots: 1,
  });

  // Un connecteur qui attend quelque chose se voit depuis toutes les sections.
  const [toConnect, setToConnect] = useState(false);
  useEffect(() => {
    if (!projectId) return setToConnect(false);
    let left = false;
    api.mcpStatus(projectId, false).then(
      (o) => !left && setToConnect(o.servers.some((x) => x.state === "à connecter" || x.state === "secret manquant" || (o.trust === "unanswered" && x.state === "à autoriser"))),
      () => {},
    );
    return () => {
      left = true;
    };
  }, [projectId, tab]);

  // Pas d'app mobile à relier pour l'instant : la section n'est là qu'en développement.
  const [phone, setPhone] = useState(false);
  useEffect(() => void api.phonesInfo().then((i) => setPhone(i.available), () => {}), []);

  /** Venu de la fiche d'un bot pour lui ajouter un fournisseur en ligne. */
  const [addOnline, setAddOnline] = useState(false);
  useEffect(() => {
    if (tab !== "models") setAddOnline(false);
  }, [tab]);

  const groups = SECTIONS.filter((g) => assistant || !g.assistant).map((g) => ({ ...g, items: g.items.filter((t) => phone || t.id !== "phone") }));
  const current = groups.flatMap((g) => g.items).find((t) => t.id === tab) ?? SECTIONS[0].items[0];
  const addProvider = () => {
    setAddOnline(true);
    onTab("models");
  };
  const sections: Record<SettingsTab, () => ReactNode> = {
    models: () => (
      <>
        <ServersSection servers={s.servers} probes={probes} onTest={test} onSave={saveServer} onRemove={removeServer} onNew={newServer} online={addOnline} />
        <RolesSection settings={s} probes={probes} onChange={setRole} />
      </>
    ),
    bots: () => <BotsSection settings={s} probes={probes} onChange={patch} onTry={onTry} onAddOnline={addProvider} ask={confirm} />,
    agent: () => <AgentSections settings={s} onChange={patch} />,
    look: () => <LookSection />,
    system: () => <SystemSection settings={s} onChange={patch} />,
    phone: () => <PhoneSection />,
    skills: () => <SkillsSection projectId={projectId} onChange={onSkillsChange} />,
    mcp: () => <ConnectorsSection projectId={projectId} />,
    cli: () => <AgentsSection settings={s} onChange={patch} />,
    supervise: () => <SuperviseSection settings={s} onChange={patch} />,
    machine: () => <MachineSection />,
    network: () => <NetworkSection />,
  };

  return (
    <div className="absolute inset-0 z-20 flex bg-bg">
      <nav aria-label="Sections des réglages" className="hidden lg:flex w-68 shrink-0 flex-col gap-1 p-2 bg-panel rule-r overflow-y-auto">
        <h1 className="flex items-center shrink-0 h-10 px-3 text-base font-semibold">Réglages</h1>
        {groups.map((g) => (
          <div key={g.label} role="group" aria-label={g.label} className="flex flex-col gap-1">
            <h2 className="label px-3 pt-4 pb-1">{g.label}</h2>
            {g.items.map((t) => (
              <button key={t.id} className="nav" aria-current={t.id === current.id ? "page" : undefined} onClick={() => onTab(t.id)}>
                <span className="flex-1">{t.label}</span>
                {t.id === "mcp" && toConnect && (
                  <span className="inline-flex items-center h-6 px-2 rounded-sm bg-accent-soft text-accent-ink text-xs font-medium">En attente</span>
                )}
              </button>
            ))}
          </div>
        ))}
      </nav>

      <div className="flex-1 min-w-0 flex flex-col">
        <PageHeader title={current.label}>
          {saved === "ok" && (
            <span className="flex items-center gap-1 text-xs text-muted" role="status">
              <Check className="text-ok" /> Enregistré
            </span>
          )}
          {saved && saved !== "ok" && (
            <span className="max-w-80 truncate text-xs text-bad" role="alert" title={saved.error}>
              Pas enregistré : {saved.error}
            </span>
          )}
          {/* Fenêtre étroite : les sections passent dans un menu. */}
          <span className="lg:hidden">
            <Select label="Section des réglages" width="sm" value={current.id} onChange={(v) => onTab(v as SettingsTab)}>
              {groups.map((g) => (
                <optgroup key={g.label} label={g.label}>
                  {g.items.map((t) => (
                    <option key={t.id} value={t.id}>
                      {t.label}
                    </option>
                  ))}
                </optgroup>
              ))}
            </Select>
          </span>
          <button className="btn-icon size-10 rounded-md" onClick={onClose} aria-label="Fermer les réglages" title="Fermer (Échap)">
            <Cross />
          </button>
        </PageHeader>
        {/* key : chaque section repart du haut. La barre de défilement a toujours sa place : la colonne
            ne bouge pas d'une section à l'autre. */}
        <div key={current.id} className="flex-1 min-h-0 overflow-y-auto [scrollbar-gutter:stable_both-edges]">
          <div className="w-full max-w-3xl mx-auto px-6 py-8 flex flex-col gap-8">{sections[current.id]()}</div>
        </div>
      </div>
      {confirmNode}
    </div>
  );
}

const LOOKS: { value: ThemeChoice; label: string }[] = [
  { value: "system", label: "Système" },
  { value: "light", label: "Clair" },
  { value: "dark", label: "Sombre" },
];

/** Thème de l'interface, gardé sur ce poste (hors des réglages du backend). */
function LookSection() {
  const [choice, setChoice] = useState<ThemeChoice>(themeChoice);
  return (
    <Group title="Interface">
      <Row label="Thème" desc="Système suit le réglage de ton ordinateur.">
        <Choice
          label="Thème"
          options={LOOKS}
          value={choice}
          onChange={(v) => {
            setThemeChoice(v);
            setChoice(v);
          }}
        />
      </Row>
    </Group>
  );
}
