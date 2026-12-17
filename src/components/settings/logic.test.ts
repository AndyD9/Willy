import { describe, expect, it } from "vitest";
import type { Bot, Role, RoleName, Server, Settings } from "../../api";
import { leza, zabrico } from "../../bots.test-data";
import { DEFAULT_SUPERVISE_PORT } from "../../appId";
import {
  botChoice,
  choiceValue,
  commandLine,
  customAgent,
  detectedContext,
  fromChoice,
  keyWarning,
  priceText,
  sameOrigin,
  withSoftware,
  isCustomAgent,
  mainServerId,
  modelOn,
  modelWarnings,
  newBot,
  numberIn,
  parseCommandLine,
  roleChoice,
  roleServer,
  softwareOf,
  withoutServer,
  type Probe,
} from "./logic";

const server = (id: string, provider: Server["provider"] = "openai"): Server => ({
  id,
  name: id.toUpperCase(),
  provider,
  base_url: "http://localhost",
  key: "",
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
    keep_awake: false,
    bots: [],
    bot_replies: 6,
    overseer_sessions: 2,
    overseer_launches: 5,
    default_bot: "",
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
  info: { context_window: null, max_context: null, slots: null, kind, vision: null, tools: null, max_output: null, price: null },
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

describe("newBot", () => {
  it("prend un nom libre et une couleur que personne n'a", () => {
    const first = newBot([zabrico, leza], "b1");
    expect([first.name, first.color, first.engine.kind]).toEqual(["Nouveau bot", "blue", "model"]);
    expect(newBot([zabrico, leza, first], "b2")).toMatchObject({ id: "b2", name: "Nouveau bot 2", color: "green" });
    expect(newBot([zabrico, leza, { ...first, retired: true }], "b3")).toMatchObject({ name: "Nouveau bot", color: "blue" });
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
      "A (llama.cpp) ne sert qu'un modèle : les rôles et les bots qui en demandent un autre recevront quand même celui-là.",
    ]);
    // Le serveur en sert plusieurs : pas d'alerte.
    expect(modelWarnings(s, { a: probe(["m", "petit"], "llama.cpp") })).toEqual([]);
  });

  it("Ollama garde plusieurs modèles en mémoire", () => {
    const s = settings([server("a", "ollama")], { summary: role("", "petit"), subagent: role("", "moyen") });
    expect(modelWarnings(s, {})).toEqual([
      "A (Ollama) devra garder 3 modèles en mémoire, ou les recharger à chaque changement de rôle ou de bot.",
    ]);
  });

  it("compte le modèle propre à un bot", () => {
    const s = settings([server("a", "ollama"), server("b", "ollama")], {});
    const ask = (engine: Bot["engine"]) => modelWarnings({ ...s, bots: [{ ...zabrico, engine }] }, {});
    expect(ask({ kind: "model", ...role("", "autre") })).toHaveLength(1);
    expect(ask({ kind: "model", ...role("", "") })).toEqual([]);
    expect(ask({ kind: "model", ...role("b", "autre") })).toEqual([]);
    expect(ask({ kind: "cli", agent: "claude", model: "opus" })).toEqual([]);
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
    const info = { context_window: null, max_context: null, slots: null, kind: null, vision: null, tools: null, max_output: null, price: null };
    expect(detectedContext(info, 8192)).toBe(8192);
    expect(detectedContext({ ...info, context_window: 32768 }, 8192)).toBe(32768);
    // La limite d'un modèle n'abaisse pas le contexte demandé au serveur.
    expect(detectedContext({ ...info, max_context: 4096 }, 8192)).toBe(8192);
    expect(detectedContext({ ...info, max_context: 131072 }, 8192)).toBe(8192);
  });
});

describe("serveur et modèle d'un rôle, en un seul choix", () => {
  it("fait l'aller-retour, et suit l'agent principal sans modèle", () => {
    const s = settings([server("a"), server("b")], { main: role("a", "gros"), title: role("b", "petit:4b"), summary: role("b", "") });
    expect(fromChoice(roleChoice(s, "title"))).toMatchObject({ server: "b", model: "petit:4b", context_window: null, tools: null });
    expect(roleChoice(s, "summary")).toBe("");
    expect(fromChoice("")).toMatchObject({ server: "", model: "", tools: null });
  });

  it("un rôle sans serveur à lui est sur celui de l'agent principal", () => {
    const s = settings([server("a"), server("b")], { main: role("b", "gros"), title: role("", "petit") });
    expect(fromChoice(roleChoice(s, "title"))).toMatchObject({ server: "b", model: "petit" });
  });
});

describe("logiciel d'un serveur", () => {
  it("se devine au protocole et au port", () => {
    expect(softwareOf({ provider: "ollama", base_url: "http://nas:9999" })).toBe("Ollama");
    expect(softwareOf({ provider: "openai", base_url: "http://nas:8080/v1" })).toBe("llama.cpp");
    expect(softwareOf({ provider: "openai", base_url: "https://api.exemple.com/v1" })).toBe("Autre");
    expect(softwareOf({ provider: "openai", base_url: "" })).toBe("Autre");
    expect(softwareOf({ provider: "openai", base_url: "https://api.venice.ai/api/v1/" })).toBe("Venice");
    expect(softwareOf({ provider: "openai", base_url: "https://api.venice.ai.exemple.com/v1" })).toBe("Autre");
  });

  it("donne son nom et son adresse au serveur, sans toucher à un nom choisi", () => {
    const fresh = { ...server("x"), name: "Serveur 2" };
    const venice = withSoftware(fresh, "Venice");
    expect(venice).toMatchObject({ name: "Venice", base_url: "https://api.venice.ai/api/v1", provider: "openai", slots: 4 });
    expect(withSoftware(venice, "Ollama")).toMatchObject({ name: "Ollama", provider: "ollama" });
    expect(withSoftware(venice, "Autre")).toMatchObject({ name: "Venice", base_url: venice.base_url });
    expect(withSoftware({ ...fresh, name: "Le mien" }, "OpenRouter").name).toBe("Le mien");
  });

  it("dit quand la clé manque, ou partirait en clair", () => {
    const at = (base_url: string) => ({ base_url });
    expect(keyWarning(at("https://openrouter.ai/api/v1"), false)).toContain("OpenRouter");
    expect(keyWarning(at("https://openrouter.ai/api/v1"), true)).toBeNull();
    expect(keyWarning(at("http://api.exemple.com/v1"), true)).toContain("pas chiffrée");
    expect(keyWarning(at("http://localhost:8080/v1"), true)).toBeNull();
    expect(keyWarning(at("https://api.exemple.com/v1"), false)).toBeNull();
    expect(sameOrigin("https://a.fr/v1", "https://a.fr/api")).toBe(true);
    expect(sameOrigin("https://a.fr/v1", "http://a.fr/v1")).toBe(false);
    expect(sameOrigin("", "")).toBe(false);
  });

  it("dit le prix comme on le lit", () => {
    expect(priceText({ input: 1.75, output: 5.5 })).toBe("1,75 $ lus, 5,50 $ écrits par million de tokens");
    expect(priceText({ input: 0.025, output: 0.36 })).toBe("0,025 $ lus, 0,36 $ écrits par million de tokens");
    expect(priceText({ input: 0, output: 0 })).toBe("gratuit");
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
});

describe("nombre saisi", () => {
  it("accepte la virgule, reste dans les bornes, et refuse le reste", () => {
    const parse = numberIn(0, 2);
    expect(parse("0,7")).toBe(0.7);
    expect(parse(" 1.5 ")).toBe(1.5);
    expect(parse("9")).toBe(2);
    expect(parse("-1")).toBe(0);
    expect(parse("")).toBeUndefined();
    expect(parse("chaud")).toBeUndefined();
  });
});

describe("les bots et leurs modèles", () => {
  const bot = (over: Partial<Role>): Bot => ({ ...zabrico, engine: { kind: "model", ...role("", ""), ...over } });
  const engine = (b: Bot) => b.engine as Extract<Bot["engine"], { kind: "model" }>;

  it("un bot sans modèle à lui suit l'agent principal", () => {
    const s = settings([server("a"), server("b")], {});
    expect(botChoice(s, engine(bot({})))).toBe("");
    expect(botChoice(s, engine(bot({ model: "grand" })))).toBe(choiceValue("a", "grand"));
    expect(botChoice(s, engine(bot({ server: "b", model: "grand" })))).toBe(choiceValue("b", "grand"));
  });

  it("retirer un serveur ramène ses bots au serveur principal", () => {
    const s = { ...settings([server("a"), server("b")], {}), bots: [bot({ server: "b", model: "grand" }), leza] };
    expect(withoutServer(s, "b").bots).toEqual([bot({ server: "", model: "grand" }), leza]);
  });
});
