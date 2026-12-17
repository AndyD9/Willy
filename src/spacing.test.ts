// La grille de 4px (voir index.css), vérifiée sur les classes écrites dans les composants.
import { describe, expect, it } from "vitest";

const files = import.meta.glob("./**/*.tsx", { query: "?raw", import: "default", eager: true }) as Record<string, string>;

/** Chaque classe fautive, avec son fichier. */
function find(pattern: RegExp) {
  return Object.entries(files).flatMap(([file, text]) => [...text.matchAll(pattern)].map((m) => `${file} : ${m[0].trim()}`));
}

const START = String.raw`(?<![\w-])-?`;
const END = String.raw`(?![\w.-])`;

describe("grille de 4px", () => {
  it("lit bien les composants", () => {
    expect(Object.keys(files).length).toBeGreaterThan(40);
  });

  it("les écarts et les marges restent dans l'échelle (4, 8, 12, 16, 24, 32…)", () => {
    expect(find(new RegExp(`${START}(?:[pm][xytrbl]?|gap(?:-[xy])?|space-[xy])-(?:5|7|9|11|\\d+\\.5)${END}`, "g"))).toEqual([]);
  });

  it("les contrôles font 24, 32 ou 40px", () => {
    expect(find(new RegExp(`${START}(?:h|w|size|min-h)-(?:7|9|11|\\d+\\.5)${END}`, "g"))).toEqual([]);
  });

  it("pas de dimension arbitraire en px", () => {
    expect(find(new RegExp(`${START}(?:[pm][xytrbl]?|gap|h|w|size|min-h|min-w|max-h|max-w|text|leading|rounded)-\\[[\\d.]+px\\]`, "g"))).toEqual([]);
  });

  it("une liste se sépare avec `rules`, qui n'ajoute pas de hauteur", () => {
    expect(find(new RegExp(`${START}divide-[xy]${END}`, "g"))).toEqual([]);
  });

  it("un menu déroulant passe par SelectBox, qui garde ses marges dans WebKit", () => {
    expect(find(/<select\b/g)).toEqual(["./components/SelectBox.tsx : <select"]);
  });
});
