// Retouche d'un cadre : ce que la page (script inspect.js de Willy) et le canevas s'échangent, et
// la conversion entre les valeurs calculées par le navigateur et ce que le panneau affiche.

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** L'élément choisi dans la page. */
export interface Picked {
  path: string;
  tag: string;
  label: string;
  /** Son texte, s'il n'a pas d'enfant (sinon on ne le change pas). */
  text: string | null;
  /** Son attribut style, pour annuler une retouche. */
  inline: string | null;
  /** Styles calculés, par nom de propriété JavaScript (fontSize…). */
  styles: Record<string, string>;
  rect: Rect;
}

export interface LayerNode {
  path: string;
  tag: string;
  label: string;
  text: string;
  depth: number;
}

/** Messages de la page vers le canevas. */
export type FromPage =
  | { willy: "page"; type: "ready" }
  | { willy: "page"; type: "hover"; rect: Rect | null }
  | ({ willy: "page"; type: "select" } & Picked)
  | { willy: "page"; type: "tree"; nodes: LayerNode[]; scripted: boolean }
  | { willy: "page"; type: "html"; html: string };

/** Messages du canevas vers la page. */
export type ToPage =
  | { type: "mode"; on: boolean }
  | { type: "select"; path: string }
  | { type: "style"; path: string; prop: string; value: string }
  | { type: "text"; path: string; value: string }
  | { type: "restore"; path: string; style: string | null; text: string | null }
  | { type: "serialize" };

export function isFromPage(data: unknown): data is FromPage {
  return !!data && typeof data === "object" && (data as { willy?: unknown }).willy === "page";
}

/** `rgb(47, 111, 237)` → `#2f6fed` ; null pour une couleur transparente ou illisible. */
export function toHex(color: string): string | null {
  const m = color.match(/^rgba?\(\s*(\d+)[,\s]+(\d+)[,\s]+(\d+)(?:\s*[,/]\s*([\d.]+%?))?\s*\)$/);
  if (!m) return /^#[0-9a-f]{6}$/i.test(color) ? color.toLowerCase() : null;
  const alpha = m[4] == null ? 1 : m[4].endsWith("%") ? parseFloat(m[4]) / 100 : parseFloat(m[4]);
  if (alpha === 0) return null;
  return "#" + [m[1], m[2], m[3]].map((v) => Number(v).toString(16).padStart(2, "0")).join("");
}

/** `16px` → `16`, `16.5px` → `16.5` ; les autres valeurs (auto, normal, 50%) telles quelles. */
export function shown(value: string): string {
  const m = value.match(/^(-?\d+(?:\.\d+)?)px$/);
  return m ? String(Math.round(Number(m[1]) * 100) / 100) : value;
}

/** Propriétés sans unité : un nombre seul y reste un nombre. */
const UNITLESS = new Set(["opacity", "font-weight", "line-height", "z-index", "flex-grow", "flex-shrink"]);

/** Ce que l'utilisateur tape, en valeur CSS : un nombre seul devient des pixels, sauf sans unité. */
export function toCss(prop: string, typed: string): string {
  const v = typed.trim();
  return /^-?\d+(\.\d+)?$/.test(v) && !UNITLESS.has(prop) ? `${v}px` : v;
}

/** `fontSize` → `font-size`. */
export const kebab = (name: string) => name.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`);

/** Un champ du panneau des propriétés. */
export interface Field {
  /** Propriété JavaScript, telle que la page l'envoie. */
  key: string;
  label: string;
  kind?: "color" | "select";
  options?: string[];
  /** Ne vaut que pour un conteneur flex ou grid. */
  flexOnly?: boolean;
}

/** Les champs du panneau, par section, dans l'ordre de Figma. */
export const SECTIONS: { title: string; fields: Field[] }[] = [
  { title: "Taille", fields: [{ key: "width", label: "L" }, { key: "height", label: "H" }] },
  {
    title: "Disposition",
    fields: [
      { key: "display", label: "Type", kind: "select", options: ["block", "flex", "grid", "inline", "inline-block", "inline-flex", "none"] },
      { key: "flexDirection", label: "Sens", kind: "select", options: ["row", "column", "row-reverse", "column-reverse"], flexOnly: true },
      { key: "gap", label: "Écart", flexOnly: true },
      {
        key: "justifyContent",
        label: "Axe",
        kind: "select",
        options: ["normal", "flex-start", "center", "flex-end", "space-between", "space-around"],
        flexOnly: true,
      },
      { key: "alignItems", label: "Travers", kind: "select", options: ["normal", "stretch", "flex-start", "center", "flex-end", "baseline"], flexOnly: true },
    ],
  },
  {
    title: "Marge intérieure",
    fields: [
      { key: "paddingTop", label: "Haut" },
      { key: "paddingRight", label: "Droite" },
      { key: "paddingBottom", label: "Bas" },
      { key: "paddingLeft", label: "Gauche" },
    ],
  },
  {
    title: "Marge extérieure",
    fields: [
      { key: "marginTop", label: "Haut" },
      { key: "marginRight", label: "Droite" },
      { key: "marginBottom", label: "Bas" },
      { key: "marginLeft", label: "Gauche" },
    ],
  },
  {
    title: "Remplissage",
    fields: [
      { key: "backgroundColor", label: "Fond", kind: "color" },
      { key: "opacity", label: "Opacité" },
    ],
  },
  {
    title: "Bordure",
    fields: [
      { key: "borderRadius", label: "Arrondi" },
      { key: "borderTopWidth", label: "Épaisseur" },
      { key: "borderTopColor", label: "Couleur", kind: "color" },
    ],
  },
  {
    title: "Texte",
    fields: [
      { key: "color", label: "Couleur", kind: "color" },
      { key: "fontSize", label: "Taille" },
      { key: "fontWeight", label: "Graisse", kind: "select", options: ["300", "400", "500", "600", "700", "800"] },
      { key: "lineHeight", label: "Interligne" },
      { key: "letterSpacing", label: "Approche" },
      { key: "textAlign", label: "Alignement", kind: "select", options: ["start", "left", "center", "right", "justify"] },
      { key: "fontFamily", label: "Police" },
    ],
  },
];

/**
 * Propriété CSS à écrire pour un champ : la bordure se règle sur les quatre côtés à la fois
 * (la page n'envoie que le haut), et une épaisseur sans style visible devient une bordure pleine.
 */
export function cssTargets(key: string, value: string, styles: Record<string, string>): [string, string][] {
  if (key === "borderTopWidth") {
    const out: [string, string][] = [["border-width", value]];
    if (styles.borderTopStyle === "none") out.push(["border-style", "solid"]);
    return out;
  }
  if (key === "borderTopColor") return [["border-color", value]];
  return [[kebab(key), value]];
}
