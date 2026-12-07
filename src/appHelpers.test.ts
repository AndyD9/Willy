import { describe, expect, it } from "vitest";
import { formatTokens, hostOf, turnSummary } from "./appHelpers";
import type { Block } from "./blocks";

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
