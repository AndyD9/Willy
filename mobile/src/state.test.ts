// L'état de l'app face à un Mac simulé : ce qu'il garde, ce qu'il renvoie, ce qu'il n'affirme pas.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Backend, Command, Told } from "./phone";
import { Phone } from "./state";
import type { Ask } from "./words";

const LOST = { lost: true, message: "Le Mac ne répond pas." };
const MAC = { key: "k", name: "Mac", willy: "0.6.3" };
const tick = () => vi.advanceTimersByTimeAsync(400);

function fake(kept: Record<string, string> = {}) {
  const sent: Command[] = [];
  let hear: (told: Told) => void = () => {};
  const answers: Record<string, () => unknown> = { recent: () => [], list_projects: () => [], objectives_list: () => [] };
  const mac = {
    begin: vi.fn(async () => ({ state: "connecting", mac: MAC, refusal: null })),
    wake: vi.fn(async () => {}),
    show: vi.fn(async () => {}),
    forget: vi.fn(async () => {}),
    run: vi.fn(async (command: Command) => {
      sent.push(command);
      return answers[command.name]?.() ?? null;
    }),
    approve: vi.fn(async () => true),
    keep: vi.fn(async (name: string, text: string) => void (kept[name] = text)),
    kept: vi.fn(async (name: string) => kept[name] ?? null),
    follow: vi.fn(async (handler: (told: Told) => void) => {
      hear = handler;
      return () => {};
    }),
  };
  return {
    mac,
    sent,
    answers,
    kept,
    of: (name: string) => sent.filter((c) => c.name === name),
    link: (state: "linked" | "away") => hear({ told: "link", state, mac: MAC, refusal: null }),
    tell: (told: Told) => hear(told),
  };
}

async function started(f: ReturnType<typeof fake>, now = () => 1_000_000_000) {
  const phone = new Phone(f.mac as unknown as Backend, now);
  await phone.start();
  return phone;
}

const ask: Ask = { session: "s", id: "p", tool: "bash", title: "Exécuter une commande", detail: "ls" };
const asked = { type: "permission_request", request_id: "p", tool: "bash", title: ask.title, detail: "ls" } as const;
const here = (continued: boolean, asks: { session_id: string; event: typeof asked }[] = []): Told => ({ told: "update", update: { what: "here", continued, running: [], asks } });
const agent = (session_id: string, event: object): Told =>
  ({ told: "update", update: { what: "events", seq: 1, events: [{ kind: "agent", seq: 1, session_id, parent: null, event }] } }) as Told;

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("requestAnimationFrame", (run: () => void) => setTimeout(run, 0));
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("messages", () => {
  it("attendent le retour du Mac, puis partent dans l'ordre et une seule fois", async () => {
    const f = fake();
    const phone = await started(f);
    phone.send("s", "un");
    phone.send("s", "deux");
    await tick();
    expect(f.of("send_message")).toEqual([]);
    expect(JSON.parse(f.kept.unsent)).toHaveLength(2);
    f.link("linked");
    await tick();
    expect(f.of("send_message")).toMatchObject([{ text: "un" }, { text: "deux" }]);
    expect(phone.unsent).toEqual([]);
    expect(JSON.parse(f.kept.unsent)).toEqual([]);
  });

  it("coupé avant la réponse, le message est renvoyé avec le même identifiant", async () => {
    const f = fake();
    const phone = await started(f);
    f.link("linked");
    f.answers.send_message = () => {
      throw LOST;
    };
    phone.send("s", "un");
    await tick();
    expect(phone.unsent).toHaveLength(1);
    delete f.answers.send_message;
    f.link("away");
    f.link("linked");
    await tick();
    const ids = f.of("send_message").map((c) => "sent_id" in c && c.sent_id);
    expect(ids).toHaveLength(2);
    expect(ids[0]).toBe(ids[1]);
  });

  it("un message refusé par le Mac revient dans la saisie et ne bloque pas les suivants", async () => {
    const f = fake();
    const phone = await started(f);
    f.link("linked");
    f.answers.send_message = () => {
      throw { lost: false, message: "Session introuvable." };
    };
    phone.send("s", "un");
    await tick();
    expect(phone.unsent).toEqual([]);
    expect(phone.notice).toContain("Session introuvable.");
    expect(phone.takeBack("s")).toBe("un");
    expect(phone.takeBack("s")).toBe("");
  });
});

describe("accords", () => {
  it("une demande disparaît dès qu'on y répond ailleurs, ou à la fin du tour", async () => {
    const f = fake();
    const phone = await started(f);
    f.link("linked");
    f.tell(here(false, [{ session_id: "s", event: asked }]));
    expect(phone.known.asks).toEqual([ask]);
    f.tell(agent("s", { type: "permission_resolved", request_id: "p", allowed: true }));
    expect(phone.known.asks).toEqual([]);
    f.tell(agent("s", asked));
    f.tell(agent("s", { type: "turn_end", outcome: "stopped", next: false }));
    expect(phone.known.asks).toEqual([]);
  });

  it("Face ID annulé : la demande reste là", async () => {
    const f = fake();
    const phone = await started(f);
    f.link("linked");
    f.tell(here(false, [{ session_id: "s", event: asked }]));
    f.mac.approve.mockRejectedValueOnce({ lost: false, message: "Annulé." });
    await phone.answer(ask, true);
    expect(phone.known.asks).toEqual([ask]);
    expect(phone.answering.size).toBe(0);
    expect(f.mac.approve).toHaveBeenCalledWith("p", "Pour lancer « ls » sur Mac");
  });

  it("refuser ne demande pas Face ID", async () => {
    const f = fake();
    const phone = await started(f);
    await phone.answer(ask, false);
    expect(f.mac.approve).not.toHaveBeenCalled();
    expect(f.of("respond_permission")).toEqual([{ name: "respond_permission", request_id: "p", allow: false }]);
  });
});

describe("liaison", () => {
  it("relit l'accueil après un trou, pas quand rien n'a été manqué", async () => {
    const f = fake();
    await started(f);
    f.tell(here(true));
    await tick();
    expect(f.of("recent")).toHaveLength(0);
    f.tell(here(false));
    await tick();
    expect(f.of("recent")).toHaveLength(1);
  });

  it("« ta dernière visite » n'avance qu'après une vraie absence", async () => {
    let now = 1_000_000_000;
    const f = fake();
    const phone = await started(f, () => now);
    const first = phone.known.since;
    phone.hide();
    now += 60_000;
    phone.wake();
    expect(phone.known.since).toBe(first);
    const left = now;
    phone.hide();
    now += 3_600_000;
    phone.wake();
    expect(phone.known.since).toBe(left);
    expect(f.mac.wake).toHaveBeenCalledTimes(2);
  });

  it("rouverte sans le Mac, l'app montre le dernier état connu", async () => {
    const f = fake();
    const before = await started(f);
    f.tell(here(false, [{ session_id: "s", event: asked }]));
    before.hide();
    const phone = await started(fake({ ...f.kept }));
    expect(phone.known.asks).toEqual([ask]);
    expect(phone.known.seen).toBe(1_000_000_000);
  });

  it("ce qu'une autre version de l'app a gardé n'empêche pas d'ouvrir", async () => {
    const phone = await started(fake({ home: "pas du JSON" }));
    expect(phone.ready).toBe(true);
    expect(phone.known.recents).toEqual([]);
  });

  it("un Mac oublié n'emporte rien d'autre que lui : plus aucune trace", async () => {
    const f = fake();
    const phone = await started(f);
    f.tell(here(false, [{ session_id: "s", event: asked }]));
    phone.send("s", "un");
    await phone.forget();
    expect(phone.known.asks).toEqual([]);
    expect(phone.unsent).toEqual([]);
  });
});
