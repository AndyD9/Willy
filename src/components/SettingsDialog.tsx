import { useEffect, useState, type ReactNode } from "react";
import { api, type Provider, type Role, type RoleName, type Server, type ServerInfo, type Settings } from "../api";
import { Chevron, Plus, Spinner, Trash } from "./icons";
import { Dialog } from "./Dialog";
import { McpSection } from "./McpSection";

const PRESETS: { label: string; provider: Provider; url: string }[] = [
  { label: "Ollama", provider: "ollama", url: "http://localhost:11434" },
  { label: "LM Studio", provider: "openai", url: "http://localhost:1234/v1" },
  { label: "llama.cpp", provider: "openai", url: "http://localhost:8080/v1" },
  { label: "vLLM", provider: "openai", url: "http://localhost:8000/v1" },
];

const ROLES: { name: RoleName; label: string; hint: string; empty: string | null }[] = [
  { name: "main", label: "Agent principal", hint: "Converse avec toi et pilote le travail.", empty: null },
  { name: "subagent", label: "Sous-agents", hint: "Recherches et sous-tâches déléguées.", empty: "Même modèle que l'agent principal" },
  {
    name: "summary",
    label: "Résumés du contexte",
    hint: "Un petit modèle rapide suffit. Réflexion coupée par défaut.",
    empty: "Même modèle que l'agent principal",
  },
  {
    name: "title",
    label: "Titres des sessions",
    hint: "Facultatif. Sans modèle, le titre reprend ton premier message.",
    empty: "Désactivé",
  },
  {
    name: "embed",
    label: "Embeddings",
    hint: "Facultatif. Pour chercher dans les documents par le sens et pas seulement par mots.",
    empty: "Désactivé",
  },
];

interface Props {
  settings: Settings;
  /** Projet de la session ouverte, pour ses serveurs MCP. */
  projectId: string | null;
  onSave: (s: Settings) => void;
  onClose: () => void;
}

interface Probe {
  loading: boolean;
  error: string | null;
  models: string[];
  info: ServerInfo | null;
}

/** Pastille verte cochée, comme dans la maquette. */
function CheckDot() {
  return (
    <svg viewBox="0 0 24 24" className="size-5 shrink-0" aria-hidden="true">
      <circle cx="12" cy="12" r="10" fill="var(--color-ok-strong)" />
      <path d="M7.5 12.5l3 3 6-6.5" fill="none" stroke="var(--color-ok-ink)" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

const field = "field";
const label = "block text-xs text-muted mb-2";
const pill = "inline-flex items-center gap-2 h-7 pl-1 pr-3 rounded border border-ok-line bg-ok/5 text-fg";
/** Titre de section : plus marqué que les libellés de champ. */
function SectionTitle({ children, hint }: { children: ReactNode; hint?: ReactNode }) {
  return (
    <div>
      <h3 className="section-title">{children}</h3>
      {hint && <p className="mt-1 text-xs text-faint leading-5">{hint}</p>}
    </div>
  );
}

export function SettingsDialog({ settings, projectId, onSave, onClose }: Props) {
  const [s, setS] = useState<Settings>(settings);
  const [probes, setProbes] = useState<Record<string, Probe>>({});

  const setServer = (id: string, patch: Partial<Server>) =>
    setS((cur) => ({ ...cur, servers: cur.servers.map((x) => (x.id === id ? { ...x, ...patch } : x)) }));
  const setRole = (name: RoleName, patch: Partial<Role>) =>
    setS((cur) => ({ ...cur, roles: { ...cur.roles, [name]: { ...cur.roles[name], ...patch } } }));

  async function probe(server: Server) {
    setProbes((p) => ({ ...p, [server.id]: { loading: true, error: null, models: p[server.id]?.models ?? [], info: null } }));
    try {
      const models = await api.listModels(server);
      // llama.cpp : on reprend la taille du contexte et le nombre de slots du serveur.
      const info = await api.serverInfo(server);
      setProbes((p) => ({
        ...p,
        [server.id]: { loading: false, error: models.length ? null : "Le serveur répond mais n'a aucun modèle.", models, info },
      }));
      setServer(server.id, {
        context_window: info.context_window ?? server.context_window,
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
    setS((cur) => {
      const servers = cur.servers.filter((x) => x.id !== id);
      const roles = { ...cur.roles };
      for (const r of Object.keys(roles) as RoleName[]) {
        if (roles[r].server === id) roles[r] = { ...roles[r], server: r === "main" ? servers[0].id : "" };
      }
      return { ...cur, servers, roles };
    });
  }

  const mainId = s.roles.main.server || s.servers[0]?.id;
  const serverFor = (r: RoleName) => s.servers.find((x) => x.id === (s.roles[r].server || mainId)) ?? s.servers[0];
  const subServer = serverFor("subagent");

  // Deux modèles différents sur le même serveur : llama.cpp n'en charge qu'un, Ollama recharge.
  const warnings: string[] = [];
  for (const server of s.servers) {
    const used = new Set(
      ROLES.filter((r) => r.name !== "embed" && serverFor(r.name).id === server.id)
        .map((r) => s.roles[r.name].model || (r.name === "title" ? "" : s.roles.main.model))
        .filter(Boolean),
    );
    if (used.size < 2) continue;
    const kind = probes[server.id]?.info?.kind;
    if (kind === "llama.cpp" && (probes[server.id]?.models.length ?? 0) < 2)
      warnings.push(`${server.name} (llama.cpp) ne sert qu'un modèle : les rôles qui en demandent un autre recevront quand même celui-là.`);
    else if (server.provider === "ollama")
      warnings.push(`${server.name} (Ollama) devra garder ${used.size} modèles en mémoire, ou les recharger à chaque changement de rôle.`);
  }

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
          <button className="btn btn-primary" onClick={() => onSave(s)}>
            Enregistrer
          </button>
        </>
      }
    >
        <div className="p-4 space-y-8 overflow-y-auto">
          <section className="space-y-3">
            <SectionTitle>Serveurs de modèles</SectionTitle>
            {s.servers.map((server) => (
              <ServerCard
                key={server.id}
                server={server}
                probe={probes[server.id]}
                removable={s.servers.length > 1}
                onChange={(patch) => setServer(server.id, patch)}
                onProbe={(next) => probe(next)}
                onRemove={() => removeServer(server.id)}
              />
            ))}
            <button onClick={addServer} className="btn">
              <Plus className="w-4 h-4" /> Ajouter un serveur
            </button>
          </section>

          <section className="space-y-4">
            <SectionTitle>Modèle par rôle</SectionTitle>
            {ROLES.map((r) => (
              <RoleRow
                key={r.name}
                role={r}
                value={s.roles[r.name]}
                servers={s.servers}
                mainId={mainId}
                models={probes[serverFor(r.name).id]?.models ?? []}
                onChange={(patch) => setRole(r.name, patch)}
              />
            ))}
            {warnings.map((w) => (
              <p key={w} className="text-xs text-warn leading-5">
                {w}
              </p>
            ))}
          </section>

          <section className="space-y-3">
            <SectionTitle>Contexte utile</SectionTitle>
            <div className="grid grid-cols-[8rem_1fr] gap-2 items-center">
              <input
                className={field}
                type="number"
                min={0}
                step={8192}
                value={s.useful_context}
                onChange={(e) => setS({ ...s, useful_context: Math.max(0, Number(e.target.value) || 0) })}
              />
              <p className="text-xs text-faint leading-5">
                Tokens. Willy résume l'historique comme si le contexte faisait au plus cette taille : les modèles
                locaux se mettent à répéter et à tourner en boucle bien avant la fin d'une grande fenêtre. 0 = toute
                la fenêtre du serveur.
              </p>
            </div>
          </section>

          <section className="space-y-3">
            <SectionTitle>Sous-agents en parallèle</SectionTitle>
            <div className="grid grid-cols-[8rem_1fr] gap-2 items-center">
              <input
                className={field}
                type="number"
                min={1}
                max={16}
                value={s.parallel_agents}
                onChange={(e) => setS({ ...s, parallel_agents: Math.max(1, Number(e.target.value) || 1) })}
              />
              <p className="text-xs text-faint leading-5">
                Au plus le nombre de slots du serveur des sous-agents ({subServer?.slots ?? 1}). Au-delà, ils
                attendraient leur tour.
              </p>
            </div>
            <label className="flex items-start gap-2 text-xs cursor-pointer">
              <input
                type="checkbox"
                className="mt-1"
                checked={s.pin_slots}
                onChange={(e) => setS({ ...s, pin_slots: e.target.checked })}
              />
              <span>
                Réserver un slot à l'agent principal
                <span className="block text-xs text-faint leading-5 mt-1">
                  llama.cpp : l'agent principal reste sur le slot 0 et les sous-agents prennent les autres, pour qu'ils
                  n'effacent pas son cache. Il faut au moins 2 slots (<span className="font-mono">--parallel 2</span>),
                  et un sous-agent de moins tourne en parallèle.
                </span>
              </span>
            </label>
            <label className="flex items-start gap-2 text-xs cursor-pointer">
              <input
                type="checkbox"
                className="mt-1"
                checked={s.auto_split}
                onChange={(e) => setS({ ...s, auto_split: e.target.checked })}
              />
              <span>
                Découper les grosses tâches
                <span className="block text-xs text-faint leading-5 mt-1">
                  Quand le modèle écrit un plan d'au moins 4 étapes, Willy exécute chaque étape avec un sous-agent au
                  contexte neuf, au lieu de tout faire dans une seule conversation qui s'encombre. Tape{" "}
                  <span className="font-mono">/plan</span> devant un message pour le demander quelle que soit la taille.
                </span>
              </span>
            </label>
          </section>
          <McpSection projectId={projectId} />
        </div>
    </Dialog>
  );
}

function ServerCard({
  server,
  probe,
  removable,
  onChange,
  onProbe,
  onRemove,
}: {
  server: Server;
  probe: Probe | undefined;
  removable: boolean;
  onChange: (patch: Partial<Server>) => void;
  onProbe: (next: Server) => void;
  onRemove: () => void;
}) {
  const info = probe?.info;
  const detected = info?.context_window != null;
  return (
    <div className="rounded-lg border border-line p-4 space-y-3">
      <div className="flex items-center gap-2">
        <input
          className="h-7 bg-transparent text-xs font-medium outline-none border-b border-transparent focus:border-line"
          value={server.name}
          onChange={(e) => onChange({ name: e.target.value })}
        />
        {removable && (
          <button className="ml-auto btn-icon hover:text-bad" title="Retirer ce serveur" aria-label="Retirer ce serveur" onClick={onRemove}>
            <Trash className="w-4 h-4" />
          </button>
        )}
      </div>
      <div className="flex flex-wrap gap-2">
        {PRESETS.map((p) => {
          const active = server.provider === p.provider && server.base_url === p.url;
          return (
            <button
              key={p.label}
              className={`btn ${active ? "border-accent text-link bg-accent/10 hover:bg-accent/10 hover:text-link" : ""}`}
              onClick={() => {
                const next = { ...server, provider: p.provider, base_url: p.url };
                onChange({ provider: p.provider, base_url: p.url });
                onProbe(next);
              }}
            >
              {p.label}
            </button>
          );
        })}
      </div>
      <div className="grid grid-cols-[11rem_1fr] gap-2">
        <select className={field} value={server.provider} onChange={(e) => onChange({ provider: e.target.value as Provider })}>
          <option value="ollama">API Ollama</option>
          <option value="openai">Compatible OpenAI</option>
        </select>
        <input className={field} value={server.base_url} onChange={(e) => onChange({ base_url: e.target.value })} />
      </div>
      {server.provider === "openai" && (
        <input
          className={field}
          type="password"
          placeholder="Clé d'API (facultative)"
          value={server.api_key}
          onChange={(e) => onChange({ api_key: e.target.value })}
        />
      )}
      <div className="grid grid-cols-2 gap-2">
        <div>
          <label className={label}>Contexte (tokens)</label>
          <input
            className={field}
            type="number"
            min={2048}
            step={1024}
            value={server.context_window}
            disabled={detected}
            onChange={(e) => onChange({ context_window: Number(e.target.value) || 8192 })}
          />
        </div>
        <div>
          <label className={label}>Slots (requêtes en parallèle)</label>
          <input
            className={field}
            type="number"
            min={1}
            max={16}
            value={server.slots}
            disabled={info?.slots != null}
            onChange={(e) => onChange({ slots: Math.max(1, Number(e.target.value) || 1) })}
          />
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <button className="btn text-fg bg-raised" onClick={() => onProbe(server)}>
          Tester la connexion
        </button>
        {probe?.loading && <Spinner className="text-muted" />}
        {probe && !probe.loading && !probe.error && probe.models.length > 0 && (
          <>
            <span className={pill}>
              <CheckDot />
              {info?.kind ? `${info.kind} · ` : ""}
              {probe.models.length} modèle{probe.models.length > 1 ? "s" : ""}
            </span>
            {detected && (
              <span className={pill}>
                <CheckDot />
                Contexte et slots lus
              </span>
            )}
          </>
        )}
        {probe?.error && <span className="text-bad">{probe.error}</span>}
      </div>
      {server.provider === "ollama" && (
        <p className="text-xs text-faint leading-5">
          Avec Ollama, Willy demande cette taille de contexte au chargement du modèle : plus elle est grande, plus il faut
          de mémoire. Pour les requêtes en parallèle, règle aussi <span className="font-mono">OLLAMA_NUM_PARALLEL</span>.
        </p>
      )}
    </div>
  );
}

function RoleRow({
  role,
  value,
  servers,
  mainId,
  models,
  onChange,
}: {
  role: (typeof ROLES)[number];
  value: Role;
  servers: Server[];
  mainId: string;
  models: string[];
  onChange: (patch: Partial<Role>) => void;
}) {
  const [open, setOpen] = useState(false);
  const isMain = role.name === "main";
  const serverValue = isMain ? value.server || mainId : value.server;
  const advanced = value.thinking !== "" || value.temperature != null || value.max_tokens != null;
  return (
    <div className="space-y-2">
      <div className="flex items-baseline gap-2">
        <span className="text-xs text-fg">{role.label}</span>
        <span className="text-xs text-faint truncate">{role.hint}</span>
      </div>
      <div className="grid grid-cols-[11rem_1fr_auto] gap-2">
        <select className={field} value={serverValue} onChange={(e) => onChange({ server: e.target.value })}>
          {!isMain && <option value="">Serveur principal</option>}
          {servers.map((x) => (
            <option key={x.id} value={x.id}>
              {x.name}
            </option>
          ))}
        </select>
        {role.name === "embed" ? (
          <>
            <input
              className={field}
              list="embed-models"
              placeholder="Désactivé, ex. qwen3-embedding"
              value={value.model}
              onChange={(e) => onChange({ model: e.target.value })}
            />
            <datalist id="embed-models">
              {models.map((m) => (
                <option key={m} value={m} />
              ))}
            </datalist>
          </>
        ) : (
          <select className={field} value={value.model} onChange={(e) => onChange({ model: e.target.value })}>
            {role.empty !== null && <option value="">{role.empty}</option>}
            {value.model && !models.includes(value.model) && <option value={value.model}>{value.model}</option>}
            {models.map((m) => (
              <option key={m}>{m}</option>
            ))}
          </select>
        )}
        {role.name !== "embed" ? (
          <button
            className={`btn gap-1 ${advanced ? "text-link" : ""}`}
            title="Réflexion, température, longueur maximale"
            onClick={() => setOpen(!open)}
          >
            Options <Chevron open={open} />
          </button>
        ) : (
          <span />
        )}
      </div>
      {open && role.name !== "embed" && (
        <div className="grid grid-cols-3 gap-2">
          <div>
            <label className={label}>Réflexion</label>
            <select
              className={field}
              value={value.thinking}
              onChange={(e) => onChange({ thinking: e.target.value as Role["thinking"] })}
            >
              <option value="">{role.name === "summary" || role.name === "title" ? "Par défaut (non)" : "Par défaut"}</option>
              <option value="on">Oui</option>
              <option value="off">Non</option>
            </select>
          </div>
          <div>
            <label className={label}>Température</label>
            <input
              className={field}
              type="number"
              step={0.1}
              min={0}
              max={2}
              placeholder={role.name === "summary" || role.name === "title" ? "0.2" : "du serveur"}
              value={value.temperature ?? ""}
              onChange={(e) => onChange({ temperature: e.target.value === "" ? null : Number(e.target.value) })}
            />
          </div>
          <div>
            <label className={label}>Tokens max. par réponse</label>
            <input
              className={field}
              type="number"
              min={16}
              step={256}
              placeholder={role.name === "summary" ? "2000" : role.name === "title" ? "40" : "32768"}
              value={value.max_tokens ?? ""}
              onChange={(e) => onChange({ max_tokens: e.target.value === "" ? null : Number(e.target.value) })}
            />
          </div>
          <p className="col-span-3 text-xs text-faint leading-5">
            La réflexion se coupe avec <span className="font-mono">enable_thinking</span> (llama.cpp avec{" "}
            <span className="font-mono">--jinja</span>, vLLM) ou <span className="font-mono">think</span> (Ollama), pour
            les modèles qui la gèrent (Qwen, DeepSeek…).
          </p>
        </div>
      )}
    </div>
  );
}
