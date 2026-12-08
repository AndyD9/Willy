import { describe, expect, it } from "vitest";
import type { Session } from "./api";
import {
  badgeCount,
  formatTokens,
  formatWork,
  hostOf,
  locateFile,
  projectsOf,
  queueDraft,
  sessionStatus,
  sessionTitle,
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

  it("montre dans le Finder un fichier non modifié, ou hors du dossier", () => {
    expect(locateFile("src/b.ts", "/p", changed)).toEqual({ reveal: "/p/src/b.ts" });
    expect(locateFile("/ailleurs/src/a.ts", "/p", changed)).toEqual({ reveal: "/ailleurs/src/a.ts" });
    expect(locateFile("src/a.ts", "/p", undefined)).toEqual({ reveal: "/p/src/a.ts" });
  });

  it("« . » désigne le dossier de la session", () => {
    expect(locateFile(".", "/p/", changed)).toEqual({ reveal: "/p" });
  });

  it("reconnaît les chemins absolus Windows", () => {
    expect(locateFile("C:\\autre\\x.ts", "C:\\p", changed)).toEqual({ reveal: "C:\\autre\\x.ts" });
  });

  it("sous Windows, montre le diff quels que soient les séparateurs et la casse du lecteur", () => {
    expect(locateFile("C:\\p\\src\\a.ts", "C:\\p", changed)).toEqual({ diff: "src/a.ts" });
    expect(locateFile("src\\a.ts", "C:\\p\\", changed)).toEqual({ diff: "src/a.ts" });
    expect(locateFile(".\\src\\a.ts", "C:\\p", changed)).toEqual({ diff: "src/a.ts" });
    expect(locateFile("c:/p/src/a.ts", "C:\\p", changed)).toEqual({ diff: "src/a.ts" });
    expect(locateFile("src/b.ts", "C:\\p", changed)).toEqual({ reveal: "C:\\p\\src\\b.ts" });
    expect(locateFile(".", "C:\\p", changed)).toEqual({ reveal: "C:\\p" });
  });

  it("ailleurs, un « \\ » fait partie du nom", () => {
    expect(locateFile("src\\a.ts", "/p", changed)).toEqual({ reveal: "/p/src\\a.ts" });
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
