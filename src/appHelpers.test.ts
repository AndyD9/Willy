import { describe, expect, it } from "vitest";
import type { Project, Session } from "./api";
import { appendQuote, approxTokens, awaitsYou, badgeCount, batchOf, formatTokens, hostOf, later, homePath, locateFile, looseSessions, newSessionPlace, projectsOf, replayLoss, replayNeedsChoice, restoredNote, sessionStatus, sessionTitle, shortList, splitRooms, turnEnded, turnSummary } from "./appHelpers";
import { changeTotals } from "./diff";
import { clockOrAgo, formatWork } from "./time";
import { emptyView, type Block, type SessionView } from "./blocks";

const user = (text: string): Block => ({ kind: "user", text, attachments: [] });
const reply = (text: string): Block => ({ kind: "assistant", text, reasoning: "", streaming: false });

it("dit comment un tour s'est terminé", () => {
  expect((["done", "failed", "stopped"] as const).map((o) => turnEnded("Willy", o))).toEqual(["Willy a terminé", "Willy a échoué", "Willy s'est arrêté"]);
});

describe("awaitsYou", () => {
  it("distingue une session qui attend d'une réponse à lire", () => {
    const s = (id: string, agent: string | null = null) => ({ id, agent }) as Session;
    const asked = new Set(["a"]);
    const unread = new Set(["b", "c"]);
    expect(awaitsYou(s("a"), asked, unread)).toBe(true);
    expect(awaitsYou(s("b"), asked, unread)).toBe(false);
    // Un agent arrêté dans son terminal attend une réponse.
    expect(awaitsYou(s("c", "opencode"), asked, unread)).toBe(true);
    expect(awaitsYou(s("d", "opencode"), asked, unread)).toBe(false);
  });
});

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
    expect(formatTokens(1500)).toBe("1,5k");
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

describe("approxTokens", () => {
  it("estime les tokens d'un texte à partir de sa longueur", () => {
    expect(approxTokens(350)).toBe("≈ 100 tokens");
    expect(approxTokens(6000)).toBe("≈ 1,7k tokens");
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
  lead: "zabrico",
  bots: ["zabrico"],
  agent: null,
  agent_started: false,
  batch: null,
  continued_from: null,
  room: false,
  overseer: null,
  asked_in: null,
  models: {},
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

describe("shortList", () => {
  const list = [1, 2, 3, 4].map((n) => ({ ...session(`s${n}`, "p"), updated_at: n }));
  const ids = (l: Session[]) => l.map((s) => s.id);

  it("montre les plus récentes, et celles qu'on ne peut pas cacher", () => {
    const { shown, hidden } = shortList(list, 2, (s) => s.id === "s1");
    expect([ids(shown), hidden]).toEqual([["s4", "s3", "s1"], 1]);
    expect(shortList(list, Infinity, () => false).hidden).toBe(0);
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

describe("clockOrAgo", () => {
  const now = new Date(2026, 11, 15, 15, 0).getTime();
  it("donne l'heure pour aujourd'hui", () => {
    expect(clockOrAgo(new Date(2026, 11, 15, 9, 5).getTime(), now)).toBe("09:05");
  });
});

describe("salons", () => {
  it("sépare le salon de chaque projet des sessions où l'on travaille", () => {
    const room = { ...session("salon", "p"), room: true };
    const { work, rooms } = splitRooms({ p: [session("a", "p"), room], q: [session("b", "q")] });
    expect(Object.values(work).flat().map((s) => s.id)).toEqual(["a", "b"]);
    expect(rooms).toEqual({ p: room });
  });
});

describe("sessions sans dossier", () => {
  const folder = (id: string, loose = false) => ({ id, name: id, path: `/${id}`, created_at: 0, is_git: false, loose }) as Project;
  const s = (id: string, project_id: string, updated_at = 0) => ({ id, project_id, updated_at }) as Session;
  const folders = [folder("a"), folder("b")];

  it("⌘N va au dossier choisi, à celui de la session ouverte, sinon au premier", () => {
    expect(newSessionPlace(folders, "b", s("x", "a"))).toBe("b");
    expect(newSessionPlace(folders, null, s("x", "b"))).toBe("b");
    expect(newSessionPlace(folders, null, null)).toBe("a");
    expect(newSessionPlace(folders, null, s("x", "assistant"))).toBe("a");
    // Un dossier retiré de Willy n'en reçoit plus.
    expect(newSessionPlace(folders, "parti", null)).toBe("a");
  });

  it("⌘N commence sans dossier quand il n'y en a aucun, ou depuis une session qui n'en a pas", () => {
    expect(newSessionPlace([], null, null)).toBeNull();
    expect(newSessionPlace(folders, null, s("x", "cache"))).toBeNull();
  });

  it("écrit le dossier personnel avec ~", () => {
    expect(homePath("/Users/lea/Willy/Sessions/2026-12-21 09h12")).toBe("~/Willy/Sessions/2026-12-21 09h12");
    expect(homePath("/home/lea/Willy")).toBe("~/Willy");
    expect(homePath("/Volumes/Disque/Willy")).toBe("/Volumes/Disque/Willy");
  });

  it("réunit les sessions sans dossier, la plus récente en tête", () => {
    const loose = [folder("l1", true), folder("l2", true), folder("l3", true)];
    const sessions = { l1: [s("vieille", "l1", 1)], l2: [s("neuve", "l2", 5)], a: [s("ailleurs", "a", 9)] };
    expect(looseSessions(loose, sessions).map((x) => x.id)).toEqual(["neuve", "vieille"]);
  });
});
