import { expect, it } from "vitest";
import type { Block } from "../../src/blocks";
import { partsOf } from "./Thread";

const tool = (id: string) => ({ kind: "tool", id, name: "bash", args: "{}", status: "done" }) as Block;
const say = (text: string) => ({ kind: "assistant", text, reasoning: "" }) as Block;
const items = (...blocks: Block[]) => blocks.map((block, key) => ({ block, key }));
const shape = (parts: ReturnType<typeof partsOf>) => parts.map((p) => ("steps" in p ? p.steps.length : "offer" in p ? "offer" : p.block.kind));

it("un tour fini tient en une ligne d'étapes et sa réponse", () => {
  expect(shape(partsOf(items(say("Je lis."), tool("a"), say("Je teste."), tool("b"), say("Fait.")), false))).toEqual([4, "assistant"]);
});

it("pendant le tour, ce qui se dit reste visible entre les étapes", () => {
  expect(shape(partsOf(items(say("Je lis."), tool("a"), tool("b"), say("Je teste."), tool("c")), true))).toEqual(["assistant", 2, "assistant", 1]);
});

it("une réflexion seule ne fait pas une étape", () => {
  expect(shape(partsOf(items(say("")), true))).toEqual([]);
});

it("une session proposée reste visible, hors des étapes", () => {
  const offer = { ...tool("o"), name: "propose_session", result: "[proposal p1] ok" } as Block;
  expect(shape(partsOf(items(tool("a"), tool("b"), say("D'accord."), offer, say("À toi.")), false))).toEqual([2, "assistant", "offer", "assistant"]);
});
