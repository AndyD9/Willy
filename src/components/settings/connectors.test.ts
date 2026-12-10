import { describe, expect, it } from "vitest";
import { CATALOG, customServer, validName } from "./connectors";

describe("connecteurs", () => {
  it("le catalogue ne propose que des noms utilisables et distincts", () => {
    const names = CATALOG.map((c) => c.name);
    expect(names.every(validName)).toBe(true);
    expect(new Set(names).size).toBe(names.length);
  });

  it("une adresse donne un serveur distant, avec son jeton s'il y en a un", () => {
    expect(customServer({ name: "wiki", target: " https://wiki.example/mcp ", token: "" })).toEqual({
      server: { type: "http", url: "https://wiki.example/mcp" },
    });
    expect(customServer({ name: "github", target: "https://api.githubcopilot.com/mcp/", token: " abc " })).toEqual({
      server: { type: "http", url: "https://api.githubcopilot.com/mcp/", headers: { Authorization: "Bearer abc" } },
    });
  });

  it("le reste est la commande d'un serveur local", () => {
    expect(customServer({ name: "fichiers", target: "npx -y @modelcontextprotocol/server-filesystem .", token: "" })).toEqual({
      server: { command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "."] },
    });
    expect(customServer({ name: "seul", target: "mon-serveur", token: "" })).toEqual({ server: { command: "mon-serveur" } });
  });

  it("refuse un nom que le modèle ne pourrait pas appeler, et un formulaire vide", () => {
    expect(customServer({ name: "mon serveur", target: "https://x", token: "" })).toHaveProperty("error");
    expect(customServer({ name: "ok", target: "  ", token: "" })).toHaveProperty("error");
  });
});
