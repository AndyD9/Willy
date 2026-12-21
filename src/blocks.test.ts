import { describe, expect, it } from "vitest";
import type { AgentEvent, Proposal, SessionData } from "./api";
import { applyEvent, authorOf, emptyView, fromStored, groupBlocks, originLabel, pendingPermission, proposedBy, startTurn, STOPPED, userBlocksAfter, waitsFor, type Block, type SessionView, type ToolBlock, type UserBlock } from "./blocks";

/** Fin ordinaire d'un tour. */
const END: AgentEvent = { type: "turn_end", outcome: "done", next: false };

function play(view: SessionView, events: (AgentEvent | [string, AgentEvent])[]) {
  for (const e of events) {
    const [parent, event] = Array.isArray(e) ? e : [null, e];
    applyEvent(view, { seq: view.seq + 1, session_id: "s", parent, event });
  }
  return view;
}

function stored(messages: SessionData["messages"], running = false): SessionData {
  return { messages, live: [], seq: 0, queued: null, plan: [], running, bot: null, pins: [], carried_files: [], instructions: emptyView().instructions, usage: null, spent: [], supervision: null, proposals: [] };
}

describe("auteur des réponses", () => {
  it("garde l'auteur de chaque réponse enregistrée, et signe celles du tour en cours", () => {
    const view = fromStored(
      stored([
        { parent: null, message: { role: "user", content: "Salut" } },
        { parent: null, message: { role: "assistant", content: "Bonjour", bot: "leza" } },
        { parent: null, message: { role: "user", content: "Continue" } },
        { parent: null, message: { role: "assistant", content: "Je reprends", bot: "zabrico" } },
      ]),
    );
    expect(view.blocks.map(authorOf)).toEqual([null, "leza", null, "zabrico"]);
    // Chaque événement porte son bot : deux d'entre eux peuvent parler dans la même session.
    const say = (bot: string | undefined, event: AgentEvent) => applyEvent(view, { seq: view.seq + 1, session_id: "s", parent: null, bot, event });
    say("leza", { type: "text_delta", text: "Me revoilà" });
    say("leza", { type: "assistant_end" } as AgentEvent);
    say("zabrico", { type: "text_delta", text: "Moi aussi" });
    say(undefined, { type: "error", message: "coupé" });
    expect(view.blocks.slice(4).map(authorOf)).toEqual(["leza", "zabrico", null]);
  });

  it("commence un nouveau groupe de réponses quand un autre bot parle", () => {
    const said = (text: string, bot: string): Block => ({ kind: "assistant", text, reasoning: "", streaming: false, bot });
    const blocks: Block[] = [
      { kind: "user", text: "Salut", attachments: [] },
      // Une note de Willy ne coupe pas les réponses en deux, et n'a pas d'en-tête à elle.
      { kind: "notice", message: "compte rendu" },
      said("Bonjour", "leza"),
      { kind: "notice", message: "note" },
      said("Suite", "leza"),
      said("Je reprends", "zabrico"),
    ];
    expect(groupBlocks(blocks).map((g) => [g.kind, g.bot, g.items.length])).toEqual([
      ["user", null, 1],
      ["bot", "leza", 4],
      ["bot", "zabrico", 1],
    ]);
  });
});

describe("plusieurs bots dans un tour", () => {
  const from = (view: SessionView, bot: string | undefined, event: AgentEvent) => applyEvent(view, { seq: view.seq + 1, session_id: "s", parent: null, bot, event });

  it("sait qui parle et qui suit, jusqu'à la fin du tour", () => {
    const view = emptyView();
    from(view, "leza", { type: "turn_start" });
    expect([view.bot, view.round]).toEqual(["leza", null]);
    from(view, "leza", { type: "round", queue: ["zabrico"], used: 1, max: 6 });
    expect(view.round).toEqual({ queue: ["zabrico"], used: 1, max: 6 });
    from(view, "leza", { ...END, next: true });
    expect([view.bot, view.round]).toEqual([null, null]);
    from(view, "zabrico", { type: "turn_start" });
    expect([view.bot, view.round]).toEqual(["zabrico", null]);
  });

  it("retrouve qui parle et qui suit dans une fenêtre ouverte en plein tour", () => {
    const round: AgentEvent = { type: "round", queue: ["zabrico"], used: 0, max: 6 };
    const data = { ...stored([{ parent: null, message: { role: "user", content: "@Léza @Zabrico" } }], true), bot: "leza" };
    expect(fromStored(data)).toMatchObject({ bot: "leza", round: null });
    expect(fromStored({ ...data, live: [{ session_id: "s", parent: null, bot: "leza", event: round }] }).round?.queue).toEqual(["zabrico"]);
  });
});

describe("applyEvent", () => {
  it("assemble le texte reçu en morceaux dans un seul bloc", () => {
    const view = play(emptyView(), [
      { type: "turn_start" },
      { type: "reasoning_delta", text: "je " },
      { type: "reasoning_delta", text: "réfléchis" },
      { type: "text_delta", text: "Bon" },
      { type: "text_delta", text: "jour" },
      { type: "assistant_end" },
      END,
    ]);
    expect(view.blocks).toEqual([{ kind: "assistant", text: "Bonjour", reasoning: "je réfléchis", streaming: false }]);
    expect(view.running).toBe(false);
    expect(view.activity).toBeNull();
  });

  it("retire une réponse vide à la fin du message", () => {
    const view = play(emptyView(), [{ type: "text_delta", text: "  " }, { type: "assistant_end" }]);
    expect(view.blocks).toEqual([]);
  });

  it("garde les images d'un résultat d'outil, en direct comme à la relecture", () => {
    const live = play(emptyView(), [
      { type: "tool_call", id: "t1", name: "mcp__figma__get_screenshot", arguments: "{}" },
      { type: "tool_result", id: "t1", content: "[image image/png]", is_error: false, images: ["a.png"] },
      { type: "tool_call", id: "t2", name: "bash", arguments: "{}" },
      { type: "tool_result", id: "t2", content: "ok", is_error: false },
    ]);
    expect(live.blocks).toMatchObject([{ images: ["a.png"] }, { images: [] }]);
    const reread = fromStored(
      stored([
        { parent: null, message: { role: "assistant", content: "", tool_calls: [{ id: "t1", name: "mcp__figma__get_screenshot", arguments: "{}" }] } },
        { parent: null, message: { role: "tool", content: "[image image/png]", tool_call_id: "t1", images: ["a.png"] } },
      ]),
    );
    expect(reread.blocks).toMatchObject([{ kind: "tool", images: ["a.png"] }]);
  });

  it("montre les images jointes sous le message de l'utilisateur, en direct comme à la relecture", () => {
    const sent = emptyView();
    startTurn(sent, { text: "regarde", attachments: ["shot.png"], sent_id: "m1" });
    const said = { type: "user_message" as const, text: "regarde", attachments: ["shot.png"], images: ["a.png"] };
    play(sent, [{ ...said, sent_id: "m1" }]);
    expect(sent.blocks).toMatchObject([{ kind: "user", images: ["a.png"] }]);
    // Écrit sur un autre écran : il apparaît ici, une fois.
    play(sent, [{ ...said, sent_id: "ailleurs" }]);
    expect(sent.blocks).toMatchObject([{ images: ["a.png"] }, { kind: "user", attachments: ["shot.png"], images: ["a.png"] }]);
    const reread = fromStored(
      stored([{ parent: null, message: { role: "user", content: "regarde", attachments: ["shot.png"], images: ["a.png"] } }]),
    );
    expect(reread.blocks).toMatchObject([{ kind: "user", attachments: ["shot.png"], images: ["a.png"] }]);
  });

  it("range les événements d'un sous-agent sous son appel d'outil", () => {
    const view = play(emptyView(), [
      { type: "tool_call", id: "t1", name: "task", arguments: "{}" },
      ["t1", { type: "text_delta", text: "dans le sous-agent" }],
      ["t1", { type: "tool_call", id: "t2", name: "read_file", arguments: "{}" }],
      ["t1", { type: "tool_result", id: "t2", content: "ok", is_error: false }],
      { type: "tool_result", id: "t1", content: "rapport", is_error: false },
    ]);
    expect(view.blocks).toHaveLength(1);
    const task = view.blocks[0];
    if (task.kind !== "tool") throw new Error("bloc d'outil attendu");
    expect(task.result).toBe("rapport");
    expect(task.children.map((b) => b.kind)).toEqual(["assistant", "tool"]);
    const read = task.children[1];
    expect(read.kind === "tool" && read.status).toBe("done");
  });

  it("suit une demande d'autorisation jusqu'à la réponse", () => {
    const view = play(emptyView(), [
      { type: "tool_call", id: "t1", name: "bash", arguments: "{}" },
      { type: "permission_request", request_id: "r1", tool: "bash", title: "ls", detail: "" },
    ]);
    expect(pendingPermission(view.blocks)?.id).toBe("t1");
    play(view, [{ type: "permission_resolved", request_id: "r1", allowed: false }]);
    expect(pendingPermission(view.blocks)).toBeNull();
  });

  it("montre la demande sous l'outil qui la pose, quand plusieurs tournent", () => {
    const view = play(emptyView(), [
      { type: "tool_call", id: "t1", name: "bash", arguments: "{}" },
      { type: "tool_call", id: "t2", name: "bash", arguments: "{}" },
      { type: "permission_request", request_id: "r1", call: "t1", tool: "bash", title: "ls", detail: "" },
    ]);
    expect(pendingPermission(view.blocks)?.id).toBe("t1");
  });

  it("suit le message qui attend la fin du tour", () => {
    const message = { text: "Et après ?", attachments: [] };
    const view = play(emptyView(), [{ type: "turn_start" }, { type: "queued", message }]);
    expect(view.queued).toEqual(message);
    expect(view.blocks).toEqual([]);
    play(view, [{ ...END, next: true }, { type: "queued", message: null }, { type: "turn_start" }, { type: "user_message", text: message.text }]);
    expect(view.queued).toBeNull();
    expect(view.blocks).toMatchObject([{ kind: "user", text: "Et après ?" }]);
  });

  it("trouve une demande d'autorisation dans un sous-agent", () => {
    const view = play(emptyView(), [
      { type: "tool_call", id: "t1", name: "task", arguments: "{}" },
      ["t1", { type: "tool_call", id: "t2", name: "bash", arguments: "{}" }],
      ["t1", { type: "permission_request", request_id: "r1", tool: "bash", title: "ls", detail: "" }],
    ]);
    expect(pendingPermission(view.blocks)?.id).toBe("t2");
  });

  it("à la fin du tour, ferme ce qui tournait encore", () => {
    const view = play(emptyView(), [
      { type: "turn_start" },
      { type: "tool_call", id: "t1", name: "bash", arguments: "{}" },
      { type: "permission_request", request_id: "r1", tool: "bash", title: "ls", detail: "" },
      { type: "compacting" },
      { type: "error", message: "Interrompu." },
      END,
    ]);
    const tool = view.blocks[0];
    if (tool.kind !== "tool") throw new Error("bloc d'outil attendu");
    expect(tool.status).toBe("error");
    expect(tool.result).toBe("Interrompu.");
    expect(tool.permission?.resolved).toBe(false);
    expect(view.blocks.some((b) => b.kind === "summary")).toBe(false);
    expect(view.blocks.at(-1)).toEqual({ kind: "error", message: "Interrompu." });
  });

  it("remplace le résumé en attente par le résumé reçu", () => {
    const view = play(emptyView(), [{ type: "compacting" }, { type: "compacted", summary: "résumé", covered: 12 }]);
    expect(view.blocks).toEqual([{ kind: "summary", text: "résumé", covered: 12, pending: false }]);
    expect(view.lastCompaction).not.toBeNull();
  });
});

describe("fromStored", () => {
  it("reconstruit les blocs d'une session enregistrée", () => {
    const view = fromStored(
      stored([
        { parent: null, message: { role: "user", content: "salut", attachments: ["a.md"] } },
        {
          parent: null,
          message: { role: "assistant", content: "je lis", tool_calls: [{ id: "t1", name: "task", arguments: "{}" }] },
        },
        { parent: "t1", message: { role: "user", content: "consigne du sous-agent" } },
        { parent: "t1", message: { role: "assistant", content: "fini" } },
        { parent: null, message: { role: "tool", content: "échec", tool_call_id: "t1", is_error: true } },
        { parent: null, message: { role: "assistant", content: "[Résumé] ce qui précède", is_summary: true } },
      ]),
    );
    expect(view.blocks.map((b) => b.kind)).toEqual(["user", "assistant", "tool", "summary"]);
    expect(view.blocks[0]).toEqual({ kind: "user", text: "salut", attachments: ["a.md"] });
    const tool = view.blocks[2];
    if (tool.kind !== "tool") throw new Error("bloc d'outil attendu");
    expect(tool.status).toBe("error");
    // La consigne envoyée au sous-agent n'est pas affichée comme un message de l'utilisateur.
    expect(tool.children.map((b) => b.kind)).toEqual(["assistant"]);
    expect(view.blocks[3]).toMatchObject({ kind: "summary", text: "ce qui précède" });
  });

  it("marque interrompu un outil resté sans résultat quand rien ne tourne", () => {
    const calls = [{ id: "t1", name: "bash", arguments: "{}" }];
    const messages = [{ parent: null, message: { role: "assistant" as const, content: "", tool_calls: calls } }];
    const idle = fromStored(stored(messages));
    expect(idle.blocks[0]).toMatchObject({ kind: "tool", status: "error", result: "Interrompu." });
    const running = fromStored(stored(messages, true));
    expect(running.blocks[0]).toMatchObject({ kind: "tool", status: "running" });
    expect(running.activity?.phase).toBe("prompt");
  });
});

describe("session relue en plein tour", () => {
  const messages: SessionData["messages"] = [
    { parent: null, message: { role: "user", content: "Lance-le." } },
    { parent: null, message: { role: "assistant", content: "Je lance.", tool_calls: [{ id: "t1", name: "bash", arguments: "{}" }] } },
  ];
  const at = (event: AgentEvent) => ({ session_id: "s", parent: null, event });
  const ask: AgentEvent = { type: "permission_request", request_id: "r1", call: "t1", tool: "bash", title: "ls", detail: "ls -l" };

  it("retrouve la demande d'accord, puis la suite, sans répéter l'appel", () => {
    const view = fromStored({ ...stored(messages, true), seq: 40, live: [at({ type: "tool_call", id: "t1", name: "bash", arguments: "{}" }), at(ask)] });
    expect(view.blocks).toHaveLength(3);
    expect(pendingPermission(view.blocks)?.permission).toMatchObject({ requestId: "r1", detail: "ls -l" });
    // Déjà compris dans la lecture : ignoré.
    applyEvent(view, { seq: 40, ...at(ask) });
    applyEvent(view, { seq: 41, ...at({ type: "permission_resolved", request_id: "r1", allowed: true }) });
    expect(pendingPermission(view.blocks)).toBeNull();
  });

  it("continue la phrase commencée", () => {
    const live = [at({ type: "reasoning_delta", text: "Voyons" }), at({ type: "text_delta", text: "Je " })];
    const view = fromStored({ ...stored(messages.slice(0, 1), true), seq: 7, live });
    applyEvent(view, { seq: 8, ...at({ type: "text_delta", text: "lis." }) });
    expect(view.blocks[1]).toEqual({ kind: "assistant", text: "Je lis.", reasoning: "Voyons", streaming: true });
    expect(view.activity?.phase).toBe("writing");
  });

  it("garde l'erreur du dernier tour", () => {
    const view = fromStored({ ...stored(messages.slice(0, 1)), live: [at({ type: "error", message: "injoignable" })] });
    expect(view.blocks.at(-1)).toMatchObject({ kind: "error", message: "injoignable" });
    expect(view.running).toBe(false);
  });
});

describe("supervision", () => {
  it("affiche les messages du superviseur et suit qui pilote", () => {
    const view = play(emptyView(), [
      { type: "supervision", by: "Claude Code", active: true },
      { type: "turn_start" },
      { type: "user_message", text: "Lis d'abord src/a.rs.", origin: "Claude Code" },
    ]);
    expect(view.supervision).toEqual({ by: "Claude Code", active: true });
    expect(view.blocks).toEqual([{ kind: "user", text: "Lis d'abord src/a.rs.", attachments: [], origin: "Claude Code" }]);
    play(view, [{ type: "supervision", by: "Claude Code", active: false }]);
    expect(view.supervision?.active).toBe(false);
  });

  it("garde l'auteur d'un message relu depuis la base", () => {
    const view = fromStored(stored([{ parent: null, message: { role: "user", content: "Stop.", origin: "Codex" } }]));
    expect(view.blocks[0]).toMatchObject({ kind: "user", origin: "Codex" });
  });
});

describe("userBlocksAfter", () => {
  const user = (text: string): UserBlock => ({ kind: "user", text, attachments: [] });
  const reply: Block = { kind: "assistant", text: "ok", reasoning: "", streaming: false };

  it("compte les messages de l'utilisateur envoyés après un bloc", () => {
    const [a, b, c] = [user("a"), user("b"), user("c")];
    const blocks = [a, reply, b, reply, { ...user("superviseur"), origin: "claude" }, c, reply];
    expect(userBlocksAfter(blocks, c)).toBe(0);
    // Un message du superviseur compte : il est enregistré comme un message de l'utilisateur.
    expect(userBlocksAfter(blocks, b)).toBe(2);
    expect(userBlocksAfter(blocks, a)).toBe(3);
  });

  it("situe un message relu depuis la base, avec le texte et les pièces jointes à rejouer", () => {
    const view = fromStored(
      stored([
        { parent: null, message: { role: "user", content: "un", attachments: ["a.md"] } },
        { parent: null, message: { role: "assistant", content: "ok" } },
        { parent: null, message: { role: "user", content: "deux" } },
      ]),
    );
    const first = view.blocks[0];
    if (first.kind !== "user") throw new Error("message de l'utilisateur attendu");
    expect(userBlocksAfter(view.blocks, first)).toBe(1);
    expect(first).toMatchObject({ text: "un", attachments: ["a.md"] });
  });

  it("ne connaît pas un bloc qui n'est plus dans le fil", () => {
    expect(userBlocksAfter([user("a")], user("a"))).toBeNull();
  });
});

describe("le salon", () => {
  const proposal: Proposal = { ...{ id: "p1", room: "s", bot: "leza", title: "Export", task: "Écris par morceaux." }, ...{ lead: "leza", reviewers: [], state: "open", session: null, outcome: null, files: null } };
  const text = "Export\nTerminée par Léza\n\nLéza : c'est fait.";
  const offer = { id: "t1", name: "propose_session", arguments: "{}" };
  const result = "[proposal p1] The user now sees this offer.";

  it("dit pourquoi une session attend", () => {
    const by = (name: string) => ({ kind: "tool", name }) as ToolBlock;
    expect(waitsFor(by("start_session"), false)).toContain("dépôt git");
    expect(waitsFor(by("propose_session"), false)).toContain("dépôt git");
    expect(waitsFor(by("start_session"), true)).toContain("lancements permis");
    expect(waitsFor(by("propose_session"), true)).toBeNull();
  });

  it("relie l'appel d'un bot à la session qu'il propose", () => {
    const view = fromStored({
      ...stored([
        { parent: null, message: { role: "assistant", content: "", bot: "leza", tool_calls: [offer, { ...offer, id: "t2" }, { ...offer, id: "t3", name: "bash" }] } },
        { parent: null, message: { role: "tool", tool_call_id: "t1", content: result } },
        { parent: null, message: { role: "tool", tool_call_id: "t2", content: "unknown bot: Zed", is_error: true } },
        { parent: null, message: { role: "tool", tool_call_id: "t3", content: result } },
      ]),
      proposals: [proposal],
    });
    expect(view.blocks.map(proposedBy)).toEqual(["p1", null, null]);
    play(view, [{ type: "proposal", proposal: { ...proposal, state: "launched" } }, { type: "proposal", proposal: { ...proposal, id: "p2" } }]);
    expect(view.proposals.map((p) => [p.id, p.state])).toEqual([["p1", "launched"], ["p2", "open"]]);
  });

  it("montre des nouvelles d'une session, en direct et à la relecture, sans les prendre pour un message", () => {
    const asked: UserBlock = { kind: "user", text: "Alors ?", attachments: [] };
    const live = play({ ...emptyView(), blocks: [asked] }, [{ type: "report", proposal: "p1", text }]);
    const reread = fromStored(stored([{ parent: null, message: { role: "user", content: text, report: "p1" } }]));
    expect(live.blocks[1]).toEqual({ kind: "report", proposal: "p1", text });
    expect(reread.blocks).toEqual(live.blocks.slice(1));
    expect(userBlocksAfter(live.blocks, asked)).toBe(0);
    expect(groupBlocks(live.blocks).map((g) => g.kind)).toEqual(["user", "plain"]);
  });
});

it("reconnaît ce que le cœur dit d'un arrêt et d'un réveil", () => {
  const rust = import.meta.glob(["../src-tauri/src/agent/mod.rs", "../src-tauri/src/objectives.rs"], { query: "?raw", import: "default", eager: true }) as Record<string, string>;
  expect(rust["../src-tauri/src/agent/mod.rs"]).toContain(`message: "${STOPPED}".into()`);
  const [, wake] = /WAKE_ORIGIN: &str = "(.*)"/.exec(rust["../src-tauri/src/objectives.rs"])!;
  expect(originLabel(wake)).toBe("Réveil programmé");
  expect(originLabel("Claude Code")).toBe("Superviseur · Claude Code");
});
