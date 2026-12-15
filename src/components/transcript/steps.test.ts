import { describe, expect, it } from "vitest";
import type { Block, ToolBlock } from "../../blocks";
import { attachReasoning, changedFiles, filesRead, splitBrief, splitTurn, toolParts } from "./steps";

const tool = (name: string, status: ToolBlock["status"] = "done"): ToolBlock => ({
  kind: "tool", id: name, name, args: "{}", result: "ok", images: [], isError: status === "error", status, permission: null, children: [],
});
const said = (text: string, reasoning = ""): Block => ({ kind: "assistant", text, reasoning, streaming: false });
const items = (...blocks: Block[]) => blocks.map((block) => ({ block }));
const kinds = (list: { block: Block }[]) => list.map((i) => (i.block.kind === "tool" ? i.block.name : i.block.kind));

describe("étapes d'un tour fini", () => {
  it("replie tout ce qui précède la réponse finale", () => {
    const { steps, shown } = splitTurn(items(said("Je regarde."), tool("read_file"), said("", "hmm"), tool("bash"), said("C'est fait.")));
    expect(kinds(steps)).toEqual(["assistant", "read_file", "assistant", "bash"]);
    expect(shown.map((i) => i.block)).toEqual([said("C'est fait.")]);
  });

  it("laisse visibles les erreurs et avis de la fin", () => {
    const { steps, shown } = splitTurn(items(tool("bash"), tool("bash"), said("Presque."), { kind: "error", message: "serveur injoignable" }));
    expect(kinds(steps)).toEqual(["bash", "bash"]);
    expect(kinds(shown)).toEqual(["assistant", "error"]);
  });

  it("replie aussi un tour interrompu, sans réponse finale", () => {
    const { steps, shown } = splitTurn(items(said("Je lance."), tool("bash"), tool("bash", "error")));
    expect(kinds(steps)).toEqual(["assistant", "bash", "bash"]);
    expect(shown).toEqual([]);
  });

  it("ne replie pas une réponse simple ni un outil seul", () => {
    expect(splitTurn(items(said("", "hmm"), said("Bonjour."))).steps).toEqual([]);
    expect(splitTurn(items(said("Je lance."), tool("bash"), said("Fait."))).steps).toEqual([]);
  });

  it("résume les outils par sorte", () => {
    const tools = [tool("read_file"), tool("read_file"), tool("grep"), tool("bash"), tool("edit_file"), tool("write_file"), tool("mcp__figma__get_screenshot"), tool("skill"), tool("todo_write"), tool("browser_open"), tool("browser_click"), tool("server_start"), tool("server_logs")];
    expect(toolParts(tools)).toEqual(["2 fichiers lus", "1 recherche", "1 commande", "2 modifications", "2 actions dans le navigateur", "2 actions sur un serveur", "1 appel de connecteur", "1 autre outil"]);
  });

  it("rattache une réflexion seule à l'outil qui la suit", () => {
    const merged = attachReasoning(items(said("", "je cherche"), tool("grep"), said("Trouvé.", "donc"), said("", "et ensuite ?"), said("", "en cours")));
    expect(kinds(merged)).toEqual(["grep", "assistant", "assistant", "assistant"]);
    expect(merged[0].reasoning).toBe("je cherche");
    expect(merged.slice(1).every((i) => i.reasoning === undefined)).toBe(true);
  });
});

describe("« En bref » d'une réponse", () => {
  it("sépare la conclusion, son détail et la suite", () => {
    expect(splitBrief("En bref : la version vient du run.\nLe code reste en 0.3.0.\n\nDans `release.yml`…")).toEqual({
      title: "la version vient du run.",
      detail: "Le code reste en 0.3.0.",
      rest: "Dans `release.yml`…",
    });
  });

  it("accepte le gras et l'anglais", () => {
    expect(splitBrief("**En bref :** c'est réglé.")?.title).toBe("c'est réglé.");
    expect(splitBrief("**En bref : c'est réglé.**")?.title).toBe("c'est réglé.");
    expect(splitBrief("In short: done.\n\nMore.")).toEqual({ title: "done.", detail: "", rest: "More." });
  });

  it("ignore une réponse qui ne commence pas ainsi", () => {
    expect(splitBrief("Voici en bref : rien.")).toBeNull();
    expect(splitBrief("En bref, rien.")).toBeNull();
    expect(splitBrief("En bref :\n\nrien")).toBeNull();
  });
});

describe("fichiers lus d'un tour", () => {
  const read = (path: string, result: string, status: ToolBlock["status"] = "done"): ToolBlock => ({
    ...tool("read_file", status), id: path + result.length, args: JSON.stringify({ path }), result,
  });

  it("donne les lignes rendues par chaque lecture", () => {
    const rows = filesRead([
      read("a.yml", "   98\tx\n   99\ty\n  108\tz\n… 40 lignes de plus"),
      read("b.json", "    1\t{"),
      read("c.txt", "(fichier vide)"),
      tool("bash"),
    ]);
    expect(rows.map((r) => [r.path, r.lines])).toEqual([["a.yml", "98-108"], ["b.json", "1"], ["c.txt", "—"]]);
  });

  it("saute les lectures en erreur ou sans chemin", () => {
    expect(filesRead([read("a", "introuvable", "error"), { ...tool("read_file"), args: "{" }])).toEqual([]);
  });
});

describe("fichiers modifiés d'un tour", () => {
  const write = (args: object, status: ToolBlock["status"] = "done"): ToolBlock => ({ ...tool("write_file", status), args: JSON.stringify(args) });
  const edit = (args: object): ToolBlock => ({ ...tool("edit_file"), args: JSON.stringify(args) });

  it("additionne les écritures par fichier", () => {
    const rows = changedFiles([
      write({ path: "a.py", content: "x\ny\nz\n" }),
      edit({ path: "b.py", old_string: "1\n2", new_string: "1\n2\n3" }),
      edit({ path: "a.py", old_string: "y", new_string: "y\nw" }),
      tool("bash"),
    ]);
    expect(rows).toEqual([
      { path: "a.py", added: 5, removed: 1 },
      { path: "b.py", added: 3, removed: 2 },
    ]);
  });

  it("saute les écritures en erreur ou illisibles", () => {
    expect(changedFiles([write({ path: "a" }, "error"), { ...tool("edit_file"), args: "{" }, write({ content: "x" })])).toEqual([]);
  });
});
