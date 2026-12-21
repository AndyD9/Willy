// Les bots cités dans une réponse en Markdown : une étape de react-markdown, sur son arbre HTML.
import type { Bot } from "../../api";
import { mentions } from "../../mentions";

/** Ce qu'il nous faut de l'arbre HTML de react-markdown. */
export interface Node {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, unknown>;
  children?: Node[];
}

/** Là, « @ » ne s'adresse à personne : comme dans le cœur (rounds.rs). */
const NOT_ADDRESSED = new Set(["code", "pre", "a", "blockquote"]);

/** Montre les bots cités dans leur couleur. */
export function citeBots(bots: Bot[]) {
  const visit = (node: Node) => {
    if (!node.children || NOT_ADDRESSED.has(node.tagName ?? "")) return;
    node.children = node.children.flatMap((child): Node[] => {
      // Avant de découper : un nom mis en couleur n'est pas relu.
      visit(child);
      if (child.type !== "text" || !child.value?.includes("@")) return [child];
      return mentions(child.value, bots).map(({ text: value, cite }) =>
        cite
          ? { type: "element", tagName: "span", properties: { className: ["cite"], dataTint: cite.color }, children: [{ type: "text", value }] }
          : { type: "text", value },
      );
    });
  };
  return () => visit;
}
