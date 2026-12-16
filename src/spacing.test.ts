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

  it("jamais deux valeurs pour la même dimension : l'ordre du CSS trancherait, pas le nôtre", () => {
    const twice = Object.entries(files).flatMap(([file, text]) =>
      [...text.matchAll(/"([^"\n]*)"|`([^`\n]*)`/g)].flatMap((m) => {
        const seen = new Map<string, string>();
        return (m[1] ?? m[2]).split(/\s+/).flatMap((c) => {
          const key = c.match(/^((?:[@\w-]+:)*)-?(h|w|size|min-[hw]|max-[hw]|[pm][xytrbl]?|gap(?:-[xy])?|rounded)-[\w./[\]]+$/);
          if (!key) return [];
          const before = seen.get(key[1] + key[2]);
          seen.set(key[1] + key[2], c);
          return before && before !== c ? [`${file} : ${before} ${c}`] : [];
        });
      }),
    );
    expect(twice).toEqual([]);
  });

  it("une icône cède sa taille à celle qu'on lui donne", () => {
    expect(files["./components/icons.tsx"]).not.toMatch(/[" ](?:h|w|size)-\d/);
  });

  it("les paliers suivent la place du bloc (@md:), pas la fenêtre", () => {
    // Les réglages couvrent tout, et leurs fenêtres (`fixed`) empêchent d'en faire un conteneur.
    const viewport = find(/(?<![\w@:-])(?:max-)?(?:sm|md|lg|xl|2xl):[a-z-]/g).filter((f) => !f.startsWith("./components/SettingsPage.tsx"));
    expect(viewport).toEqual([]);
  });

  it("une liste se sépare avec `rules`, qui n'ajoute pas de hauteur", () => {
    expect(find(new RegExp(`${START}divide-[xy]${END}`, "g"))).toEqual([]);
  });

  it("un menu déroulant passe par SelectBox, qui garde ses marges dans WebKit", () => {
    expect(find(/<select\b/g)).toEqual(["./components/SelectBox.tsx : <select"]);
  });
});
