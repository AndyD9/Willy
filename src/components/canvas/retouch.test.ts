import { describe, expect, it } from "vitest";
import { cssTargets, isFromPage, kebab, shown, toCss, toHex } from "./retouch";

describe("retouche d'un cadre", () => {
  it("lit les couleurs calculées par le navigateur", () => {
    expect(toHex("rgb(47, 111, 237)")).toBe("#2f6fed");
    expect(toHex("rgba(0, 0, 0, 0)")).toBeNull();
    expect(toHex("rgba(255, 255, 255, 0.5)")).toBe("#ffffff");
    expect(toHex("rgb(10 20 30 / 50%)")).toBe("#0a141e");
    expect(toHex("#ABCDEF")).toBe("#abcdef");
    expect(toHex("transparent")).toBeNull();
  });

  it("affiche les pixels sans unité et en remet à ce qu'on tape", () => {
    expect(shown("16px")).toBe("16");
    expect(shown("16.666px")).toBe("16.67");
    expect(shown("auto")).toBe("auto");
    expect(toCss("font-size", "18")).toBe("18px");
    expect(toCss("width", " 50% ")).toBe("50%");
    expect(toCss("opacity", "0.5")).toBe("0.5");
    expect(toCss("font-weight", "600")).toBe("600");
  });

  it("écrit les bonnes propriétés CSS", () => {
    expect(kebab("borderTopLeftRadius")).toBe("border-top-left-radius");
    expect(cssTargets("fontSize", "18px", {})).toEqual([["font-size", "18px"]]);
    expect(cssTargets("borderTopWidth", "2px", { borderTopStyle: "none" })).toEqual([["border-width", "2px"], ["border-style", "solid"]]);
    expect(cssTargets("borderTopWidth", "2px", { borderTopStyle: "dashed" })).toEqual([["border-width", "2px"]]);
    expect(cssTargets("borderTopColor", "#000000", {})).toEqual([["border-color", "#000000"]]);
  });

  it("ne prend que les messages de la page", () => {
    expect(isFromPage({ willy: "page", type: "ready" })).toBe(true);
    expect(isFromPage({ willy: "app", type: "mode" })).toBe(false);
    expect(isFromPage({ type: "ready" })).toBe(false);
    expect(isFromPage("ready")).toBe(false);
    expect(isFromPage(null)).toBe(false);
  });
});
