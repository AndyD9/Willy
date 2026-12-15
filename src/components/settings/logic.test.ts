import { describe, expect, it } from "vitest";
import type { Role, RoleName, Server, Settings } from "../../api";
import { DEFAULT_SUPERVISE_PORT } from "../../appId";
import {
  commandLine,
  customAgent,
  detectedContext,
  isCustomAgent,
  mainServerId,
  modelOn,
  modelWarnings,
  parseCommandLine,
  roleServer,
  takeDetected,
  withoutEmptyAgents,
  withoutServer,
  type Probe,
} from "./logic";

const server = (id: string, provider: Server["provider"] = "openai"): Server => ({
  id,
  name: id.toUpperCase(),
  provider,
  base_url: "http://localhost",
  api_key: "",
  context_window: 8192,
  slots: 1,
});

const role = (server: string, model: string): Role => ({ server, model, thinking: "", temperature: null, max_tokens: null, images: "" });

function settings(servers: Server[], roles: Partial<Record<RoleName, Role>>): Settings {
  return {
    servers,
    roles: {
      main: role("", "m"),
      subagent: role("", ""),
      summary: role("", ""),
      title: role("", ""),
      embed: role("", ""),
      ...roles,
    },
    permission_mode: "manual",
    parallel_agents: 1,
    supervise_enabled: false,
    supervise_port: DEFAULT_SUPERVISE_PORT,
    pin_slots: false,
    auto_split: false,
    show_images: true,
    image_detail: "",
    useful_context: 0,
    agents: [],
  };
}

const probe = (models: string[], kind: string | null): Probe => ({
  loading: false,
  error: null,
  models,
  info: { context_window: null, max_context: null, slots: null, kind },
});

describe("serveur de chaque rôle", () => {
  it("prend le premier serveur quand l'agent principal n'en a pas", () => {
    const s = settings([server("a"), server("b")], {});
    expect(mainServerId(s)).toBe("a");
    expect(roleServer(s, "summary").id).toBe("a");
  });

  it("un rôle sans serveur suit l'agent principal", () => {
    const s = settings([server("a"), server("b")], { main: role("b", "m"), title: role("a", "") });
    expect(roleServer(s, "subagent").id).toBe("b");
    expect(roleServer(s, "title").id).toBe("a");
  });

  it("un serveur disparu revient au premier", () => {
    const s = settings([server("a")], { summary: role("x", "") });
    expect(roleServer(s, "summary").id).toBe("a");
  });
});

describe("modelWarnings", () => {
  it("rien si chaque serveur ne sert qu'un modèle", () => {
    const s = settings([server("a")], { subagent: role("", "m") });
    expect(modelWarnings(s, {})).toEqual([]);
  });

  it("llama.cpp ne sert qu'un modèle", () => {
    const s = settings([server("a")], { summary: role("", "petit") });
    expect(modelWarnings(s, { a: probe(["m"], "llama.cpp") })).toEqual([
      "A (llama.cpp) ne sert qu'un modèle : les rôles qui en demandent un autre recevront quand même celui-là.",
    ]);
    // Le serveur en sert plusieurs : pas d'alerte.
    expect(modelWarnings(s, { a: probe(["m", "petit"], "llama.cpp") })).toEqual([]);
  });

  it("Ollama garde plusieurs modèles en mémoire", () => {
    const s = settings([server("a", "ollama")], { summary: role("", "petit"), subagent: role("", "moyen") });
    expect(modelWarnings(s, {})).toEqual([
      "A (Ollama) devra garder 3 modèles en mémoire, ou les recharger à chaque changement de rôle.",
    ]);
  });

  it("ignore les embeddings et les titres sans modèle", () => {
    const s = settings([server("a", "ollama")], { embed: role("", "emb"), title: role("", "") });
    expect(modelWarnings(s, {})).toEqual([]);
  });
});

describe("withoutServer", () => {
  it("retire le serveur et renvoie ses rôles au serveur principal", () => {
    const s = settings([server("a"), server("b")], { main: role("b", "m"), summary: role("b", "") });
    const next = withoutServer(s, "b");
    expect(next.servers.map((x) => x.id)).toEqual(["a"]);
    expect(next.roles.main.server).toBe("a");
    expect(next.roles.summary.server).toBe("");
  });
});

describe("ce que le serveur annonce", () => {
  it("le modèle qui fait foi est celui du premier rôle du serveur", () => {
    const s = settings([server("a"), server("b")], { main: role("a", "gros"), subagent: role("b", "petit"), summary: role("b", "") });
    expect(modelOn(s, "a")).toBe("gros");
    expect(modelOn(s, "b")).toBe("petit");
    expect(modelOn(settings([server("a"), server("b")], { main: role("a", "gros") }), "b")).toBeUndefined();
  });

  it("le contexte annoncé remplace celui des réglages, dans la limite du modèle", () => {
    const info = { context_window: null, max_context: null, slots: null, kind: null };
    expect(detectedContext(info, 8192)).toBe(8192);
    expect(detectedContext({ ...info, context_window: 32768 }, 8192)).toBe(32768);
    expect(detectedContext({ ...info, max_context: 4096 }, 8192)).toBe(4096);
    expect(detectedContext({ ...info, max_context: 131072 }, 8192)).toBe(8192);
  });
});

describe("valeurs lues pendant que les réglages sont ouverts", () => {
  it("reprend contexte et slots sans toucher aux modifications en cours", () => {
    const cur = settings([{ ...server("a"), name: "Renommé", context_window: 8192, slots: 1 }], { main: role("a", "nouveau") });
    const live = settings([{ ...server("a"), context_window: 32768, slots: 3 }], {
      main: role("a", "ancien"),
      subagent: { ...role("a", "petit"), context_window: 4096 },
    });
    const s = takeDetected(cur, live);
    expect(s.servers[0]).toMatchObject({ name: "Renommé", context_window: 32768, slots: 3 });
    expect(s.roles.main.model).toBe("nouveau");
    expect(s.roles.subagent.context_window).toBe(4096);
  });
});

describe("agents CLI ajoutés à la main", () => {
  it("découpe une ligne de commande en programme et arguments", () => {
    expect(parseCommandLine("  aider   --model  sonnet ")).toEqual({ command: "aider", args: ["--model", "sonnet"] });
    expect(parseCommandLine("")).toEqual({ command: "", args: [] });
    expect(commandLine("aider", ["--model", "sonnet"])).toBe("aider --model sonnet");
    expect(commandLine("aider", [])).toBe("aider");
  });

  it("distingue un agent ajouté à la main d'un préréglage", () => {
    const a = customAgent(["custom-1"]);
    expect(isCustomAgent(a)).toBe(true);
    expect(a.id).not.toBe("custom-1");
    expect(a.keep_api_keys).toBe(false);
    expect(isCustomAgent({ ...a, id: "claude" })).toBe(false);
  });

  it("n'enregistre pas un agent sans commande, et nomme celui qui n'a pas de nom", () => {
    const empty = customAgent([]);
    const unnamed = { ...customAgent([empty.id]), command: "aider" };
    const kept = withoutEmptyAgents({ ...settings([server("a")], {}), agents: [empty, unnamed] }).agents;
    expect(kept.map((a) => [a.id, a.name])).toEqual([[unnamed.id, "aider"]]);
  });
});
