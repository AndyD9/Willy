import { describe, expect, it } from "vitest";
import type { Bot } from "./api";
import { botList, leza, zabrico } from "./bots.test-data";
import { canBeCited, isWritten, mentionChoices, mentions } from "./mentions";

/** Les morceaux cités, avec leur couleur. */
const cited = (text: string, bots: Bot[] = botList) => mentions(text, bots).flatMap((p) => (p.cite ? [`${p.text} ${p.cite.color}`] : []));

// Les mêmes cas que le cœur (src-tauri/src/rounds/tests.rs).
describe("les bots cités", () => {
  it("se reconnaissent sans la casse ni les accents, et le texte reste entier", () => {
    expect(cited("@Léza regarde, puis @ZABRICO.")).toEqual(["@Léza coral", "@ZABRICO yellow"]);
    expect(cited("@leza ?")).toEqual(["@leza coral"]);
    for (const text of ["👋 @Léza, ça va ?", "Léza : @Léza !", "rien", ""]) expect(mentions(text, botList).map((p) => p.text).join("")).toBe(text);
    expect(cited("👋 @Léza !")).toEqual(["@Léza coral"]);
  });

  it("ne sont ni une adresse, ni un chemin, ni le début d'un autre mot", () => {
    expect(cited("moi@leza.fr @leza/notes.md @leza.md @lezard @@leza")).toEqual([]);
    expect(cited("Demande à @leza.")).toEqual(["@leza coral"]);
  });

  it("le nom le plus long l'emporte, et « @tous » les vise tous", () => {
    const deux = { ...leza, id: "deux", name: "Léza Deux", color: "blue" };
    expect(cited("@Léza Deux et @Léza", [leza, deux])).toEqual(["@Léza Deux blue", "@Léza coral"]);
    expect(cited("@tous !")).toEqual(["@tous gray"]);
  });
});

describe("le menu « @ »", () => {
  const names = (query: string, members: Bot[], others: Bot[] = []) => mentionChoices(query, members, others).map((c) => (c.absent ? `+${c.name}` : c.name));

  it("propose les présents, tous à la fois, puis ceux qu'on peut inviter", () => {
    expect(names("", botList)).toEqual(["Zabrico", "Léza", "tous"]);
    expect(names("", [zabrico], [leza])).toEqual(["Zabrico", "+Léza"]);
    expect(names("le", [zabrico], [leza])).toEqual(["+Léza"]);
    expect(names("src", botList)).toEqual([]);
  });

  it("n'a plus rien à compléter quand le nom d'un présent est écrit", () => {
    const [choice] = mentionChoices("leza", [leza], []);
    expect([isWritten(choice, "LEZA"), isWritten(choice, "lez"), isWritten({ ...choice, absent: true }, "leza"), isWritten(undefined, "leza")]).toEqual([true, false, false, false]);
  });
});

describe("le nom d'un bot", () => {
  it("doit pouvoir se citer, et n'être qu'à lui", () => {
    expect(canBeCited("Margouillat", [zabrico])).toBe(true);
    for (const name of ["", "  ", "a@b", "Tous", "zabrico", "ZABRICO "]) expect(canBeCited(name, [zabrico]), name).toBe(false);
  });
});
