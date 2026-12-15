// Géométrie du canevas : la vue (décalage et zoom) qui passe des coordonnées du canevas à celles
// de l'écran, en fonctions pures pour être testées sans navigateur.

export interface View {
  /** Décalage, en pixels d'écran, de l'origine du canevas dans le panneau. */
  x: number;
  y: number;
  zoom: number;
}

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

export const MIN_ZOOM = 0.05;
export const MAX_ZOOM = 4;
/** Marge laissée autour des cadres quand on ajuste la vue. */
const FIT_MARGIN = 48;

export const clampZoom = (z: number) => Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, z));

/** Change le zoom en gardant immobile le point de l'écran (`px`, `py`) : celui sous le curseur. */
export function zoomAt(view: View, zoom: number, px: number, py: number): View {
  const z = clampZoom(zoom);
  const k = z / view.zoom;
  return { x: px - (px - view.x) * k, y: py - (py - view.y) * k, zoom: z };
}

/** Rectangle qui contient tous les cadres ; null s'il n'y en a aucun. */
export function bounds(boxes: Box[]): Box | null {
  if (boxes.length === 0) return null;
  const left = Math.min(...boxes.map((b) => b.x));
  const top = Math.min(...boxes.map((b) => b.y));
  const right = Math.max(...boxes.map((b) => b.x + b.width));
  const bottom = Math.max(...boxes.map((b) => b.y + b.height));
  return { x: left, y: top, width: right - left, height: bottom - top };
}

/** Vue qui montre tous les cadres, centrés, sans agrandir au-delà de 100 %. */
export function fit(boxes: Box[], width: number, height: number): View {
  const b = bounds(boxes);
  if (!b || width <= 0 || height <= 0) return { x: FIT_MARGIN, y: FIT_MARGIN, zoom: 1 };
  const zoom = clampZoom(Math.min((width - 2 * FIT_MARGIN) / b.width, (height - 2 * FIT_MARGIN) / b.height, 1));
  return {
    x: (width - b.width * zoom) / 2 - b.x * zoom,
    y: (height - b.height * zoom) / 2 - b.y * zoom,
    zoom,
  };
}

/** Un rectangle du canevas, en coordonnées du panneau. */
export function toScreen(view: View, b: Box): Box {
  return { x: view.x + b.x * view.zoom, y: view.y + b.y * view.zoom, width: b.width * view.zoom, height: b.height * view.zoom };
}
