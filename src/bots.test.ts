import { describe, expect, it } from "vitest";
import { ASSISTANT_PROJECT, type AgentInfo, type Bot, type Server, type Session, type Settings } from "./api";
import { speakerName } from "./appHelpers";
import type { Block } from "./blocks";
import { aiOf, botOf, defaultBot, goesOut, inSession, isHome, lastAuthor, leadChoices, leadName, onlyTalks, paidUse, readyBots, sharesHistory, whereOf, whyMissing } from "./bots";
import { botList, leza, zabrico } from "./bots.test-data";

const claude: AgentInfo = { id: "claude", name: "Claude Code", found: true, chat: true, models: true };
const codex: AgentInfo = { id: "codex", name: "Codex", found: true, chat: true, models: true };
const opencode: AgentInfo = { id: "opencode", name: "OpenCode", found: true, chat: false, models: false };
const server = (id: string, name: string, base_url: string) => ({ id, name, base_url }) as Server;
const servers = [server("a", "llama.cpp", "http://localhost:8080/v1"), server("v", "Venice", "https://api.venice.ai/api/v1")];
const settings = (model: string, over: Partial<Settings> = {}) => ({ roles: { main: { model, server: "" } }, servers, bots: botList, default_bot: "zabrico", ...over }) as unknown as Settings;
/** Un bot par un modèle de ce serveur. */
const on = (id: string, model = "grand"): Bot => ({ ...zabrico, id: "z", name: "Zandoli", engine: { ...zabrico.engine, server: id, model } as Bot["engine"] });
const ids = (list: { id: string }[]) => list.map((b) => b.id);
const user: Block = { kind: "user", text: "Salut", attachments: [] };
const reply = (bot: string): Block => ({ kind: "assistant", text: "ok", reasoning: "", streaming: false, bot });

describe("les bots", () => {
  it("ne répondent que si leur IA est là : un modèle choisi, un agent CLI installé", () => {
    expect(ids(readyBots(settings("qwen"), [claude]))).toEqual(["zabrico", "leza"]);
    expect(ids(readyBots(settings(""), [claude]))).toEqual(["leza"]);
    expect(ids(readyBots(settings("qwen"), [{ ...claude, found: false }]))).toEqual(["zabrico"]);
    expect(readyBots(null, [claude])).toEqual([]);
  });

  it("disent ce qui leur manque pour répondre", () => {
    const pelikan: Bot = { ...leza, id: "pelikan", engine: { kind: "cli", agent: "codex", model: "" } };
    const why = (bot: Bot, model: string, agents: AgentInfo[]) => whyMissing(bot, settings(model), agents);
    expect(why(leza, "qwen", [claude])).toBeNull();
    expect(why(leza, "qwen", [{ ...claude, found: false }])).toBe("Claude Code n'est pas installé");
    expect(why(pelikan, "qwen", [codex])).toBeNull();
    const alone: Bot = { ...pelikan, engine: { kind: "cli", agent: "opencode", model: "" } };
    expect(why(alone, "qwen", [opencode])).toBe("OpenCode ne répond pas encore dans le fil");
    expect(why(zabrico, "", [])).toContain("Aucun modèle");
  });

  it("nomment leur IA : le modèle des réglages, le leur, ou leur agent CLI", () => {
    expect(aiOf(zabrico, settings("qwen"), [])).toBe("qwen");
    expect(aiOf({ ...zabrico, engine: { ...zabrico.engine, model: "grand" } as typeof zabrico.engine }, settings("qwen"), [])).toBe("grand");
    expect(aiOf(leza, settings("qwen"), [claude])).toBe("Claude Code");
  });

  it("prennent dans une session le modèle qu'elle leur choisit, et y gardent leurs réglages", () => {
    const s = settings("qwen");
    const session = { models: { leza: { server: "", model: "opus" }, zabrico: { server: "v", model: "grand" } } } as unknown as Session;
    expect(inSession(leza, session, s).engine).toEqual({ kind: "cli", agent: "claude", model: "opus" });
    const seen = inSession({ ...zabrico, engine: { ...zabrico.engine, thinking: "on", tools: false } as Bot["engine"] }, session, s);
    // Il suivait l'agent principal : il en reprend les réglages ; ce qui a été lu de l'ancien modèle ne vaut plus.
    expect(seen.engine).toMatchObject({ kind: "model", server: "v", model: "grand", tools: null });
    expect([goesOut(seen, s), aiOf(seen, s, [])]).toEqual([true, "grand"]);
    expect(inSession(on("a"), session, s)).toEqual(on("a"));
  });

  it("passent par l'IA qu'on leur choisit, et on sait ce qui sort de chez soi", () => {
    const s = settings("qwen");
    expect([zabrico, leza, on("a"), on("v")].map((b) => [goesOut(b, s), whereOf(b, s)])).toEqual([
      [false, "chez toi"],
      [true, "ton abonnement"],
      [false, "chez toi"],
      [true, "en ligne, Venice"],
    ]);
    // Avec une clé, son propriétaire paie.
    const keyed = settings("qwen", { servers: servers.map((x) => ({ ...x, key: "server:1" })) });
    expect([on("a"), on("v")].map((b) => whereOf(b, keyed))).toEqual(["chez toi", "Venice, payé à l'usage"]);
    // Sans modèle à lui, un bot suit l'agent principal, serveur compris.
    const away = settings("qwen", { roles: { main: { model: "grand", server: "v" } } as Settings["roles"] });
    expect(goesOut(zabrico, away)).toBe(true);
    expect(goesOut(on("a", ""), away)).toBe(true);
  });

  it("discutent seulement quand leur modèle ne sait pas appeler d'outils", () => {
    const main = { model: "qwen", server: "", tools: false };
    const s = settings("qwen", { roles: { main } as Settings["roles"] });
    expect([zabrico, leza, on("v")].map((b) => onlyTalks(b, s))).toEqual([true, false, false]);
    expect(onlyTalks({ ...zabrico, engine: { ...on("v").engine, tools: false } as Bot["engine"] }, settings("qwen"))).toBe(true);
  });

  it("ne comptent que ce qu'un fournisseur en ligne a lu et écrit", () => {
    const use = (server: string) => ({ server, bot: "z", model: "m", read: 10, cached: 0, written: 1 });
    expect(paidUse([use("a"), use("v"), use("disparu")], settings("qwen")).map((x) => x.server)).toEqual(["v", "disparu"]);
  });

  it("distingue un serveur de chez soi d'un serveur en ligne", () => {
    const home = ["http://localhost:1", "http://127.0.0.1:8080", "http://[::1]:8080", "http://192.168.1.4", "http://10.0.0.2", "http://172.20.0.3", "http://100.101.1.2", "http://mac-mini:8080", "http://mac.local", "http://nas.tail1.ts.net"];
    const away = ["https://api.venice.ai/api/v1", "https://openrouter.ai", "http://8.8.8.8", "http://172.40.0.1", "http://100.200.0.1", "https://localhost.evil.com", "http://10.evil.com", "pas une adresse", ""];
    expect(home.filter((u) => !isHome(server("x", "x", u)))).toEqual([]);
    expect(away.filter((u) => isHome(server("x", "x", u)))).toEqual([]);
  });

  it("retirés, ne répondent plus mais gardent leur nom", () => {
    const s = settings("qwen", { bots: [{ ...zabrico, retired: true }, leza] });
    expect(ids(readyBots(s, [claude]))).toEqual(["leza"]);
    expect(botOf(s.bots, "zabrico").name).toBe("Zabrico");
    // Le bot par défaut n'est plus là : le premier qui reste le remplace.
    expect(defaultBot(s).id).toBe("leza");
    expect(defaultBot(settings("qwen", { default_bot: "leza" })).id).toBe("leza");
    expect(defaultBot(null).id).toBe("willy");
  });

  it("gardent leur id pour nom quand ils ont disparu des réglages", () => {
    expect(botOf(botList, "leza").name).toBe("Léza");
    expect(botOf(botList, "parti").name).toBe("parti");
  });

  it("se choisissent pour une nouvelle session, avec les agents qui n'ont que leur terminal", () => {
    expect(leadChoices(settings("qwen"), [claude, opencode]).map((l) => [l.name, l.lead])).toEqual([
      ["Léza", { bot: "leza" }],
      ["OpenCode", { agent: "opencode" }],
    ]);
    expect(leadChoices(settings("qwen", { default_bot: "leza" }), [claude]).map((l) => l.name)).toEqual(["Zabrico"]);
  });
});

describe("qui mène, qui parle", () => {
  const session = (id: string, over: Partial<Session>) => ({ id, project_id: "p", lead: "zabrico", agent: null, ...over }) as Session;

  it("nomme le bot d'une session, ou l'agent de son terminal", () => {
    expect(leadName(session("a", {}), botList, [])).toBe("Zabrico");
    expect(leadName(session("b", { lead: null, agent: "opencode" }), botList, [opencode])).toBe("OpenCode");
  });

  it("signe une annonce de celui qui parle ; dans l'Assistant, c'est Willy", () => {
    const sessions = { p: [session("a", {})], [ASSISTANT_PROJECT]: [session("w", { project_id: ASSISTANT_PROJECT })] };
    const name = (id: string, bot?: string) => speakerName(sessions, botList, [], id, bot);
    expect(name("a")).toBe("Zabrico");
    expect(name("a", "leza")).toBe("Léza");
    expect(name("w", "zabrico")).toBe("Willy");
    expect(name("inconnue")).toBe("Willy");
  });

  it("retrouve l'auteur de la dernière réponse, même si un message l'a suivie", () => {
    expect(lastAuthor([user])).toBeNull();
    expect(lastAuthor([user, reply("zabrico"), user, reply("leza"), user])).toBe("leza");
  });

  it("prévient avant d'envoyer hors de la machine une conversation qui a avancé sans lui", () => {
    const s = settings("qwen");
    expect(sharesHistory([], leza, s)).toBe(false);
    expect(sharesHistory([user, reply("leza")], leza, s)).toBe(false);
    expect(sharesHistory([user, reply("zabrico")], leza, s)).toBe(true);
    expect(sharesHistory([user, reply("leza")], zabrico, s)).toBe(false);
    // Un modèle en ligne compte autant qu'un abonnement ; un autre modèle de chez soi, non.
    expect(sharesHistory([user, reply("zabrico")], on("v"), s)).toBe(true);
    expect(sharesHistory([user, reply("zabrico")], on("a"), s)).toBe(false);
  });
});
