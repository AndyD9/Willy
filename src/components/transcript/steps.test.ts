import { describe, expect, it } from "vitest";
import type { Block, ToolBlock } from "../../blocks";
import { changedFiles, clusterActions, splitBrief, splitTurn, toolsLabel } from "./steps";
import { toolLabel, toolSummary } from "./tools";

const tool = (name: string, status: ToolBlock["status"] = "done"): ToolBlock => ({
  kind: "tool", id: name, name, args: "{}", result: "ok", images: [], isError: status === "error", status, permission: null, children: [],
});
const said = (text: string, reasoning = ""): Block => ({ kind: "assistant", text, reasoning, streaming: false });
const items = (...blocks: Block[]) => blocks.map((block, key) => ({ block, key }));
const kinds = (list: { block: Block }[]) => list.map((i) => (i.block.kind === "tool" ? i.block.name : i.block.kind));

describe("actions réunies en une ligne", () => {
  const rows = (...blocks: Block[]) =>
    clusterActions(items(...blocks)).map((r) =>
      r.kind === "actions" ? [...r.items.map((i) => (i.reasoning ? `${i.block.name} (${i.reasoning})` : i.block.name)), ...(r.thinking ? [`(${r.thinking})`] : [])] : kinds([r.item])[0],
    );

  it("réunit tous les outils entre deux phrases, avec leurs réflexions", () => {
    expect(rows(said("Je regarde."), tool("read_file"), said("", "hmm"), tool("bash"), said("", "et puis"), said("Fait."), tool("grep"))).toEqual([
      "assistant", ["read_file", "bash (hmm)", "(et puis)"], "assistant", ["grep"],
    ]);
  });

  it("laisse sa ligne à une réflexion que rien n'accompagne", () => {
    expect(rows(said("", "hmm"))).toEqual(["assistant"]);
    expect(rows(said("", "a"), said("", "b"), tool("bash"))).toEqual([["bash (a\n\nb)"]]);
  });

  it("garde à part un sous-agent et une demande d'autorisation", () => {
    const asking: ToolBlock = { ...tool("edit_file", "running"), permission: { resolved: null } as ToolBlock["permission"] };
    const clustered = clusterActions(items(tool("bash"), said("", "je délègue"), tool("task"), tool("bash"), asking));
    expect(clustered.map((r) => (r.kind === "one" ? kinds([r.item])[0] : r.items.length))).toEqual([1, "task", 1, "edit_file"]);
    expect(clustered[1].kind === "one" && clustered[1].item.reasoning).toBe("je délègue");
  });
});

describe("nom et résumé d'un outil", () => {
  it("dit la commande sans le dossier où elle tourne", () => {
    expect(toolSummary("bash", { command: "cd /Users/moi/projet && wc -l index.html" })).toBe("wc -l index.html");
    expect(toolSummary("bash", { command: "cd 'mon projet'; ls" })).toBe("ls");
    expect(toolSummary("bash", { command: "cd src" })).toBe("cd src");
  });

  it("désigne une session par son titre, jamais par son id", () => {
    expect(toolSummary("read_session", { session: "80dd0620-2376-4e52-b6da-61274e00fbd8" })).toBe("");
    expect(toolSummary("read_session", { session: "Export CSV" })).toBe("Export CSV");
    expect(toolsLabel([tool("session_changes"), tool("message_session")])).toBe("1 message à une session, 1 coup d'œil aux sessions");
  });

  it("lit le nom d'un outil de connecteur", () => {
    expect([toolLabel("bash"), toolLabel("mcp__figma__get_screenshot"), toolLabel("inconnu")]).toEqual(["Commande", "figma · get_screenshot", "inconnu"]);
  });
});

describe("étapes d'un tour fini", () => {
  it("replie tout ce qui précède la réponse finale", () => {
    const { steps, shown } = splitTurn(items(said("Je regarde."), tool("read_file"), said("", "hmm"), tool("bash"), said("C'est fait.")));
    expect(kinds(steps)).toEqual(["assistant", "read_file", "assistant", "bash"]);
    expect(shown.map((i) => i.block)).toEqual([said("C'est fait.")]);
  });

  it.each(["propose_session", "start_session"])("laisse visibles la session (%s) et la phrase qui l'amène", (name) => {
    const offer: ToolBlock = { ...tool(name), result: "[proposal p1] ok" };
    const { steps, shown } = splitTurn(items(said("Je regarde."), tool("read_file"), tool("grep"), said("D'accord."), offer, said("À toi.")));
    expect(kinds(steps)).toEqual(["assistant", "read_file", "grep"]);
    expect(kinds(shown)).toEqual(["assistant", name, "assistant"]);
    expect(clusterActions(shown).map((r) => r.kind)).toEqual(["one", "one", "one"]);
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
    expect(toolsLabel(tools)).toBe("2 modifications, 1 commande, 2 fichiers lus…");
    expect(toolsLabel([tool("todo_write"), tool("todo_write")])).toBe("Plan mis à jour");
    expect(toolsLabel(tools.slice(0, 3))).toBe("2 fichiers lus, 1 recherche");
    expect(toolsLabel(tools.slice(6))).toBe("2 actions dans le navigateur, 2 actions sur un serveur, 1 appel de connecteur…");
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
