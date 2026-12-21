import { expect, it } from "vitest";
import { patched } from "./patch";

it("un changement calculé garde ce qui a changé depuis l'affichage", () => {
  const shown = { name: "Léza", tools: false };
  const now = patched(shown, { name: "Léza 2" });
  expect(patched(now, (n) => ({ tools: n.name === "Léza 2" }))).toEqual({ name: "Léza 2", tools: true });
});
