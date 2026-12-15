import { useEffect, useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, type McpOverview, type McpSecrets, type McpServerConfig, type McpServerStatus } from "../../api";
import { useConfirm } from "../Confirm";
import { Chevron, Plus, Refresh, Spinner, Trash } from "../icons";
import { CATALOG, customServer, isUrl, type CustomForm } from "./connectors";
import { field, label, ScopeToggle, SectionTitle } from "./fields";

const STATE_STYLE: Record<McpServerStatus["state"], string> = {
  prêt: "bg-ok",
  erreur: "bg-bad",
  démarrage: "bg-warn",
  "à connecter": "bg-warn",
  "secret manquant": "bg-warn",
  arrêté: "bg-faint",
};

const EMPTY: CustomForm = { name: "", target: "", token: "", clientId: "", clientSecret: "" };

/**
 * Connecteurs du projet actif (serveurs MCP) : en ajouter depuis le catalogue ou à la main, s'y
 * connecter, voir leurs outils et leur journal, les retirer.
 */
export function ConnectorsSection({ projectId }: { projectId: string | null }) {
  const [data, setData] = useState<McpOverview | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  /** Rangement d'un nouveau connecteur : tous les projets, ou le `.mcp.json` de celui-ci. */
  const [global, setGlobal] = useState(true);
  const [custom, setCustom] = useState<CustomForm | null>(null);
  /** Connecteur dont la connexion attend le retour du navigateur. */
  const [login, setLogin] = useState<string | null>(null);
  /** Secrets en cours de saisie, par identifiant. */
  const [typed, setTyped] = useState<Record<string, string>>({});
  const [confirm, confirmNode] = useConfirm();

  /** Lance une action qui rend l'état des connecteurs ; dit si elle a réussi. */
  async function run(action: () => Promise<McpOverview>) {
    setBusy(true);
    setError(null);
    try {
      setData(await action());
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => {
    setData(null);
    if (projectId) run(() => api.mcpStatus(projectId, false));
  }, [projectId]);

  // Quitter la page n'attend pas le navigateur : la connexion en cours est abandonnée.
  useEffect(() => () => void api.mcpLoginCancel(), []);

  async function reveal(project: boolean) {
    try {
      await revealItemInDir(await api.mcpConfigFile(project ? projectId : null));
    } catch (e) {
      setError(String(e));
    }
  }

  async function add(name: string, server: McpServerConfig, secrets: McpSecrets = {}) {
    if (!projectId) return;
    if (await run(() => api.mcpAdd(projectId, global, name, server, secrets))) {
      setCustom(null);
      setOpen(name);
    }
  }

  function addCustom() {
    if (!custom) return;
    const r = customServer(custom);
    if ("error" in r) setError(r.error);
    else add(custom.name.trim(), r.server, r.secrets);
  }

  async function connect(name: string) {
    if (!projectId) return;
    setLogin(name);
    await run(() => api.mcpLogin(projectId, name));
    setLogin(null);
  }

  async function remove(s: McpServerStatus) {
    if (!projectId) return;
    const ok = await confirm({
      title: `Retirer ${s.name} ?`,
      message: `Le connecteur est retiré de ${s.source}${s.signed_in ? ", et sa connexion est oubliée" : ""}. Ses outils ne seront plus proposés au modèle.`,
      confirmLabel: "Retirer",
      danger: true,
    });
    if (ok) run(() => api.mcpRemove(projectId, s.name));
  }

  async function protect(s: McpServerStatus) {
    if (!projectId) return;
    const shared =
      s.scope === "projet"
        ? " Ce fichier appartient au projet : sur un autre poste qui l'utilise (dépôt partagé), Willy demandera de ressaisir chaque secret une fois."
        : "";
    const ok = await confirm({
      title: `Mettre les secrets de ${s.name} dans le trousseau ?`,
      message: `Dans ${s.source}, chaque secret en clair est remplacé par une référence ; sa valeur va dans le trousseau de ce poste.${shared}`,
      confirmLabel: "Mettre dans le trousseau",
    });
    if (ok) run(() => api.mcpProtect(projectId, s.name));
  }

  if (!projectId) {
    return <p className="text-xs text-faint">Ouvre un projet pour voir et ajouter ses connecteurs.</p>;
  }

  const servers = data?.servers ?? [];
  const suggestions = CATALOG.filter((c) => !servers.some((s) => s.name === c.name));
  const started = servers.some((s) => s.state !== "arrêté");

  return (
    <>
      <section className="space-y-3">
        <div className="flex items-center gap-2">
          <h3 className="label">Connecteurs du projet</h3>
          {busy && <Spinner className="text-muted" />}
          {servers.length > 0 && (
            <button
              className="ml-auto btn"
              disabled={busy}
              onClick={() => run(() => (started ? api.mcpRestart(projectId) : api.mcpStatus(projectId, true)))}
            >
              <Refresh /> {started ? "Relancer" : "Démarrer"}
            </button>
          )}
        </div>
        <p className="text-xs text-faint leading-5">
          Un connecteur donne au modèle les outils d'un service (Figma, Notion, un navigateur…) par le protocole MCP.
          Ses outils demandent ton autorisation, sauf ceux qui se déclarent en lecture seule. Au-delà de 10 outils, le
          modèle les cherche avec <span className="font-mono">tool_search</span> au lieu de tous les recevoir.
        </p>
        {error && <p className="text-xs text-bad selectable">{error}</p>}
        {data?.errors.map((e) => (
          <p key={e} className="text-xs text-bad selectable">
            {e}
          </p>
        ))}
        {data && servers.length === 0 && <p className="text-xs text-faint">Aucun connecteur pour ce projet.</p>}
        <div className="space-y-1">
          {servers.map((s) => (
            <div key={s.name} className="rounded-lg border border-line">
              <div className="flex items-stretch">
                <button
                  className="flex-1 min-w-0 flex items-center gap-2 h-8 px-3 text-xs hover:bg-hover"
                  aria-expanded={open === s.name}
                  onClick={() => setOpen(open === s.name ? null : s.name)}
                >
                  <span className={`mark ${STATE_STYLE[s.state] ?? "bg-faint"}`} title={s.state} />
                  <span className="text-fg">{s.name}</span>
                  <span className="text-faint">{s.scope}</span>
                  <span className="text-faint font-mono truncate min-w-0">{s.transport}</span>
                  <span className="ml-auto shrink-0 text-faint">
                    {s.state === "prêt" ? `${s.tools.length} outil${s.tools.length > 1 ? "s" : ""}` : s.state}
                  </span>
                  <Chevron open={open === s.name} className="text-faint" />
                </button>
                {s.state === "à connecter" && login !== s.name && (
                  <button className="btn btn-primary h-8 border-0" disabled={busy} onClick={() => connect(s.name)}>
                    Se connecter
                  </button>
                )}
              </div>
              {login === s.name && (
                <div className="flex items-center gap-2 px-3 pb-2 text-xs text-muted" role="status">
                  <Spinner /> Termine la connexion dans ton navigateur.
                  <button className="ml-auto btn btn-sm" onClick={() => api.mcpLoginCancel()}>
                    Annuler
                  </button>
                </div>
              )}
              {s.missing_secrets.map((m) => (
                <form
                  key={m.id}
                  className="px-3 pb-2 space-y-1"
                  onSubmit={(e) => {
                    e.preventDefault();
                    run(() => api.mcpSetSecret(projectId, s.name, m.id, typed[m.id] ?? "")).then(
                      (ok) => ok && setTyped(({ [m.id]: _saved, ...rest }) => rest),
                    );
                  }}
                >
                  <label className="block">
                    <span className={label}>
                      Ce poste n'a pas le {m.label} de ce connecteur (il a été saisi ailleurs). Saisis-le ici :
                    </span>
                    <span className="flex gap-2">
                      <input
                        className={`${field} font-mono`}
                        type="password"
                        value={typed[m.id] ?? ""}
                        onChange={(e) => setTyped({ ...typed, [m.id]: e.target.value })}
                      />
                      <button className="btn btn-primary shrink-0" disabled={busy || !(typed[m.id] ?? "").trim()}>
                        Enregistrer
                      </button>
                    </span>
                  </label>
                </form>
              ))}
              {s.clear_secrets > 0 && (
                <div className="flex items-center gap-3 px-3 pb-2 text-xs text-warn">
                  <span className="flex-1 min-w-0 leading-5">
                    {s.clear_secrets > 1 ? `${s.clear_secrets} secrets sont écrits` : "Un secret est écrit"} en clair dans
                    le fichier de configuration.
                  </span>
                  <button className="btn btn-sm shrink-0" disabled={busy} onClick={() => protect(s)}>
                    Mettre dans le trousseau
                  </button>
                </div>
              )}
              {open === s.name && (
                <div className="px-3 pb-2 space-y-2 text-xs">
                  {s.error && s.state === "erreur" && <div className="text-bad selectable">{s.error}</div>}
                  {s.tools.length > 0 && <div className="text-muted font-mono selectable">{s.tools.join(", ")}</div>}
                  <div className="text-faint font-mono truncate" title={s.source}>
                    {s.source}
                  </div>
                  {s.log.length > 0 && (
                    <pre className="max-h-40 overflow-auto bg-panel rounded-lg border border-line p-2 font-mono text-xs text-faint whitespace-pre-wrap selectable">
                      {s.log.slice(-50).join("\n")}
                    </pre>
                  )}
                  <div className="flex gap-2">
                    {s.signed_in && (
                      <button className="btn btn-sm" disabled={busy} onClick={() => run(() => api.mcpLogout(projectId, s.name))}>
                        Se déconnecter
                      </button>
                    )}
                    <button className="btn btn-sm" disabled={busy} onClick={() => remove(s)}>
                      <Trash className="w-3 h-3" /> Retirer
                    </button>
                  </div>
                </div>
              )}
            </div>
          ))}
        </div>
      </section>

      <section className="space-y-3">
        <SectionTitle hint="Les services distants ouvrent ton navigateur pour la connexion ; Willy garde le jeton dans le trousseau de ce poste.">
          Ajouter un connecteur
        </SectionTitle>
        <ScopeToggle global={global} onChange={setGlobal} />
        <div className="rounded-lg overflow-hidden border border-line divide-y divide-line">
          {suggestions.map((c) => (
            <div key={c.name} className="flex items-center gap-3 px-3 py-2">
              <div className="flex-1 min-w-0">
                <div className="text-xs text-fg">{c.label}</div>
                <div className="text-xs text-faint leading-5">{c.hint}</div>
              </div>
              <button className="btn btn-sm shrink-0" disabled={busy} onClick={() => add(c.name, c.server)}>
                <Plus className="w-3 h-3" /> Ajouter
              </button>
            </div>
          ))}
          {custom ? (
            <div className="px-3 py-3 space-y-3">
              <div className="grid grid-cols-3 gap-3">
                <label>
                  <span className={label}>Nom</span>
                  <input
                    className={`${field} font-mono`}
                    value={custom.name}
                    placeholder="mon-service"
                    autoFocus
                    onChange={(e) => setCustom({ ...custom, name: e.target.value })}
                  />
                </label>
                <label className="col-span-2">
                  <span className={label}>Adresse du serveur, ou commande qui le lance</span>
                  <input
                    className={`${field} font-mono`}
                    value={custom.target}
                    placeholder="https://exemple.com/mcp  ·  npx -y mon-serveur-mcp"
                    onChange={(e) => setCustom({ ...custom, target: e.target.value })}
                    onKeyDown={(e) => e.key === "Enter" && addCustom()}
                  />
                </label>
              </div>
              {isUrl(custom.target) && (
                <label className="block">
                  <span className={label}>Jeton d'accès (seulement si le service n'a pas de connexion dans le navigateur)</span>
                  <input
                    className={`${field} font-mono`}
                    type="password"
                    value={custom.token}
                    onChange={(e) => setCustom({ ...custom, token: e.target.value })}
                  />
                  <span className="block mt-1 text-xs text-faint leading-5">
                    Envoyé dans l'en-tête Authorization. Gardé dans le trousseau de ce poste : le fichier de
                    configuration n'en contient qu'une référence.
                  </span>
                </label>
              )}
              {isUrl(custom.target) && (
                <div className="space-y-1">
                  <div className="grid grid-cols-2 gap-3">
                    <label>
                      <span className={label}>Identifiant de client OAuth</span>
                      <input
                        className={`${field} font-mono`}
                        value={custom.clientId}
                        onChange={(e) => setCustom({ ...custom, clientId: e.target.value })}
                      />
                    </label>
                    <label>
                      <span className={label}>Secret du client (s'il en a un)</span>
                      <input
                        className={`${field} font-mono`}
                        type="password"
                        value={custom.clientSecret}
                        onChange={(e) => setCustom({ ...custom, clientSecret: e.target.value })}
                      />
                    </label>
                  </div>
                  <p className="text-xs text-faint leading-5">
                    Seulement si le service te fait créer une application OAuth toi-même : déclare-lui l'adresse de
                    retour <span className="font-mono selectable">{data?.oauth_callback}</span>. Le secret va dans le
                    trousseau de ce poste, pas dans le fichier de configuration.
                  </p>
                </div>
              )}
              <div className="flex gap-2">
                <button className="btn btn-primary" disabled={busy} onClick={addCustom}>
                  Ajouter
                </button>
                <button className="btn" onClick={() => setCustom(null)}>
                  Annuler
                </button>
              </div>
            </div>
          ) : (
            <button className="w-full flex items-center gap-2 h-8 px-3 text-xs text-muted hover:text-fg hover:bg-hover" onClick={() => setCustom(EMPTY)}>
              <Plus className="w-3 h-3" /> Autre serveur MCP…
            </button>
          )}
        </div>
      </section>

      <section className="space-y-3">
        <SectionTitle
          hint={
            <>
              Même format que Claude Code (<span className="font-mono">mcpServers</span>) : variables d'environnement,
              en-têtes et arguments se règlent dans le fichier. <span className="font-mono">{"${VAR}"}</span> y est
              remplacé par la variable d'environnement, et <span className="font-mono">{"${secret:…}"}</span> par
              un secret gardé dans le trousseau.
            </>
          }
        >
          Fichiers de configuration
        </SectionTitle>
        <div className="flex gap-2">
          <button className="btn" onClick={() => reveal(false)}>
            Fichier global
          </button>
          <button className="btn" onClick={() => reveal(true)}>
            .mcp.json du projet
          </button>
        </div>
      </section>
      {confirmNode}
    </>
  );
}
