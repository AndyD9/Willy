import { describe, expect, it } from "vitest";
import { bounds, fit, toScreen, zoomAt, MAX_ZOOM, MIN_ZOOM } from "./geometry";

describe("géométrie du canevas", () => {
  it("zoome autour du curseur sans le déplacer", () => {
    const view = { x: 100, y: 50, zoom: 1 };
    const after = zoomAt(view, 2, 300, 250);
    // Le point du canevas sous le curseur (200, 200) y reste.
    expect((300 - after.x) / after.zoom).toBeCloseTo(200);
    expect((250 - after.y) / after.zoom).toBeCloseTo(200);
    expect(zoomAt(view, 100, 0, 0).zoom).toBe(MAX_ZOOM);
    expect(zoomAt(view, 0, 0, 0).zoom).toBe(MIN_ZOOM);
  });

  it("ajuste la vue sur tous les cadres, sans dépasser 100 %", () => {
    const frames = [
      { x: 0, y: 0, width: 390, height: 844 },
      { x: 470, y: 0, width: 1440, height: 900 },
    ];
    expect(bounds(frames)).toEqual({ x: 0, y: 0, width: 1910, height: 900 });
    const view = fit(frames, 1000, 600);
    const all = toScreen(view, bounds(frames)!);
    expect(all.x).toBeGreaterThanOrEqual(48 - 1e-9);
    expect(all.x + all.width).toBeLessThanOrEqual(1000 - 48 + 1e-9);
    expect(all.y + all.height / 2).toBeCloseTo(300);
    expect(fit([{ x: 10, y: 10, width: 100, height: 100 }], 2000, 2000).zoom).toBe(1);
    expect(fit([], 800, 600)).toEqual({ x: 48, y: 48, zoom: 1 });
  });
});
