import { describe, expect, it } from "vitest";
import type { McpServerStatus, Skill } from "./api";
import { atMessageStart, connectorItems, insertAt, sendsAsTyped, slashItems, triggerAt, type Command } from "./composerMenu";

const BOTH = ["/", "@"] as const;
const at = (text: string, caret = text.length) => triggerAt(text, caret, [...BOTH]);

describe("triggerAt", () => {
  it("s'ouvre en début de message, de ligne, et au milieu d'une phrase", () => {
    expect(at("/com")).toEqual({ sigil: "/", query: "com", start: 0, end: 4 });
    expect(at("relis puis /co")).toEqual({ sigil: "/", query: "co", start: 11, end: 14 });
    expect(at("ligne\n@fi")).toEqual({ sigil: "@", query: "fi", start: 6, end: 9 });
    expect(at("avec @")).toEqual({ sigil: "@", query: "", start: 5, end: 6 });
  });

  it("ne s'ouvre pas collé à un mot ni après un blanc tapé", () => {
    expect(at("src/co")).toBeNull();
    expect(at("a@figma")).toBeNull();
    expect(at("/commit ")).toBeNull();
    // Un chemin absolu ferme le menu des skills ; après « @ », un chemin de fichier reste cherché.
    expect(at("/Users/demo")).toBeNull();
    expect(at("@src/meteo")).toMatchObject({ sigil: "@", query: "src/meteo" });
  });

  it("lit le mot jusqu'au curseur, sans manger ce qui le suit", () => {
    const text = "avec @fopuis corrige";
    const t = triggerAt(text, 8, [...BOTH])!;
    expect(t).toEqual({ sigil: "@", query: "fo", start: 5, end: 8 });
    expect(insertAt(text, t, "").text).toBe("avec puis corrige");
    expect(insertAt(text, t, "@figma").text).toBe("avec @figma puis corrige");
  });

  it("ne propose que les déclencheurs demandés", () => {
    expect(triggerAt("@fi", 3, ["/"])).toBeNull();
    expect(triggerAt("/co", 3, ["@"])).toBeNull();
  });

  it("sait si le mot est le premier du message", () => {
    expect(atMessageStart("  /co", at("  /co")!)).toBe(true);
    expect(atMessageStart("voir /co", at("voir /co")!)).toBe(false);
  });
});

describe("insertAt", () => {
  it("insère au curseur sans toucher au reste, curseur juste après", () => {
    const text = "Écris sur la pluie façon /ha puis range-le";
    const t = triggerAt(text, 28, ["/"])!;
    const r = insertAt(text, t, "/haiku");
    expect(r.text).toBe("Écris sur la pluie façon /haiku puis range-le");
    expect(r.text.slice(0, r.caret)).toBe("Écris sur la pluie façon /haiku ");
  });

  it("ajoute une espace au bout, et pas de seconde s'il y en a une", () => {
    expect(insertAt("avec @fi", at("avec @fi")!, "@figma")).toEqual({ text: "avec @figma ", caret: 12 });
    const mid = "@fi la maquette";
    expect(insertAt(mid, triggerAt(mid, 3, ["@"])!, "@figma").text).toBe("@figma la maquette");
  });

  it("retire le mot d'un fichier choisi sans laisser deux espaces", () => {
    const text = "voir @src/ma le fichier";
    const r = insertAt(text, triggerAt(text, 12, ["@"])!, "");
    expect(r).toEqual({ text: "voir le fichier", caret: 5 });
    expect(insertAt("@src", at("@src")!, "")).toEqual({ text: "", caret: 0 });
  });
});

const COMMANDS: Command[] = [
  { name: "/compact", hint: "Résumer", arg: false },
  { name: "/plan", hint: "Planifier", arg: true },
];
const skill = (name: string): Skill => ({ name, description: `Skill ${name}`, scope: "projet", dir: `/s/${name}` });

describe("slashItems", () => {
  it("propose les commandes en tête du message seulement, les skills partout", () => {
    const skills = [skill("commit"), skill("compte-rendu")];
    expect(slashItems("co", true, COMMANDS, skills).map((i) => i.label)).toEqual(["/compact", "/commit", "/compte-rendu"]);
    expect(slashItems("co", false, COMMANDS, skills).map((i) => i.label)).toEqual(["/commit", "/compte-rendu"]);
  });

  it("met d'abord ce qui commence par la saisie", () => {
    expect(slashItems("rendu", false, [], [skill("rendu-final"), skill("compte-rendu")]).map((i) => i.label)).toEqual([
      "/rendu-final",
      "/compte-rendu",
    ]);
  });

  it("un skill du même nom qu'une commande la remplace", () => {
    const items = slashItems("plan", true, COMMANDS, [skill("plan")]);
    expect(items).toEqual([{ kind: "skill", label: "/plan", hint: "Skill plan", insert: "/plan" }]);
  });
});

const server = (name: string, state: McpServerStatus["state"], tools: string[] = []): McpServerStatus => ({
  name, scope: "global", source: "", transport: "http", state, runs: "", missing_secrets: [], clear_secrets: 0, signed_in: false, remote: true, error: null, tools, log: [],
});

describe("connectorItems", () => {
  it("dit les outils d'un connecteur prêt, ou ce qui l'en empêche", () => {
    const items = connectorItems("", [server("figma", "prêt", ["a", "b"]), server("notion", "à connecter"), server("local", "arrêté")]);
    expect(items.map((i) => [i.label, i.hint, i.insert])).toEqual([
      ["@figma", "Connecteur MCP · 2 outils", "@figma"],
      ["@notion", "Connecteur MCP · à connecter", "@notion"],
      ["@local", "Connecteur MCP", "@local"],
    ]);
    expect(connectorItems("NOT", [server("figma", "prêt"), server("notion", "prêt")]).map((i) => i.label)).toEqual(["@notion"]);
  });
});

describe("sendsAsTyped", () => {
  it("une commande sans suite tapée en entier part avec Entrée", () => {
    const [compact] = slashItems("compact", true, COMMANDS, []);
    expect(sendsAsTyped(compact, at("/compact")!, COMMANDS)).toBe(true);
    const [plan] = slashItems("plan", true, COMMANDS, []);
    expect(sendsAsTyped(plan, at("/plan")!, COMMANDS)).toBe(false);
    expect(sendsAsTyped(compact, at("/comp")!, COMMANDS)).toBe(false);
  });
});
