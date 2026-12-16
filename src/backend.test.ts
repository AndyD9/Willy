import { expect, it } from "vitest";

const files = import.meta.glob("./**/*.{ts,tsx}", { query: "?raw", import: "default", eager: true }) as Record<string, string>;

it("seul backend.ts parle au cœur", () => {
  const direct = Object.entries(files).filter(([, text]) => /from "@tauri-apps\/api\/(core|event)"/.test(text));
  expect(direct.map(([file]) => file)).toEqual(["./backend.ts"]);
});
