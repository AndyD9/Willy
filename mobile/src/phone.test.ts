import { expect, it } from "vitest";

const files = import.meta.glob(["./**/*.ts", "./**/*.tsx"], { query: "?raw", import: "default", eager: true }) as Record<string, string>;

it("seul phone.ts parle à la partie Rust de l'app", () => {
  const direct = Object.entries(files).filter(([, text]) => /from "@tauri-apps\//.test(text));
  expect(direct.map(([file]) => file)).toEqual(["./phone.ts"]);
});

/** Un enum de remote/src/protocol.rs : ses variantes, en snake_case comme sur la liaison. */
function variants(name: string) {
  const [body] = Object.values(import.meta.glob("../../remote/src/protocol.rs", { query: "?raw", import: "default", eager: true }) as Record<string, string>);
  const found = new RegExp(`pub enum ${name} \\{\\n([\\s\\S]*?)\\n\\}`).exec(body)?.[1] ?? "";
  return [...found.matchAll(/^ {4}([A-Z]\w*)/gm)].map((m) => m[1].replace(/(?!^)([A-Z])/g, "_$1").toLowerCase());
}
const quoted = (start: string) => [...(new RegExp(`${start}([\\s\\S]*?);\\n\\n`).exec(files["./phone.ts"])?.[1] ?? "").matchAll(/"(\w+)"/g)].map((m) => m[1]);

it("ne demande au Mac que ce qu'il connaît", () => {
  const known = variants("Command");
  expect(known.length).toBeGreaterThan(10);
  const asked = quoted("export type Command =").filter((n) => !["active", "paused"].includes(n));
  expect(asked.filter((n) => !known.includes(n))).toEqual([]);
});

it("comprend toutes les raisons d'un refus", () => {
  expect(quoted("export type Refusal =").sort()).toEqual(variants("Refusal").sort());
});
