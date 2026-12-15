import { describe, expect, it } from "vitest";
import type { Session } from "./api";
import {
  clockOrAgo,
  dayGroup,
  agentChats, agentName,
  badgeCount,
  batchOf,
  changeTotals,
  formatTokens,
  formatWork,
  hostOf,
  locateFile,
  projectsOf,
  appendQuote,
  approxTokens,
  later,
  replayLoss,
  replayNeedsChoice,
  queueDraft,
  restoredNote,
  sessionStatus,
  sessionTitle,
  sharesHistory,
  speakerName,
  takeOverAgents,
  turnSummary,
} from "./appHelpers";
import { emptyView, type Block, type SessionView } from "./blocks";

const user = (text: string): Block => ({ kind: "user", text, attachments: [] });
const reply = (text: string): Block => ({ kind: "assistant", text, reasoning: "", streaming: false });

describe("turnSummary", () => {
  it("reprend la première ligne de la dernière réponse, sans markdown", () => {
    expect(turnSummary([user("q"), reply("## **Fait** : `ok`\nla suite")])).toBe("Fait : ok");
  });

  it("préfère l'erreur si le tour s'est fini sur une erreur", () => {
    expect(turnSummary([user("q"), reply("début"), { kind: "error", message: "boum" }])).toBe("Erreur : boum");
  });

  it("ne remonte pas au-delà du message de l'utilisateur", () => {
    expect(turnSummary([reply("ancienne réponse"), user("q")])).toBe("Tour terminé.");
  });

  it("coupe les lignes trop longues", () => {
    const summary = turnSummary([reply("x".repeat(200))]);
    expect(summary).toHaveLength(141);
    expect(summary.endsWith("…")).toBe(true);
  });
});

describe("formatTokens", () => {
  it("abrège en milliers", () => {
    expect(formatTokens(999)).toBe("999");
    expect(formatTokens(1500)).toBe("1.5k");
    expect(formatTokens(65536)).toBe("66k");
  });
});

describe("hostOf", () => {
  it("garde l'hôte et le port d'une URL", () => {
    expect(hostOf("http://127.0.0.1:8080/v1")).toBe("127.0.0.1:8080");
  });

  it("rend tel quel ce qui n'est pas une URL", () => {
    expect(hostOf("pas une url")).toBe("pas une url");
  });
});

describe("queueDraft", () => {
  it("met le premier message en file tel quel", () => {
    expect(queueDraft(undefined, "a", ["x"])).toEqual({ text: "a", attachments: ["x"] });
  });

  it("ajoute le suivant à la suite, sans pièce jointe en double", () => {
    expect(queueDraft({ text: "a", attachments: ["x", "y"] }, "b", ["y", "z"])).toEqual({
      text: "a\n\nb",
      attachments: ["x", "y", "z"],
    });
  });

  it("n'ajoute pas de lignes vides pour un message sans texte", () => {
    expect(queueDraft({ text: "a", attachments: [] }, "", ["x"])).toEqual({ text: "a", attachments: ["x"] });
    expect(queueDraft({ text: "", attachments: ["x"] }, "b", [])).toEqual({ text: "b", attachments: ["x"] });
  });
});

describe("approxTokens", () => {
  it("estime les tokens d'un texte à partir de sa longueur", () => {
    expect(approxTokens(350)).toBe("≈ 100 tokens");
    expect(approxTokens(6000)).toBe("≈ 1.7k tokens");
  });
});

describe("restoredNote", () => {
  it("dit ce qui a été restauré et ce qui ne l'a pas été", () => {
    expect(restoredNote([], [])).toBe("");
    expect(restoredNote(["a.rs"], [])).toBe("1 fichier remis dans son état d'avant : a.rs.");
    expect(restoredNote(["a.rs", "b.rs"], ["c.rs"])).toBe("2 fichiers remis dans leur état d'avant : a.rs, b.rs. Pas pu restaurer : c.rs.");
  });
});

describe("later", () => {
  it("s'accorde avec le nombre de messages", () => {
    expect(later(1)).toBe("le message envoyé depuis et ses réponses");
    expect(later(3)).toBe("les 3 messages envoyés depuis et leurs réponses");
  });
});

describe("rejouer un message", () => {
  it("rejoue le dernier message sans rien demander quand aucun fichier n'est à remettre", () => {
    expect(replayNeedsChoice(0, [])).toBe(false);
  });

  it("demande avant de retirer des échanges plus récents ou de laisser des fichiers modifiés", () => {
    expect(replayNeedsChoice(1, [])).toBe(true);
    expect(replayNeedsChoice(0, ["a.rs"])).toBe(true);
    expect(replayNeedsChoice(2, ["a.rs"])).toBe(true);
  });

  it("dit ce qui est retiré du fil", () => {
    expect(replayLoss(0)).toBe("Willy retire du fil la réponse à ce message.");
    expect(replayLoss(1)).toBe("Willy retire du fil le message envoyé depuis et ses réponses.");
    expect(replayLoss(3)).toBe("Willy retire du fil les 3 messages envoyés depuis et leurs réponses.");
  });
});

describe("appendQuote", () => {
  it("cite le passage ligne par ligne et laisse la place pour répondre", () => {
    expect(appendQuote("", " un\n\ndeux ")).toBe("> un\n>\n> deux\n\n");
  });

  it("garde ce qui était déjà écrit", () => {
    expect(appendQuote("déjà là\n", "un")).toBe("déjà là\n\n> un\n\n");
  });

  it("coupe un passage trop long", () => {
    const out = appendQuote("", "a".repeat(5000));
    expect(out.length).toBeLessThan(1300);
    expect(out).toContain("[…]");
  });
});

const session = (id: string, project_id: string, title = id): Session => ({
  id,
  project_id,
  title,
  created_at: 0,
  updated_at: 0,
  worktree: null,
  branch: null,
  base: null,
  permission_mode: null,
  supervisor: null,
  supervision_off: false,
  work_ms: 0,
  agent: null,
  agent_started: false,
  batch: null,
  continued_from: null,
});

describe("sessionTitle et projectsOf", () => {
  const sessions = { p1: [session("a", "p1", "Alpha")], p2: [session("b", "p2", "Bêta"), session("c", "p2")] };

  it("trouve le titre d'une session, « Willy » sinon", () => {
    expect(sessionTitle(sessions, "b")).toBe("Bêta");
    expect(sessionTitle(sessions, "inconnue")).toBe("Willy");
  });

  it("trouve les projets qui contiennent la session", () => {
    expect(projectsOf(sessions, "c")).toEqual(["p2"]);
    expect(projectsOf(sessions, "inconnue")).toEqual([]);
  });
});

describe("locateFile", () => {
  const changed = [{ path: "src/a.ts", status: "M", added: 1, removed: 0 }];

  it("montre le diff d'un fichier modifié, relatif ou absolu", () => {
    expect(locateFile("src/a.ts", "/p", changed)).toEqual({ diff: "src/a.ts" });
    expect(locateFile("./src/a.ts", "/p/", changed)).toEqual({ diff: "src/a.ts" });
    expect(locateFile("/p/src/a.ts", "/p", changed)).toEqual({ diff: "src/a.ts" });
  });

  it("rend le chemin complet d'un fichier non modifié, ou hors du dossier", () => {
    expect(locateFile("src/b.ts", "/p", changed)).toEqual({ path: "/p/src/b.ts" });
    expect(locateFile("/ailleurs/src/a.ts", "/p", changed)).toEqual({ path: "/ailleurs/src/a.ts" });
    expect(locateFile("src/a.ts", "/p", undefined)).toEqual({ path: "/p/src/a.ts" });
  });

  it("« . » désigne le dossier de la session", () => {
    expect(locateFile(".", "/p/", changed)).toEqual({ path: "/p" });
  });

  it("reconnaît les chemins absolus Windows", () => {
    expect(locateFile("C:\\autre\\x.ts", "C:\\p", changed)).toEqual({ path: "C:\\autre\\x.ts" });
  });

  it("sous Windows, montre le diff quels que soient les séparateurs et la casse du lecteur", () => {
    expect(locateFile("C:\\p\\src\\a.ts", "C:\\p", changed)).toEqual({ diff: "src/a.ts" });
    expect(locateFile("src\\a.ts", "C:\\p\\", changed)).toEqual({ diff: "src/a.ts" });
    expect(locateFile(".\\src\\a.ts", "C:\\p", changed)).toEqual({ diff: "src/a.ts" });
    expect(locateFile("c:/p/src/a.ts", "C:\\p", changed)).toEqual({ diff: "src/a.ts" });
    expect(locateFile("src/b.ts", "C:\\p", changed)).toEqual({ path: "C:\\p\\src\\b.ts" });
    expect(locateFile(".", "C:\\p", changed)).toEqual({ path: "C:\\p" });
  });

  it("ailleurs, un « \\ » fait partie du nom", () => {
    expect(locateFile("src\\a.ts", "/p", changed)).toEqual({ path: "/p/src\\a.ts" });
  });
});

describe("sessionStatus et badgeCount", () => {
  const busy: SessionView = { ...emptyView(), running: true };
  const asking: SessionView = {
    ...emptyView(),
    blocks: [
      {
        kind: "tool",
        id: "t",
        name: "bash",
        args: "{}",
        result: null,
        images: [],
        isError: false,
        status: "running",
        permission: { requestId: "r", title: "ls", detail: "", resolved: null },
        children: [],
      },
    ],
  };
  const views = new Map([
    ["a", busy],
    ["b", asking],
    ["c", emptyView()],
  ]);

  it("sépare les sessions qui travaillent et celles qui attendent un accord", () => {
    const { running, waiting } = sessionStatus(views);
    expect([...running]).toEqual(["a"]);
    expect([...waiting]).toEqual(["b"]);
  });

  it("compte comme au travail une session dont le CLI écrit, pas celle dont il attend", () => {
    const { running, waiting } = sessionStatus(views, { cli: "working", idle: "waiting", gone: "exited" });
    expect([...running]).toEqual(["a", "cli"]);
    expect([...waiting]).toEqual(["b"]);
  });

  it("nomme un agent CLI, ou donne son id s'il a disparu des réglages", () => {
    const agents = [{ id: "claude", name: "Claude Code", found: true, chat: true }];
    expect(agentName(agents, "claude")).toBe("Claude Code");
    expect(agentName(agents, "custom-3")).toBe("custom-3");
  });

  it("nomme celui qui répond dans une session : Willy, ou l'agent CLI qui la mène", () => {
    const agents = [{ id: "claude", name: "Claude Code", found: true, chat: true }];
    const session = (id: string, agent: string | null) => ({ id, agent }) as Session;
    const sessions = { p: [session("locale", null), session("cli", "claude")] };
    expect(speakerName(sessions, agents, "locale")).toBe("Willy");
    expect(speakerName(sessions, agents, "cli")).toBe("Claude Code");
    expect(speakerName(sessions, agents, "inconnue")).toBe("Willy");
  });

  it("propose les agents qui peuvent prendre la conversation : tous si elle est vide, sinon le dernier à avoir répondu", () => {
    const claude = { id: "claude", name: "Claude Code", found: true, chat: true };
    const codex = { id: "codex", name: "Codex", found: true, chat: false };
    const reply = (agent?: string): Block => ({ kind: "assistant", text: "ok", reasoning: "", streaming: false, agent });
    const user: Block = { kind: "user", text: "Salut", attachments: [] };
    expect(takeOverAgents([], [claude, codex])).toEqual([claude, codex]);
    // Claude Code a répondu en dernier (on vient de passer au modèle local sans rien lui demander).
    expect(takeOverAgents([user, reply("claude"), user], [claude, codex])).toEqual([claude]);
    // Le modèle local a continué : Willy sait le raconter à Claude Code, pas à un agent en terminal.
    const afterLocal = [user, reply("claude"), user, reply()];
    expect(takeOverAgents(afterLocal, [claude, codex])).toEqual([claude]);
    expect(takeOverAgents([user, reply("codex")], [claude, codex])).toEqual([claude, codex]);
  });

  it("retrouve les sessions lancées ensemble sur la même demande", () => {
    const s = (id: string, batch: string | null, created_at: number) => ({ id, project_id: "p", batch, created_at }) as Session;
    const sessions = { p: [s("c", "lot", 3), s("x", null, 2), s("a", "lot", 1), s("y", "autre", 0)] };
    expect(batchOf(sessions, sessions.p[0]).map((x) => x.id)).toEqual(["a", "c"]);
    expect(batchOf(sessions, sessions.p[1])).toEqual([]);
  });

  it("additionne les modifications d'une session", () => {
    const file = (added: number, removed: number) => ({ path: "f", status: "M", added, removed });
    expect(changeTotals({ branch: "b", base: "x", commits: 0, files: [file(3, 1), file(2, 0)] })).toEqual({ files: 2, added: 5, removed: 1 });
    expect(changeTotals(null)).toEqual({ files: 0, added: 0, removed: 0 });
  });

  it("prévient avant d'envoyer à un agent CLI une conversation qui a avancé sans lui", () => {
    const reply = (agent?: string): Block => ({ kind: "assistant", text: "ok", reasoning: "", streaming: false, agent });
    const user: Block = { kind: "user", text: "Salut", attachments: [] };
    expect(sharesHistory([], "claude")).toBe(false);
    expect(sharesHistory([user, reply("claude")], "claude")).toBe(false);
    expect(sharesHistory([user, reply()], "claude")).toBe(true);
    expect(sharesHistory([user, reply("claude"), user, reply()], "claude")).toBe(true);
  });

  it("sait quels agents conversent dans le fil, et lesquels n'ont que leur terminal", () => {
    const agents = [
      { id: "claude", name: "Claude Code", found: true, chat: true },
      { id: "codex", name: "Codex", found: true, chat: false },
    ];
    expect(agentChats(agents, "claude")).toBe(true);
    expect(agentChats(agents, "codex")).toBe(false);
    expect(agentChats(agents, "disparu")).toBe(false);
    expect(agentChats(agents, null)).toBe(false);
  });

  it("compte une seule fois une session en attente et non lue", () => {
    expect(badgeCount(new Set(["b"]), new Set(["b", "c"]))).toBe(2);
    expect(badgeCount(new Set(), new Set())).toBe(0);
  });
});

describe("formatWork", () => {
  it("écrit le temps de travail en secondes, minutes puis heures", () => {
    expect(formatWork(400)).toBe("");
    expect(formatWork(42_000)).toBe("42 s");
    expect(formatWork(12 * 60_000 + 30_000)).toBe("12 min");
    expect(formatWork(65 * 60_000)).toBe("1 h 05");
    expect(formatWork(10 * 3_600_000)).toBe("10 h 00");
  });
});

describe("dayGroup", () => {
  const now = new Date(2026, 11, 15, 15, 0).getTime();
  it("range les sessions par jour", () => {
    expect(dayGroup(new Date(2026, 11, 15, 0, 1).getTime(), now)).toBe("Aujourd'hui");
    expect(dayGroup(new Date(2026, 11, 14, 23, 59).getTime(), now)).toBe("Hier");
    expect(dayGroup(new Date(2026, 11, 9, 8, 0).getTime(), now)).toBe("Cette semaine");
    expect(dayGroup(new Date(2026, 11, 8, 23, 0).getTime(), now)).toBe("Plus ancien");
  });
});

describe("clockOrAgo", () => {
  const now = new Date(2026, 11, 15, 15, 0).getTime();
  it("donne l'heure pour aujourd'hui", () => {
    expect(clockOrAgo(new Date(2026, 11, 15, 9, 5).getTime(), now)).toBe("09:05");
  });
});
