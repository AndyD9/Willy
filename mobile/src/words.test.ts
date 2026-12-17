import { describe, expect, it } from "vitest";
import type { Objective } from "../../src/components/objectives/objectivesApi";
import { askWords, faceReason, fitsHome, home, macLine, needsFace, plain, question, recentLine, type Ask, type Recent } from "./words";

const ask = (over: Partial<Ask> = {}): Ask => ({ session: "s", id: "p", tool: "bash", title: "Exécuter une commande", detail: "ls", ...over });
const recent = (id: string, over: Partial<Recent> = {}): Recent =>
  ({ session: { id, title: id, updated_at: 100 }, project: "p", running: false, doing: null, outcome: "done", error: null, said: "Fait.", ...over }) as Recent;
const objective = (session_id: string, state: Objective["state"] = "active") => ({ session_id, state }) as Objective;

describe("accueil", () => {
  it("met chaque conversation dans une seule liste, la plus pressante", () => {
    const recents = [recent("a", { running: true }), recent("b", { running: true }), recent("c", { said: "Je l'achète ?" }), recent("d")];
    const lists = home(recents, [ask({ session: "a" })], [objective("c")], 0);
    expect(lists.waiting.map((w) => [w.session, !!w.ask, w.question])).toEqual([
      ["a", true, null],
      ["c", false, "Je l'achète ?"],
    ]);
    expect(lists.running.map((r) => r.session.id)).toEqual(["b"]);
    expect(lists.done.map((r) => r.session.id)).toEqual(["d"]);
  });

  it("une question n'attend que dans un objectif en cours, pas dans une conversation finie", () => {
    const asked = [recent("a", { said: "Autre chose ?" })];
    expect(home(asked, [], [], 0).waiting).toEqual([]);
    expect(home(asked, [], [objective("a", "done")], 0).waiting).toEqual([]);
  });

  it("ne dit pas fini ce qui n'a jamais commencé, ni ce qui l'était déjà à la visite d'avant", () => {
    expect(home([recent("vide", { outcome: null, said: null }), recent("vu")], [], [], 100).done).toEqual([]);
    expect(home([recent("vide", { outcome: null, said: null })], [], [], 0).done).toEqual([]);
  });

  it("résume une conversation en une ligne", () => {
    expect(recentLine(recent("a", { said: "**Trois** annonces. La suite…" }))).toBe("Trois annonces.");
    expect(recentLine(recent("a", { running: true, doing: { tool: "bash", arguments: '{"command":"pnpm test"}' } }))).toBe("Commande : pnpm test");
    expect(recentLine(recent("a", { outcome: "failed", error: "Plus de place. Vide le disque." }))).toBe("Plus de place.");
    expect(recentLine(recent("a", { outcome: "stopped" }))).toBe("Arrêté, travail gardé");
  });
});

describe("question", () => {
  it.each([
    ["Trois annonces.\n\nJe contacte le vendeur ?", "Je contacte le vendeur ?"],
    ["Voilà. Je le fais ? Je ne le fais pas sans ton accord.", "Je le fais ?"],
    ["Je passe à Node 22.4 ?", "Je passe à Node 22.4 ?"],
    ["Pourquoi ? Parce que.\n\nC'est fait.", null],
    ["C'est fait.", null],
    [null, null],
  ])("%s", (said, expected) => expect(question(said)).toBe(expected));
});

describe("demande d'accord", () => {
  it("dit ce qui est demandé, avec les mots du Mac", () => {
    expect(askWords(ask()).short).toBe("Veut lancer une commande");
    expect(askWords(ask({ tool: "edit_file", title: "Modifier src/a.ts" }))).toEqual({ short: "Veut modifier src/a.ts", full: "Modifier src/a.ts ?" });
    expect(askWords(ask({ tool: "mcp__mail__send", title: "mcp__mail__send" })).short).toContain("mail · send");
  });

  it("vérifie qui tient le téléphone, sauf pour un fichier du projet", () => {
    expect(needsFace(ask())).toBe(true);
    expect(needsFace(ask({ tool: "request_folder" }))).toBe(true);
    expect(needsFace(ask({ tool: "outil_inconnu" }))).toBe(true);
    expect(needsFace(ask({ tool: "write_file" }))).toBe(true);
    expect(needsFace(ask({ tool: "write_file", ordinary: true }))).toBe(false);
  });

  it("Face ID dit ce qui sera autorisé", () => {
    expect(faceReason(ask({ detail: "cd a\nrm -rf b" }), "Mac")).toBe("Pour lancer « cd a… » sur Mac");
    expect(faceReason(ask({ tool: "write_file", title: "Écrire ~/.zshenv (hors du projet)" }), "Mac")).toBe("Pour autoriser « Écrire ~/.zshenv (hors du projet) » sur Mac");
  });

  it("une longue commande se lit avant d'y répondre", () => {
    expect(fitsHome("pnpm test\n")).toBe(true);
    expect(fitsHome("a\n".repeat(6))).toBe(false);
    expect(fitsHome("a".repeat(300))).toBe(false);
  });
});

it("met un texte Markdown en clair", () => {
  expect(plain("## **Gras** et [un lien](https://x.test)\n- `code`")).toBe("Gras et un lien - code");
});

it("dit dans quel état est le Mac", () => {
  const status = { mac: null, refusal: null };
  expect(macLine({ ...status, state: "linked" }, null, null)).toBe("Joignable");
  expect(macLine({ ...status, state: "linked" }, false, null)).toBe("Joignable, modèle éteint");
  expect(macLine({ ...status, state: "away" }, true, null)).toBe("Injoignable");
  expect(macLine({ ...status, state: "refused" }, true, 1)).toBe("Liaison refusée");
});
