import { describe, expect, it } from "vitest";
import { ASSISTANT_PROJECT, type AgentInfo, type Project, type Session, type Settings } from "./api";
import { botList } from "./bots.test-data";
import { emptyView, type Block, type SessionView, type UserBlock } from "./blocks";
import { describeSession } from "./openSession";
import { paletteActions } from "./paletteActions";

const project = { id: "p", name: "meteo", path: "/meteo", is_git: true } as Project;
const session = (over: Partial<Session> = {}) => ({ id: "s", project_id: "p", title: "T", lead: "zabrico", bots: ["zabrico"], agent: null, batch: null, permission_mode: null, models: {}, ...over }) as Session;
const settings = { roles: { main: { model: "qwen" } }, permission_mode: "auto", bots: botList } as unknown as Settings;
const claude = { id: "claude", name: "Claude Code", found: true, chat: true, models: true } as AgentInfo;
const opencode = { id: "opencode", name: "OpenCode", found: true, chat: false, models: false } as AgentInfo;
const around = { project, view: emptyView(), settings, agents: [claude, opencode], sessions: {}, inTerminal: new Set<string>() };

describe("session ouverte", () => {
  it("n'existe qu'avec son projet et son fil", () => {
    expect(describeSession(null, around)).toBeNull();
    expect(describeSession(session(), { ...around, view: undefined })).toBeNull();
    expect(describeSession(session(), { ...around, project: undefined })).toBeNull();
  });

  it("prend le mode des réglages quand elle n'a pas le sien", () => {
    expect(describeSession(session(), around)?.mode).toBe("auto");
    expect(describeSession(session({ permission_mode: "yolo" }), around)?.mode).toBe("yolo");
  });

  it("se compare vide, dans un dépôt git, avec deux bots qui peuvent répondre", () => {
    expect(describeSession(session(), around)?.canCompare).toBe(true);
    expect(describeSession(session(), { ...around, agents: [opencode] })?.canCompare).toBe(false);
    expect(describeSession(session(), { ...around, project: { ...project, is_git: false } })?.canCompare).toBe(false);
  });

  it("montre le terminal d'un agent qui n'a que lui, ou celui d'un bot sur demande", () => {
    expect(describeSession(session({ lead: null, agent: "opencode" }), around)?.inTerminal).toBe(true);
    expect(describeSession(session({ lead: "leza" }), around)?.inTerminal).toBe(false);
    expect(describeSession(session({ lead: "leza" }), { ...around, inTerminal: new Set(["s"]) })?.inTerminal).toBe(true);
    // Le bot d'un modèle n'a pas de terminal.
    expect(describeSession(session(), { ...around, inTerminal: new Set(["s"]) })?.inTerminal).toBe(false);
  });

  it("ne se compare pas et n'a pas de terminal dans le salon", () => {
    const room = describeSession(session({ room: true, lead: "leza" }), around);
    expect(room).toMatchObject({ room: true, canCompare: false, inTerminal: false });
  });

  it("dit qui la mène et avec quelle IA", () => {
    expect(describeSession(session(), around)).toMatchObject({ lead: { name: "Zabrico" }, ai: "qwen", agent: null });
    expect(describeSession(session({ lead: "leza" }), around)).toMatchObject({ lead: { name: "Léza" }, ai: "Claude Code", agent: { name: "Léza" } });
    expect(describeSession(session({ lead: null, agent: "opencode" }), around)).toMatchObject({ lead: null, ai: "OpenCode", agent: { name: "OpenCode" } });
  });
});

describe("plusieurs bots", () => {
  const user: UserBlock = { kind: "user", text: "Salut", attachments: [] };
  const said = (bot: string): Block => ({ kind: "assistant", text: "ok", reasoning: "", streaming: false, bot });
  const opened = (blocks: Block[], over: Partial<SessionView> = {}) =>
    describeSession(session({ bots: ["zabrico", "leza"] }), { ...around, view: { ...emptyView(), blocks, ...over } })!;

  it("nomme les présents, et celui dont c'est le tour", () => {
    expect(opened([]).members.map((b) => b.name)).toEqual(["Zabrico", "Léza"]);
    expect(opened([user], { running: true, bot: "leza" }).speaking?.name).toBe("Léza");
    expect(opened([user]).speaking).toBeNull();
  });

  it("ne reprend pas un message qu'un bot en ligne a suivi", () => {
    const next: UserBlock = { ...user, text: "Et après ?" };
    const open = opened([user, said("zabrico"), said("leza"), next, said("zabrico")]);
    expect([open.canRewind(user), open.canRewind(next)]).toEqual([false, true]);
    expect(opened([user], { running: true }).canRewind(user)).toBe(false);
    // Parti, il ne retient plus rien.
    const alone = describeSession(session(), { ...around, view: { ...emptyView(), blocks: [user, said("leza")] } })!;
    expect(alone.canRewind(user)).toBe(true);
  });
});

describe("actions de la palette", () => {
  const run = new Proxy({}, { get: () => () => {} }) as Parameters<typeof paletteActions>[0]["run"];
  const ids = (open: ReturnType<typeof describeSession>, over = {}) =>
    paletteActions({ open, projects: [project], rooms: {}, space: "code", assistant: true, objectiveActive: false, leads: [], showTerminal: false, showCanvas: false, version: "", run, ...over }).map((a) => a.id);

  it("propose les outils de code dans une session de code seulement", () => {
    expect(ids(describeSession(session(), around))).toEqual(expect.arrayContaining(["term", "canvas", "changes", "docs", "compact"]));
    const chat = ids(describeSession(session({ project_id: ASSISTANT_PROJECT }), around));
    expect(chat).not.toContain("term");
    expect(chat).toContain("new");
  });

  it("ouvre le salon d'un projet qui n'en a pas encore, et n'y propose pas d'outils de code", () => {
    expect(ids(null)).toContain("room-p");
    expect(ids(null, { rooms: { p: session({ room: true }) } })).not.toContain("room-p");
    expect(ids(describeSession(session({ room: true }), around))).not.toContain("term");
  });

  it("ne résume pas le contexte d'un agent CLI, ni pendant un tour", () => {
    expect(ids(describeSession(session({ lead: "leza" }), around))).not.toContain("compact");
    expect(ids(describeSession(session(), { ...around, view: { ...emptyView(), running: true } }))).not.toContain("compact");
  });

  it("n'offre l'arrêt d'urgence que si un objectif tourne", () => {
    expect(ids(null)).not.toContain("stop-all");
    expect(ids(null, { objectiveActive: true })).toContain("stop-all");
  });
});
