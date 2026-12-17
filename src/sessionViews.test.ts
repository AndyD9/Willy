import { describe, expect, it, vi } from "vitest";
import type { AgentEvent, SessionData } from "./api";
import { emptyView, type SessionView } from "./blocks";
import { SessionViews } from "./sessionViews";

const data = (over: Partial<SessionData> = {}): SessionData => ({
  ...{ messages: [], live: [], seq: 0, queued: null, plan: [], pins: [], carried_files: [], spent: [], running: false, bot: null },
  ...{ instructions: emptyView().instructions, usage: null, supervision: null, proposals: [] },
  ...over,
});
const env = (seq: number, event: AgentEvent) => ({ seq, session_id: "s", parent: null, event });
const text = (seq: number, t: string) => env(seq, { type: "text_delta", text: t });
const said = (view: SessionView | undefined) => view?.blocks.map((b) => (b.kind === "assistant" ? b.text : b.kind));

/** Des lectures auxquelles le test répond quand il veut. */
function setup() {
  const answers: ((d: SessionData) => void)[] = [];
  const read = vi.fn(() => new Promise<SessionData>((done) => answers.push(done)));
  return { views: new SessionViews(read, () => {}), read, answers };
}
const soon = () => new Promise((done) => setTimeout(done));

describe("SessionViews", () => {
  it("ne perd ni ne répète ce qui arrive pendant la lecture", async () => {
    const { views, answers } = setup();
    const shown = vi.fn();
    const opened = views.open("s");
    await soon();
    views.receive(text(11, "Je "), shown);
    views.receive(text(12, "lis."), shown);
    expect(shown).not.toHaveBeenCalled();
    // La lecture comprend déjà le premier morceau.
    answers[0](data({ running: true, seq: 11, live: [{ session_id: "s", parent: null, event: { type: "text_delta", text: "Je " } }] }));
    expect(said(await opened)).toEqual(["Je lis."]);
    expect(shown).toHaveBeenCalledTimes(2);
    views.receive(text(13, " Voilà."), shown);
    expect(said(views.map.get("s"))).toEqual(["Je lis. Voilà."]);
  });

  it("ne lit qu'une fois une session ouverte deux fois de suite", async () => {
    const { views, read, answers } = setup();
    const both = [views.open("s"), views.open("s")];
    await soon();
    answers[0](data());
    const [a, b] = await Promise.all(both);
    expect(a).toBe(b);
    await views.open("s");
    expect(read).toHaveBeenCalledTimes(1);
  });

  it("affiche la dernière lecture demandée, l'ancienne restant à l'écran en attendant", async () => {
    const { views, answers } = setup();
    const first = views.open("s");
    const last = views.reload("s");
    await soon();
    answers[0](data({ seq: 1, live: [{ session_id: "s", parent: null, event: { type: "text_delta", text: "avant" } }] }));
    await first;
    await soon();
    views.receive(text(2, "…"), () => {});
    expect(said(views.map.get("s"))).toEqual(["avant…"]);
    answers[1](data({ seq: 2 }));
    await last;
    expect(said(views.map.get("s"))).toEqual([]);
  });

  it("suit un tour lancé ailleurs, en silence tant que la session n'est pas ouverte", async () => {
    const { views, read, answers } = setup();
    views.receive(text(1, "fin d'un tour inconnu"), () => {});
    expect(read).not.toHaveBeenCalled();
    views.receive(env(2, { type: "turn_start" }), () => {});
    await soon();
    answers[0](data({ running: true, seq: 2 }));
    await soon();
    expect(views.map.get("s")).toMatchObject({ running: true, quiet: true });
    await views.open("s");
    expect(views.map.get("s")?.quiet).toBe(false);
  });

  it("une lecture qui échoue se retente à l'ouverture suivante", async () => {
    const read = vi.fn().mockRejectedValueOnce("base occupée").mockResolvedValue(data());
    const views = new SessionViews(read, () => {});
    await expect(views.open("s")).rejects.toBe("base occupée");
    expect(await views.open("s")).toBeDefined();
  });
});
