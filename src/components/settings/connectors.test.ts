import { describe, expect, it } from "vitest";
import { CATALOG, customServer, validName } from "./connectors";

const noClient = { clientId: "", clientSecret: "" };

describe("connecteurs", () => {
  it("le catalogue ne propose que des noms utilisables et distincts", () => {
    const names = CATALOG.map((c) => c.name);
    expect(names.every(validName)).toBe(true);
    expect(new Set(names).size).toBe(names.length);
  });

  it("une adresse donne un serveur distant ; son jeton part à côté, pas dans la configuration", () => {
    expect(customServer({ name: "wiki", target: " https://wiki.example/mcp ", token: "", ...noClient })).toEqual({
      server: { type: "http", url: "https://wiki.example/mcp" },
      secrets: {},
    });
    expect(customServer({ name: "github", target: "https://api.githubcopilot.com/mcp/", token: " abc ", ...noClient })).toEqual({
      server: { type: "http", url: "https://api.githubcopilot.com/mcp/" },
      secrets: { token: "abc" },
    });
  });

  it("un client OAuth créé à la main : l'identifiant dans la configuration, le secret à côté", () => {
    const form = { name: "crm", target: "https://crm.example/mcp", token: "", clientId: " app-1 ", clientSecret: "" };
    const server = { type: "http", url: "https://crm.example/mcp", oauth: { clientId: "app-1" } };
    expect(customServer(form)).toEqual({ server, secrets: {} });
    expect(customServer({ ...form, clientSecret: " s3 " })).toEqual({ server, secrets: { clientSecret: "s3" } });
    expect(customServer({ ...form, token: "abc" })).toHaveProperty("error");
  });

  it("le reste est la commande d'un serveur local", () => {
    expect(customServer({ name: "fichiers", target: "npx -y @modelcontextprotocol/server-filesystem .", token: "", ...noClient })).toEqual({
      server: { command: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", "."] },
      secrets: {},
    });
    expect(customServer({ name: "seul", target: "mon-serveur", token: "", ...noClient })).toEqual({ server: { command: "mon-serveur" }, secrets: {} });
  });

  it("refuse un nom que le modèle ne pourrait pas appeler, et un formulaire vide", () => {
    expect(customServer({ name: "mon serveur", target: "https://x", token: "", ...noClient })).toHaveProperty("error");
    expect(customServer({ name: "ok", target: "  ", token: "", ...noClient })).toHaveProperty("error");
  });
});
