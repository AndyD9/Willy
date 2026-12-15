// « Pilotage par un agent » : le serveur MCP local qui laisse Claude Code, Claude Desktop, l'app
// ChatGPT, Gemini CLI… lancer des sessions, regarder le modèle local, le recadrer et répondre aux autorisations.
import { useEffect, useState } from "react";
import { api, type Settings, type SuperviseInfo } from "../../api";
import { APP_NAME, DEFAULT_SUPERVISE_PORT, MCP_NAME } from "../../appId";
import { Copy } from "../icons";
import { SectionTitle, field } from "./fields";

/** Une app qui parle MCP : où mettre l'entrée, et l'entrée. Toutes sauf « HTTP » lancent le programme
 * de Willy (`info.exe`) avec `mcp` (passerelle stdio, voir supervise/bridge.rs) : elles ne gardent
 * pas le jeton. */
interface Client {
  name: string;
  where: string;
  entry: (info: SuperviseInfo) => string;
}

/** `{"<MCP_NAME>": value}` sous `key`, en JSON lisible. */
const jsonEntry = (key: string, value: object) => JSON.stringify({ [key]: { [MCP_NAME]: value } }, null, 2);
const stdio = (exe: string) => ({ command: exe, args: ["mcp"] });

const CLIENTS: Client[] = [
  {
    name: "Claude Code",
    where: "Dans un terminal, une fois pour toutes :",
    entry: ({ exe }) => `claude mcp add --scope user ${MCP_NAME} -- "${exe}" mcp`,
  },
  {
    name: "Claude Desktop",
    where: "Dans claude_desktop_config.json (Réglages → Développeur → Modifier la config), puis relancer Claude :",
    entry: ({ exe }) => jsonEntry("mcpServers", stdio(exe)),
  },
  {
    name: "ChatGPT",
    where: "App ChatGPT sur Mac (et Codex) : à ajouter à ~/.codex/config.toml, puis relancer ChatGPT :",
    // Une chaîne JSON est une chaîne TOML valide (guillemets et barres obliques échappés).
    entry: ({ exe }) => `[mcp_servers.${MCP_NAME}]\ncommand = ${JSON.stringify(exe)}\nargs = ["mcp"]`,
  },
  {
    name: "Gemini CLI",
    where: "Dans un terminal, une fois pour toutes :",
    entry: ({ exe }) => `gemini mcp add --scope user ${MCP_NAME} "${exe}" mcp`,
  },
  {
    name: "OpenCode",
    where: "Dans opencode.json (~/.config/opencode/) :",
    entry: ({ exe }) => jsonEntry("mcp", { type: "local", command: [exe, "mcp"] }),
  },
  {
    name: "VS Code",
    where: "Commande « MCP: Open User Configuration », puis :",
    entry: ({ exe }) => jsonEntry("servers", { type: "stdio", ...stdio(exe) }),
  },
  {
    name: "Autre",
    where: "Cursor, LM Studio, Windsurf… : dans leur fichier mcp.json, au format commun :",
    entry: ({ exe }) => jsonEntry("mcpServers", stdio(exe)),
  },
  {
    name: "HTTP",
    where: `Pour une app qui ne lance pas de programme : l'adresse et l'en-tête. Qui a ce jeton peut faire travailler ${APP_NAME} dans tes projets, commandes comprises.`,
    entry: ({ url, token }) => `${url}\nAuthorization: Bearer ${token}`,
  },
];

/** Un texte à reprendre tel quel, avec son bouton Copier. */
function Copyable({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  async function copy() {
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  }
  return (
    <div className="flex items-start gap-2">
      <pre className="selectable flex-1 min-w-0 font-mono text-xs whitespace-pre-wrap break-all rounded-lg border border-line bg-panel px-3 py-2">
        {text}
      </pre>
      <button className="btn btn-sm shrink-0" onClick={copy}>
        <Copy className="w-3 h-3" /> {copied ? "Copié" : "Copier"}
      </button>
    </div>
  );
}

export function SuperviseSection({ settings: s, onChange }: { settings: Settings; onChange: (patch: Partial<Settings>) => void }) {
  const [info, setInfo] = useState<SuperviseInfo | null>(null);
  const [client, setClient] = useState(CLIENTS[0]);

  useEffect(() => {
    api.superviseInfo().then(setInfo).catch(() => setInfo(null));
  }, []);

  // L'état affiché est celui du serveur au moment de l'ouverture : il suit les réglages enregistrés.
  const changed = info && (info.enabled !== s.supervise_enabled || info.port !== s.supervise_port);

  return (
    <section className="space-y-3">
      <SectionTitle hint="Une app qui parle MCP (Claude Code, Claude Desktop, ChatGPT, Gemini CLI…) fait travailler le modèle local : il lance une session, regarde ce que fait le modèle, le recadre et répond aux demandes d'autorisation. Elle passe par son propre compte (abonnement), sans clé d'API.">
        Pilotage par une app MCP
      </SectionTitle>
      <label className="flex items-start gap-2 text-xs cursor-pointer">
        <input
          type="checkbox"
          className="mt-1"
          checked={s.supervise_enabled}
          onChange={(e) => onChange({ supervise_enabled: e.target.checked })}
        />
        <span>
          Activer le serveur MCP de {APP_NAME}
          <span className="block text-xs text-faint leading-5 mt-1">
            N'écoute que sur cette machine (127.0.0.1), avec un jeton. L'app doit rester ouverte.
          </span>
        </span>
      </label>
      {s.supervise_enabled && (
        <>
          <div className="grid grid-cols-[8rem_1fr] gap-2 items-center">
            <input
              className={field}
              type="number"
              min={1024}
              max={65535}
              value={s.supervise_port}
              onChange={(e) => onChange({ supervise_port: Math.min(65535, Math.max(1024, Number(e.target.value) || DEFAULT_SUPERVISE_PORT)) })}
            />
            <p className="text-xs text-faint leading-5">
              Port.{" "}
              {changed ? (
                "Pris en compte à l'enregistrement."
              ) : info?.error ? (
                <span className="text-bad">{info.error}</span>
              ) : info?.running ? (
                <span className="text-ok">Serveur en route.</span>
              ) : null}
            </p>
          </div>
          {info && (
            <div className="space-y-2">
              <div className="flex flex-wrap gap-1">
                {CLIENTS.map((c) => (
                  <button
                    key={c.name}
                    className={`btn btn-sm ${c === client ? "btn-on" : ""}`}
                    aria-pressed={c === client}
                    onClick={() => setClient(c)}
                  >
                    {c.name}
                  </button>
                ))}
              </div>
              <p className="text-xs text-muted">{client.where}</p>
              <Copyable text={client.entry(info)} />
              <button
                className="btn btn-sm btn-ghost"
                onClick={() => api.superviseNewToken().then(setInfo)}
                title="Seules les apps branchées en HTTP devront reprendre le jeton"
              >
                Nouveau jeton
              </button>
            </div>
          )}
        </>
      )}
    </section>
  );
}
