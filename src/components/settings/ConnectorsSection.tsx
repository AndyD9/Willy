import { useEffect, useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { api, type McpOverview, type McpSecrets, type McpServerConfig, type McpServerStatus } from "../../api";
import { useConfirm } from "../Confirm";
import { Spinner } from "../icons";
import { CATALOG, customServer, isUrl, type CustomForm } from "./connectors";
import { Buttons, Expand, Group, Input, Note, Row, ScopeChoice, scopeLabel } from "./fields";

const STATE_STYLE: Record<McpServerStatus["state"], string> = {
  prêt: "bg-ok",
  erreur: "bg-bad",
  démarrage: "bg-warn",
  "à autoriser": "bg-warn",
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

  if (!projectId)
    return (
      <Group title="Tes connecteurs">
        <Note>Ouvre un projet pour voir et ajouter ses connecteurs.</Note>
      </Group>
    );

  const servers = data?.servers ?? [];
  const suggestions = CATALOG.filter((c) => !servers.some((s) => s.name === c.name));
  const allowed = servers.filter((s) => s.state !== "à autoriser");
  const started = allowed.some((s) => s.state !== "arrêté");
  const brought = servers.some((s) => s.scope === "projet");

  return (
    <>
      <Group
        title="Tes connecteurs"
        actions={
          <>
            {busy && <Spinner className="text-muted" />}
            {allowed.length > 0 && (
              <button className="btn" disabled={busy} onClick={() => run(() => (started ? api.mcpRestart(projectId) : api.mcpStatus(projectId, true)))}>
                {started ? "Relancer" : "Démarrer"}
              </button>
            )}
          </>
        }
      >
        {[error, ...(data?.errors ?? [])].filter(Boolean).map((e) => (
          <Note key={e} tone="bad">
            {e}
          </Note>
        ))}
        {data && servers.length === 0 && <Note>Aucun pour l'instant. Un connecteur donne au modèle les outils d'un service : Figma, Notion, un navigateur…</Note>}
        {data && brought && (
          <Row
            label="Connecteurs de ce projet"
            desc={data.trust === "allowed" ? "Autorisés : Willy les lance." : data.trust === "refused" ? "Refusés : Willy ne les lance pas." : "Ils attendent ton accord."}
            more="Ils viennent du fichier .mcp.json du projet et lancent des programmes sur ton poste. Willy demande une fois par projet : un oui vaut aussi pour ceux que le fichier ajoutera."
          >
            {data.trust === "allowed" ? (
              <button className="btn" disabled={busy} onClick={() => run(() => api.mcpTrust(projectId, false))}>
                Bloquer
              </button>
            ) : (
              <button className="btn btn-primary" disabled={busy} onClick={() => run(() => api.mcpTrust(projectId, true))}>
                Autoriser
              </button>
            )}
          </Row>
        )}
        {servers.map((s) => (
          <Connector
            key={s.name}
            server={s}
            busy={busy}
            open={open === s.name}
            waiting={login === s.name}
            onOpen={() => setOpen(open === s.name ? null : s.name)}
            onConnect={() => connect(s.name)}
            onSecret={(id, value) => run(() => api.mcpSetSecret(projectId, s.name, id, value))}
            onProtect={() => protect(s)}
            onLogout={() => run(() => api.mcpLogout(projectId, s.name))}
            onRemove={() => remove(s)}
          />
        ))}
      </Group>

      <Group title="Ajouter" actions={<ScopeChoice global={global} onChange={setGlobal} />}>
        {suggestions.map((c) => (
          <Row key={c.name} label={c.label} desc={c.hint}>
            <button className="btn" disabled={busy} aria-label={`Ajouter ${c.label}`} onClick={() => add(c.name, c.server)}>
              Ajouter
            </button>
          </Row>
        ))}
        <Row
          label="Autre serveur MCP"
          desc="Par son adresse ou sa commande."
          below={custom && <CustomServer form={custom} busy={busy} callback={data?.oauth_callback} onChange={setCustom} onAdd={addCustom} />}
        >
          <button className="btn" aria-expanded={!!custom} onClick={() => setCustom(custom ? null : EMPTY)}>
            {custom ? "Annuler" : "Configurer…"}
          </button>
        </Row>
      </Group>

      <Group title="Avancé">
        <Row
          label="Fichiers de configuration"
          desc="Variables, en-têtes et arguments."
          more={
            <>
              Même format que Claude Code (<span className="font-mono">mcpServers</span>). <span className="font-mono">{"${VAR}"}</span> y est remplacé par la
              variable d'environnement, et <span className="font-mono">{"${secret:…}"}</span> par un secret gardé dans le trousseau.
            </>
          }
        >
          <button className="btn" onClick={() => reveal(false)}>
            Global
          </button>
          <button className="btn" onClick={() => reveal(true)}>
            Ce projet
          </button>
        </Row>
        <Row
          label="Autorisations"
          desc="Leurs outils demandent ton accord."
          more={
            <>
              Sauf ceux qui se déclarent en lecture seule. Au-delà de 10 outils, le modèle les cherche avec <span className="font-mono">tool_search</span> au
              lieu de tous les recevoir.
            </>
          }
        />
      </Group>
      {confirmNode}
    </>
  );
}

/** Nom affiché d'un connecteur : celui du catalogue, sinon celui de la configuration. */
const labelOf = (name: string) => CATALOG.find((c) => c.name === name)?.label ?? name;

/** Un connecteur : son état, ce qu'il attend de toi, et ses détails une fois ouvert. */
function Connector({
  server: s,
  busy,
  open,
  waiting,
  onOpen,
  onConnect,
  onSecret,
  onProtect,
  onLogout,
  onRemove,
}: {
  server: McpServerStatus;
  busy: boolean;
  open: boolean;
  /** La connexion attend le retour du navigateur. */
  waiting: boolean;
  onOpen: () => void;
  onConnect: () => void;
  onSecret: (id: string, value: string) => void;
  onProtect: () => void;
  onLogout: () => void;
  onRemove: () => void;
}) {
  const label = labelOf(s.name);
  const state = s.state === "prêt" ? `${s.tools.length} outil${s.tools.length > 1 ? "s" : ""}` : s.state === "à connecter" ? "attend ta connexion" : s.state;
  return (
    <Row
      label={label}
      dot={{ color: STATE_STYLE[s.state] ?? "bg-faint", title: s.state }}
      desc={`${scopeLabel(s.scope)} · ${waiting ? "termine la connexion dans ton navigateur" : state}`}
      below={
        <>
          {s.state === "à autoriser" && <p className="px-4 pb-3 text-xs leading-5 text-muted font-mono wrap-anywhere selectable">{s.runs}</p>}
          {s.state !== "à autoriser" && s.missing_secrets.map((m) => (
            <MissingSecret key={m.id} label={m.label} busy={busy} onSave={(value) => onSecret(m.id, value)} />
          ))}
          {s.clear_secrets > 0 && (
            <div className="rule-t">
              <Row
                label={s.clear_secrets > 1 ? `${s.clear_secrets} secrets en clair` : "Un secret en clair"}
                desc="Dans le fichier de configuration."
                dot={{ color: "bg-warn" }}
              >
                <button className="btn" disabled={busy} onClick={onProtect}>
                  Mettre dans le trousseau
                </button>
              </Row>
            </div>
          )}
          {open && (
            <div className="rule-t bg-panel">
              <div className="flex flex-col gap-2 px-4 pt-3 pb-2 text-xs leading-5">
                {s.error && s.state === "erreur" && <p className="text-bad selectable">{s.error}</p>}
                {s.tools.length > 0 && <p className="text-muted font-mono selectable">{s.tools.join(", ")}</p>}
                <p className="text-faint font-mono break-all selectable">
                  {s.transport} · {s.source}
                </p>
                {s.log.length > 0 && (
                  <pre className="max-h-40 overflow-auto -mx-2 px-3 py-2 rounded-md bg-raised font-mono whitespace-pre-wrap selectable">{s.log.slice(-50).join("\n")}</pre>
                )}
              </div>
              <Buttons>
                <button className="btn btn-danger" disabled={busy} onClick={onRemove}>
                  Retirer…
                </button>
                {s.signed_in && (
                  <button className="btn" disabled={busy} onClick={onLogout}>
                    Se déconnecter
                  </button>
                )}
              </Buttons>
            </div>
          )}
        </>
      }
    >
      {waiting ? (
        <>
          <Spinner className="text-muted" />
          <button className="btn" onClick={() => api.mcpLoginCancel()}>
            Annuler
          </button>
        </>
      ) : (
        s.state === "à connecter" && (
          <button className="btn btn-primary" disabled={busy} aria-label={`Se connecter à ${label}`} onClick={onConnect}>
            Se connecter
          </button>
        )
      )}
      <Expand label={`Détails de ${label}`} open={open} onClick={onOpen} />
    </Row>
  );
}

/** Un secret que la configuration désigne et que ce poste n'a pas (il a été saisi ailleurs). */
function MissingSecret({ label, busy, onSave }: { label: string; busy: boolean; onSave: (value: string) => void }) {
  const [value, setValue] = useState("");
  return (
    <form
      className="rule-t"
      onSubmit={(e) => {
        e.preventDefault();
        onSave(value);
      }}
    >
      <Row label={`Il manque : ${label}`} desc="Saisi sur un autre poste, à redonner ici." dot={{ color: "bg-warn" }}>
        <Input aria-label={label} type="password" width="md" className="font-mono" value={value} onChange={(e) => setValue(e.target.value)} />
        <button className="btn btn-primary" disabled={busy || !value.trim()}>
          Enregistrer
        </button>
      </Row>
    </form>
  );
}

/** Un connecteur saisi à la main : une adresse (avec sa connexion), ou une commande. */
function CustomServer({
  form,
  busy,
  callback,
  onChange,
  onAdd,
}: {
  form: CustomForm;
  busy: boolean;
  /** Adresse de retour à déclarer pour un client OAuth. */
  callback: string | undefined;
  onChange: (form: CustomForm) => void;
  onAdd: () => void;
}) {
  const input = (key: keyof CustomForm, label: string, props: { placeholder?: string; type?: string; autoFocus?: boolean } = {}) => (
    <Input
      aria-label={label}
      className="font-mono"
      value={form[key]}
      onChange={(e) => onChange({ ...form, [key]: e.target.value })}
      onKeyDown={(e) => e.key === "Enter" && onAdd()}
      {...props}
    />
  );
  return (
    <div className="rules rule-t bg-panel">
      <Row label="Nom" desc="Lettres, chiffres et tirets.">
        {input("name", "Nom du connecteur", { placeholder: "mon-service", autoFocus: true })}
      </Row>
      <Row label="Adresse ou commande" desc="https://exemple.com/mcp, ou npx -y mon-serveur.">
        {input("target", "Adresse du serveur, ou commande qui le lance")}
      </Row>
      {isUrl(form.target) && (
        <>
          <Row
            label="Jeton d'accès"
            desc="Si le service n'a pas de connexion dans le navigateur."
            more="Envoyé dans l'en-tête Authorization. Gardé dans le trousseau de ce poste : le fichier de configuration n'en contient qu'une référence."
          >
            {input("token", "Jeton d'accès", { type: "password" })}
          </Row>
          <Row
            label="Client OAuth"
            desc="Si le service te fait créer une application."
            more={
              <>
                Déclare-lui l'adresse de retour <span className="font-mono selectable">{callback}</span>. Le secret va dans le trousseau de ce poste, pas dans
                le fichier de configuration.
              </>
            }
          >
            {input("clientId", "Identifiant de client OAuth", { placeholder: "Identifiant" })}
          </Row>
          <Row label="Secret du client" desc="S'il en a un.">
            {input("clientSecret", "Secret du client OAuth", { type: "password" })}
          </Row>
        </>
      )}
      <Buttons>
        <button className="btn btn-primary" disabled={busy} onClick={onAdd}>
          Ajouter
        </button>
      </Buttons>
    </div>
  );
}
