// « Pilotage par un agent » : le serveur MCP local qui laisse Claude Code, Claude Desktop, l'app
// ChatGPT, Gemini CLI… lancer des sessions, regarder le modèle local, le recadrer et répondre aux autorisations.
import { useEffect, useState } from "react";
import { api, type Settings, type SuperviseInfo } from "../../api";
import { APP_NAME, MCP_NAME } from "../../appId";
import { CommitInput, Group, Row, Select, Toggle, Value } from "./fields";
import { numberIn } from "./logic";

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
    where: "Dans un terminal, une fois pour toutes.",
    entry: ({ exe }) => `claude mcp add --scope user ${MCP_NAME} -- "${exe}" mcp`,
  },
  {
    name: "Claude Desktop",
    where: "Dans claude_desktop_config.json (Réglages → Développeur → Modifier la config), puis relancer Claude.",
    entry: ({ exe }) => jsonEntry("mcpServers", stdio(exe)),
  },
  {
    name: "ChatGPT",
    where: "App ChatGPT sur Mac (et Codex) : à ajouter à ~/.codex/config.toml, puis relancer ChatGPT.",
    // Une chaîne JSON est une chaîne TOML valide (guillemets et barres obliques échappés).
    entry: ({ exe }) => `[mcp_servers.${MCP_NAME}]\ncommand = ${JSON.stringify(exe)}\nargs = ["mcp"]`,
  },
  {
    name: "Gemini CLI",
    where: "Dans un terminal, une fois pour toutes.",
    entry: ({ exe }) => `gemini mcp add --scope user ${MCP_NAME} "${exe}" mcp`,
  },
  {
    name: "OpenCode",
    where: "Dans opencode.json (~/.config/opencode/).",
    entry: ({ exe }) => jsonEntry("mcp", { type: "local", command: [exe, "mcp"] }),
  },
  {
    name: "VS Code",
    where: "Commande « MCP: Open User Configuration ».",
    entry: ({ exe }) => jsonEntry("servers", { type: "stdio", ...stdio(exe) }),
  },
  {
    name: "Autre",
    where: "Cursor, LM Studio, Windsurf… : dans leur fichier mcp.json, au format commun.",
    entry: ({ exe }) => jsonEntry("mcpServers", stdio(exe)),
  },
  {
    name: "HTTP",
    where: `Pour une app qui ne lance pas de programme : l'adresse et l'en-tête. Qui a ce jeton peut faire travailler ${APP_NAME} dans tes projets, commandes comprises.`,
    entry: ({ url, token }) => `${url}\nAuthorization: Bearer ${token}`,
  },
];

export function SuperviseSection({ settings: s, onChange }: { settings: Settings; onChange: (patch: Partial<Settings>) => Promise<void> }) {
  const [info, setInfo] = useState<SuperviseInfo | null>(null);
  const [name, setName] = useState(CLIENTS[0].name);
  const [copied, setCopied] = useState(false);
  const client = CLIENTS.find((c) => c.name === name) ?? CLIENTS[0];

  const look = () => api.superviseInfo().then(setInfo, () => setInfo(null));
  useEffect(() => void look(), []);
  // Le serveur suit les réglages dès qu'ils sont enregistrés : on relit son état juste après.
  const save = (patch: Partial<Settings>) => onChange(patch).then(look);

  async function copy(text: string) {
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  }

  return (
    <>
      <Group title="Accès">
        <Row
          label={`Laisser une app piloter ${APP_NAME}`}
          desc="Sur cette machine seulement, avec un jeton."
          more={`Une app qui parle MCP (Claude Code, Claude Desktop, ChatGPT, Gemini CLI…) lance une session, regarde ce que fait le modèle local, le recadre et répond aux demandes d'autorisation. Elle passe par son propre compte, sans clé d'API. ${APP_NAME} doit rester ouvert.`}
        >
          <Toggle label={`Laisser une app piloter ${APP_NAME}`} on={s.supervise_enabled} onChange={(supervise_enabled) => save({ supervise_enabled })} />
        </Row>
        {s.supervise_enabled && (
          <Row label="Port" desc="À changer s'il est déjà pris.">
            {info?.error ? <Value tone="bad">{info.error}</Value> : info?.running && <Value tone="ok">Serveur en route</Value>}
            <CommitInput
              aria-label="Port"
              inputMode="numeric"
              width="sm"
              value={String(s.supervise_port)}
              parse={numberIn(1024, 65535)}
              onCommit={(port) => save({ supervise_port: Math.round(port) })}
            />
          </Row>
        )}
      </Group>
      {s.supervise_enabled && info && (
        <Group title="Brancher une app">
          <Row
            label="App"
            desc={client.where}
            below={<pre className="selectable mx-2 mb-2 px-3 py-2 rounded-md bg-raised font-mono text-xs leading-5 whitespace-pre-wrap break-all">{client.entry(info)}</pre>}
          >
            <Select
              label="App à brancher"
              width="sm"
              value={name}
              onChange={(v) => {
                setName(v);
                setCopied(false);
              }}
            >
              {CLIENTS.map((c) => (
                <option key={c.name}>{c.name}</option>
              ))}
            </Select>
            <button className="btn btn-primary" onClick={() => copy(client.entry(info))}>
              {copied ? "Copié" : "Copier"}
            </button>
          </Row>
          <Row label="Jeton" desc="En changer oblige les apps branchées en HTTP à le reprendre.">
            <button className="btn" onClick={() => api.superviseNewToken().then(setInfo)}>
              Nouveau jeton
            </button>
          </Row>
        </Group>
      )}
    </>
  );
}
