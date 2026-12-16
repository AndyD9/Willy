import { describe, expect, it } from "vitest";
import { ASSISTANT_PROJECT, type AgentInfo, type Project, type Session, type Settings } from "./api";
import { emptyView } from "./blocks";
import { describeSession } from "./openSession";
import { paletteActions } from "./paletteActions";

const project = { id: "p", name: "meteo", path: "/meteo", is_git: true } as Project;
const session = (over: Partial<Session> = {}) => ({ id: "s", project_id: "p", title: "T", agent: null, batch: null, permission_mode: null, ...over }) as Session;
const settings = { roles: { main: { model: "qwen" } }, permission_mode: "auto" } as unknown as Settings;
const claude = { id: "claude", name: "Claude Code", found: true, chat: true } as AgentInfo;
const codex = { id: "codex", name: "Codex", found: true, chat: false } as AgentInfo;
const around = { project, view: emptyView(), settings, agents: [claude, codex], sessions: {}, inTerminal: new Set<string>() };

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

  it("se compare vide, dans un dépôt git, avec deux moteurs qui savent répondre", () => {
    expect(describeSession(session(), around)?.canCompare).toBe(true);
    expect(describeSession(session(), { ...around, agents: [codex] })?.canCompare).toBe(false);
    expect(describeSession(session(), { ...around, project: { ...project, is_git: false } })?.canCompare).toBe(false);
  });

  it("montre le terminal d'un agent qui ne converse pas, ou sur demande", () => {
    expect(describeSession(session({ agent: "codex" }), around)?.inTerminal).toBe(true);
    expect(describeSession(session({ agent: "claude" }), around)?.inTerminal).toBe(false);
    expect(describeSession(session({ agent: "claude" }), { ...around, inTerminal: new Set(["s"]) })?.inTerminal).toBe(true);
  });
});

describe("actions de la palette", () => {
  const run = new Proxy({}, { get: () => () => {} }) as Parameters<typeof paletteActions>[0]["run"];
  const ids = (open: ReturnType<typeof describeSession>, over = {}) =>
    paletteActions({ open, projects: [project], space: "code", assistant: true, objectiveActive: false, installed: [], showTerminal: false, showCanvas: false, version: "", run, ...over }).map((a) => a.id);

  it("propose les outils de code dans une session de code seulement", () => {
    expect(ids(describeSession(session(), around))).toEqual(expect.arrayContaining(["term", "canvas", "changes", "docs", "compact"]));
    const chat = ids(describeSession(session({ project_id: ASSISTANT_PROJECT }), around));
    expect(chat).not.toContain("term");
    expect(chat).toContain("new");
  });

  it("ne résume pas le contexte d'un agent CLI, ni pendant un tour", () => {
    expect(ids(describeSession(session({ agent: "claude" }), around))).not.toContain("compact");
    expect(ids(describeSession(session(), { ...around, view: { ...emptyView(), running: true } }))).not.toContain("compact");
  });

  it("n'offre l'arrêt d'urgence que si un objectif tourne", () => {
    expect(ids(null)).not.toContain("stop-all");
    expect(ids(null, { objectiveActive: true })).toContain("stop-all");
  });
});
