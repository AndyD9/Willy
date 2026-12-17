import { describe, expect, it } from "vitest";
import { botList } from "../../bots.test-data";
import { citeBots, type Node } from "./citeBots";

const text = (value: string): Node => ({ type: "text", value });
const el = (tagName: string, ...children: Node[]): Node => ({ type: "element", tagName, children });

describe("les bots cités dans une réponse", () => {
  it("prennent leur couleur, dans le texte et ce qui le met en forme", () => {
    const tree: Node = { type: "root", children: [el("p", text("Merci @Léza."), el("strong", text("@Zabrico")))] };
    citeBots(botList)()(tree);
    const p = tree.children![0].children!;
    expect(p.map((n) => n.value ?? n.tagName)).toEqual(["Merci ", "span", ".", "strong"]);
    expect(p[1]).toMatchObject({ properties: { className: ["cite"], dataTint: "coral" }, children: [text("@Léza")] });
    expect(p[3].children![0].properties?.dataTint).toBe("yellow");
  });

  it("restent du texte dans le code, les liens et les passages cités", () => {
    const tree = (): Node => ({ type: "root", children: ["code", "a", "blockquote"].map((tag) => el(tag, text("@Léza"))) });
    const visited = tree();
    citeBots(botList)()(visited);
    expect(visited).toEqual(tree());
  });
});
