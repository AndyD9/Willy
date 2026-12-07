import { useEffect, useState } from "react";
import { api, type Provider, type ServerInfo, type Settings } from "../api";
import { Cross, Spinner } from "./icons";

const PRESETS: { label: string; provider: Provider; url: string }[] = [
  { label: "Ollama", provider: "ollama", url: "http://localhost:11434" },
  { label: "LM Studio", provider: "openai", url: "http://localhost:1234/v1" },
  { label: "llama.cpp", provider: "openai", url: "http://localhost:8080/v1" },
  { label: "vLLM", provider: "openai", url: "http://localhost:8000/v1" },
];

interface Props {
  settings: Settings;
  onSave: (s: Settings) => void;
  onClose: () => void;
}

/** Pastille verte cochée, comme dans la maquette. */
function CheckDot() {
  return (
    <svg viewBox="0 0 24 24" className="size-6 shrink-0" aria-hidden="true">
      <circle cx="12" cy="12" r="10" fill="#22c55e" />
      <path d="M7.5 12.5l3 3 6-6.5" fill="none" stroke="#0d2a17" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

export function SettingsDialog({ settings, onSave, onClose }: Props) {
  const [s, setS] = useState<Settings>(settings);
  const [models, setModels] = useState<string[]>([]);
  const [status, setStatus] = useState<{ loading: boolean; error: string | null }>({ loading: false, error: null });
  const [info, setInfo] = useState<ServerInfo | null>(null);

  async function load(cfg: Settings) {
    setStatus({ loading: true, error: null });
    try {
      const m = await api.listModels(cfg);
      setModels(m);
      setStatus({ loading: false, error: m.length ? null : "Le serveur répond mais n'a aucun modèle." });
      if (m.length && !m.includes(cfg.model)) setS((cur) => ({ ...cur, model: m[0] }));
      // llama.cpp : on reprend la taille du contexte et le nombre de slots du serveur.
      const i = await api.serverInfo(cfg);
      setInfo(i);
      setS((cur) => ({
        ...cur,
        context_window: i.context_window ?? cur.context_window,
        parallel_agents: i.slots ?? cur.parallel_agents,
      }));
    } catch (e) {
      setModels([]);
      setInfo(null);
      setStatus({ loading: false, error: `Connexion impossible : ${String(e)}` });
    }
  }

  useEffect(() => {
    load(settings);
  }, []);

  const field = "w-full h-10 bg-bg border border-line rounded px-3 text-sm outline-none focus:border-faint";
  const label = "block text-xs text-muted mb-2";
  const pill = "inline-flex items-center gap-2 h-8 pl-1 pr-3 rounded border border-ok-line bg-ok/5 text-fg";

  return (
    <div className="fixed inset-0 z-50 bg-black/60 flex items-center justify-center" onMouseDown={onClose}>
      <div
        className="w-130 max-h-[90vh] overflow-auto rounded-lg bg-bg border border-line shadow-2xl"
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div className="flex items-center px-5 py-4 border-b border-line">
          <h2 className="text-lg font-medium tracking-tight">Réglages</h2>
          <button className="ml-auto text-muted hover:text-fg" onClick={onClose}>
            <Cross />
          </button>
        </div>

        <div className="p-5 space-y-5">
          <section>
            <div className={label}>Serveur de modèles</div>
            <div className="flex flex-wrap gap-2 mb-3">
              {PRESETS.map((p) => {
                const active = s.provider === p.provider && s.base_url === p.url;
                return (
                  <button
                    key={p.label}
                    className={`h-8 px-4 rounded text-sm border ${
                      active ? "border-accent text-link bg-accent/10" : "border-line text-muted hover:text-fg"
                    }`}
                    onClick={() => {
                      const next = { ...s, provider: p.provider, base_url: p.url };
                      setS(next);
                      load(next);
                    }}
                  >
                    {p.label}
                  </button>
                );
              })}
            </div>
            <div className="grid grid-cols-[11rem_1fr] gap-2">
              <select
                className={field}
                value={s.provider}
                onChange={(e) => setS({ ...s, provider: e.target.value as Provider })}
              >
                <option value="ollama">API Ollama</option>
                <option value="openai">Compatible OpenAI</option>
              </select>
              <input className={field} value={s.base_url} onChange={(e) => setS({ ...s, base_url: e.target.value })} />
            </div>
            {s.provider === "openai" && (
              <input
                className={`${field} mt-2`}
                type="password"
                placeholder="Clé d'API (facultative)"
                value={s.api_key}
                onChange={(e) => setS({ ...s, api_key: e.target.value })}
              />
            )}
            <div className="flex flex-wrap items-center gap-2 mt-3 text-xs">
              <button className="h-8 px-4 rounded bg-raised border border-line hover:bg-hover" onClick={() => load(s)}>
                Tester la connexion
              </button>
              {status.loading && <Spinner className="text-muted" />}
              {!status.loading && !status.error && models.length > 0 && (
                <>
                  <span className={pill}>
                    <CheckDot />
                    {info?.kind ? `${info.kind} · ` : ""}
                    {models.length} modèle{models.length > 1 ? "s" : ""}
                  </span>
                  {info?.context_window != null && (
                    <span className={pill}>
                      <CheckDot />
                      Contexte lu
                    </span>
                  )}
                  {info?.slots != null && (
                    <span className={pill}>
                      <CheckDot />
                      Slots détectés
                    </span>
                  )}
                </>
              )}
              {status.error && <span className="text-bad">{status.error}</span>}
            </div>
          </section>

          <section className="grid grid-cols-2 gap-3">
            <div>
              <label className={label}>Modèle principal</label>
              <select className={field} value={s.model} onChange={(e) => setS({ ...s, model: e.target.value })}>
                {!models.includes(s.model) && <option value={s.model}>{s.model || "—"}</option>}
                {models.map((m) => (
                  <option key={m}>{m}</option>
                ))}
              </select>
            </div>
            <div>
              <label className={label}>Modèle des sous-agents</label>
              <select
                className={field}
                value={s.subagent_model}
                onChange={(e) => setS({ ...s, subagent_model: e.target.value })}
              >
                <option value="">Même modèle</option>
                {models.map((m) => (
                  <option key={m}>{m}</option>
                ))}
              </select>
            </div>
          </section>

          <section className="grid grid-cols-2 gap-3">
            <div>
              <label className={label}>Taille du contexte (tokens)</label>
              <input
                className={field}
                type="number"
                min={2048}
                step={1024}
                value={s.context_window}
                disabled={info?.context_window != null}
                onChange={(e) => setS({ ...s, context_window: Number(e.target.value) || 8192 })}
              />
            </div>
            <div>
              <label className={label}>Sous-agents en parallèle</label>
              <input
                className={field}
                type="number"
                min={1}
                max={16}
                value={s.parallel_agents}
                onChange={(e) => setS({ ...s, parallel_agents: Math.max(1, Number(e.target.value) || 1) })}
              />
            </div>
            <p className="col-span-2 text-xs text-faint leading-5">
              {info?.context_window != null ? (
                <>
                  Valeurs lues sur le serveur llama.cpp : contexte de {info.context_window.toLocaleString("fr-FR")}{" "}
                  tokens par requête (<span className="font-mono">-c</span>) et {info.slots} slot
                  {info.slots && info.slots > 1 ? "s" : ""} (<span className="font-mono">--parallel</span>). Au-delà
                  du nombre de slots, les sous-agents attendraient leur tour.
                </>
              ) : s.provider === "ollama" ? (
                <>
                  Avec Ollama, Willy demande cette taille de contexte au chargement du modèle : plus elle est grande,
                  plus il faut de mémoire. Pour les sous-agents en parallèle, règle aussi{" "}
                  <span className="font-mono">OLLAMA_NUM_PARALLEL</span>.
                </>
              ) : (
                <>Indique la taille de contexte et le parallélisme configurés au lancement du serveur.</>
              )}
            </p>
          </section>
          <section>
            <div className={label}>Recherche dans les documents par le sens (facultatif)</div>
            <div className="grid grid-cols-2 gap-2">
              <input
                className={field}
                placeholder="Modèle d'embeddings, ex. qwen3-embedding"
                value={s.embed_model}
                onChange={(e) => setS({ ...s, embed_model: e.target.value })}
              />
              <input
                className={field}
                placeholder="Serveur (vide = même serveur)"
                value={s.embed_url}
                onChange={(e) => setS({ ...s, embed_url: e.target.value })}
              />
            </div>
            {s.embed_url.trim() !== "" && (
              <input
                className={`${field} mt-2`}
                type="password"
                placeholder="Clé d'API du serveur d'embeddings (facultative)"
                value={s.embed_api_key}
                onChange={(e) => setS({ ...s, embed_api_key: e.target.value })}
              />
            )}
            <p className="text-xs text-faint mt-2 leading-5">
              Sans modèle d'embeddings, l'index des documents cherche par mots-clés. Avec llama.cpp, lance un second
              serveur avec un modèle d'embeddings et <span className="font-mono">--embeddings</span>, par exemple sur
              le port 8081 (<span className="font-mono">http://localhost:8081/v1</span>).
            </p>
          </section>
        </div>

        <div className="flex justify-end gap-2 px-5 py-4 border-t border-line">
          <button className="h-10 px-4 rounded text-sm text-muted hover:text-fg" onClick={onClose}>
            Annuler
          </button>
          <button
            className="h-10 px-5 rounded bg-fg text-bg text-sm font-medium hover:opacity-90"
            onClick={() => onSave(s)}
          >
            Enregistrer
          </button>
        </div>
      </div>
    </div>
  );
}
