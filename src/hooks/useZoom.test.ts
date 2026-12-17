import { describe, expect, it } from "vitest";
import { nextZoom, zoomKey } from "./useZoom";

describe("zoom de l'interface", () => {
  it("reconnaît les touches, claviers américain et français", () => {
    expect(zoomKey({ key: "=", code: "Equal" })).toBe("in");
    expect(zoomKey({ key: "+", code: "NumpadAdd" })).toBe("in");
    expect(zoomKey({ key: "-", code: "Equal" })).toBe("out");
    expect(zoomKey({ key: "à", code: "Digit0" })).toBe("reset");
    expect(zoomKey({ key: "k", code: "KeyK" })).toBe(null);
  });

  it("avance d'un cran, s'arrête aux bouts et revient à la taille normale", () => {
    expect(nextZoom(1, "in")).toBe(1.1);
    expect(nextZoom(1, "out")).toBe(0.9);
    expect(nextZoom(1.5, "in")).toBe(1.5);
    expect(nextZoom(0.8, "out")).toBe(0.8);
    expect(nextZoom(1.25, "reset")).toBe(1);
    expect(nextZoom(7, "in")).toBe(1);
  });
});
