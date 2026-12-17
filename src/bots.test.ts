import { describe, expect, it } from "vitest";
import { ASSISTANT_PROJECT, type AgentInfo, type Session, type Settings } from "./api";
import { speakerName } from "./appHelpers";
import type { Block } from "./blocks";
import { aiOf, botOf, lastAuthor, leadChoices, leadName, readyBots, sharesHistory } from "./bots";
import { botList, leza, zabrico } from "./bots.test-data";

const claude: AgentInfo = { id: "claude", name: "Claude Code", found: true, chat: true };
const codex: AgentInfo = { id: "codex", name: "Codex", found: true, chat: false };
const settings = (model: string) => ({ roles: { main: { model } }, bots: botList }) as unknown as Settings;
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

  it("nomment leur IA : le modèle des réglages, le leur, ou leur agent CLI", () => {
    expect(aiOf(zabrico, settings("qwen"), [])).toBe("qwen");
    expect(aiOf({ ...zabrico, engine: { ...zabrico.engine, model: "grand" } as typeof zabrico.engine }, settings("qwen"), [])).toBe("grand");
    expect(aiOf(leza, settings("qwen"), [claude])).toBe("Claude Code");
  });

  it("gardent leur id pour nom quand ils ont disparu des réglages", () => {
    expect(botOf(botList, "leza").name).toBe("Léza");
    expect(botOf(botList, "parti").name).toBe("parti");
  });

  it("se choisissent pour une nouvelle session, avec les agents qui n'ont que leur terminal", () => {
    expect(leadChoices(settings("qwen"), [claude, codex]).map((l) => [l.name, l.lead])).toEqual([
      ["Léza", { bot: "leza" }],
      ["Codex", { agent: "codex" }],
    ]);
  });
});

describe("qui mène, qui parle", () => {
  const session = (id: string, over: Partial<Session>) => ({ id, project_id: "p", lead: "zabrico", agent: null, ...over }) as Session;

  it("nomme le bot d'une session, ou l'agent de son terminal", () => {
    expect(leadName(session("a", {}), botList, [])).toBe("Zabrico");
    expect(leadName(session("b", { lead: null, agent: "codex" }), botList, [codex])).toBe("Codex");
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
    expect(sharesHistory([], leza)).toBe(false);
    expect(sharesHistory([user, reply("leza")], leza)).toBe(false);
    expect(sharesHistory([user, reply("zabrico")], leza)).toBe(true);
    expect(sharesHistory([user, reply("leza")], zabrico)).toBe(false);
  });
});
