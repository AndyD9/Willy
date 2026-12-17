import { expect, it } from "vitest";

const read = (found: Record<string, unknown>) => Object.values(found as Record<string, string>);
const [html] = read(import.meta.glob("../docs/captures.html", { query: "?raw", import: "default", eager: true }));
const sources = read(import.meta.glob(["./**/*.{ts,tsx}", "!./**/*.test.ts"], { query: "?raw", import: "default", eager: true }));

/** Les commandes que sert l'aperçu : les clés de `table`, à huit espaces du bord. */
const table = html.slice(html.indexOf("const table = {"), html.indexOf("window.__TAURI_INTERNALS__"));
const served = new Set([...table.matchAll(/^ {8}(\w+):/gm)].map((m) => m[1]));

it("l'aperçu sert toutes les commandes de l'interface", () => {
  const asked = new Set(sources.flatMap((text) => [...text.matchAll(/\bcall(?:<[^(]*>)?\(\s*"(\w+)"/g)].map((m) => m[1])));
  expect(asked.size).toBeGreaterThan(100);
  expect([...asked].filter((c) => !served.has(c))).toEqual([]);
  expect([...served].filter((c) => !asked.has(c))).toEqual([]);
});
