import type { Provider, Server } from "../../api";
import { Plus, Spinner, Trash } from "../icons";
import { CheckDot, SectionTitle, field, label, pill } from "./fields";
import type { Probe } from "./logic";

const PRESETS: { label: string; provider: Provider; url: string }[] = [
  { label: "Ollama", provider: "ollama", url: "http://localhost:11434" },
  { label: "LM Studio", provider: "openai", url: "http://localhost:1234/v1" },
  { label: "llama.cpp", provider: "openai", url: "http://localhost:8080/v1" },
  { label: "vLLM", provider: "openai", url: "http://localhost:8000/v1" },
];

/** « Serveurs de modèles » : une carte par serveur, et l'ajout d'un serveur. */
export function ServersSection({
  servers,
  probes,
  onChange,
  onProbe,
  onRemove,
  onAdd,
}: {
  servers: Server[];
  probes: Record<string, Probe>;
  onChange: (id: string, patch: Partial<Server>) => void;
  onProbe: (server: Server) => void;
  onRemove: (id: string) => void;
  onAdd: () => void;
}) {
  return (
    <section className="space-y-3">
      <SectionTitle>Serveurs de modèles</SectionTitle>
      {servers.map((server) => (
        <ServerCard
          key={server.id}
          server={server}
          probe={probes[server.id]}
          removable={servers.length > 1}
          onChange={(patch) => onChange(server.id, patch)}
          onProbe={(next) => onProbe(next)}
          onRemove={() => onRemove(server.id)}
        />
      ))}
      <button onClick={onAdd} className="btn">
        <Plus className="w-4 h-4" /> Ajouter un serveur
      </button>
    </section>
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
