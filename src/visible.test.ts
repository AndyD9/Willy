import { expect, it } from "vitest";
import { visible } from "./visible";

it("montre ce qui se cache dans une commande, et rien d'autre", () => {
  expect(visible("echo \u202etxt.exe\u202c\u200b\u001b[2K\r")).toBe("echo ⟨U+202E⟩txt.exe⟨U+202C⟩⟨U+200B⟩⟨U+001B⟩[2K⟨U+000D⟩");
  const ordinary = "été — « où ? »\n\tls -l 👨\u200d👩\u200d👧 ✔\ufe0f 日本語";
  expect(visible(ordinary)).toBe(ordinary);
});
