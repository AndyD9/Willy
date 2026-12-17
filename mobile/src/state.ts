// Ce que l'app sait du Mac, et ce qu'elle lui demande. Une seule instance, modifiée sur place ;
// l'écran se redessine par `follow`. Hors liaison, la dernière version connue reste là.
import type { Changes, Session, SessionData } from "../../src/api";
import { applyEvent, emptyView, fromStored, type SessionView } from "../../src/blocks";
import { asAsk, nothing, type Known, type Launch, type Unsent } from "./known";
import { isLost, messageOf, type Backend, type Refusal, type Status, type Told, type Update } from "./phone";
import { faceReason, refusalText, type Ask, type Recent } from "./words";

const MIN = 60_000;
/** Absent plus longtemps, l'utilisateur revient : « ta dernière visite » est celle d'avant. */
const VISIT = 10 * MIN;
/** À la toute première visite, ce qui s'est fini depuis hier. */
const FIRST = 24 * 60 * MIN;

export class Phone {
  status: Status = { state: "connecting", mac: null, refusal: null };
  known: Known;
  /** L'état gardé a été relu : avant, on ne sait pas encore s'il y a un Mac. */
  ready = false;
  /** Conversation à l'écran, et pourquoi elle ne se lit pas. */
  open: string | null = null;
  unreadable: string | null = null;
  views = new Map<string, SessionView>();
  /** Conversations lues de la mémoire du téléphone, pas encore du Mac. */
  stale = new Set<string>();
  sessions = new Map<string, Session>();
  /** Toutes les conversations, par projet. */
  lists = new Map<string, Session[]>();
  changes = new Map<string, Changes | null>();
  unsent: Unsent[] = [];
  /** Demandes d'accord dont la réponse est en route. */
  answering = new Set<string>();
  /** Nombre à comparer pendant l'ajout du Mac. */
  number: string | null = null;
  /** Un mot à dire à l'utilisateur. */
  notice: string | null = null;
  version = 0;

  private refused = new Map<string, string>();
  private listeners = new Set<() => void>();
  private drawing = false;
  private timers = new Map<string, ReturnType<typeof setTimeout>>();
  private sending = false;

  constructor(
    private mac: Backend,
    private now: () => number = Date.now,
  ) {
    this.known = nothing(now() - FIRST);
  }

  follow = (listener: () => void) => {
    this.listeners.add(listener);
    return () => void this.listeners.delete(listener);
  };
  snapshot = () => this.version;

  /** Redessine, une fois par image au plus. */
  private changed() {
    if (this.drawing) return;
    this.drawing = true;
    requestAnimationFrame(() => {
      this.drawing = false;
      this.version++;
      this.listeners.forEach((f) => f());
    });
  }

  /** Remet à un peu plus tard, et une seule fois, ce qu'une rafale d'événements demande. */
  private soon(name: string, ms: number, run: () => void) {
    clearTimeout(this.timers.get(name));
    this.timers.set(name, setTimeout(run, ms));
  }

  get linked() {
    return this.status.state === "linked";
  }
  get macName() {
    return this.status.mac?.name ?? "ton Mac";
  }
  session(id: string): Session | null {
    return this.sessions.get(id) ?? this.known.recents.find((r) => r.session.id === id)?.session ?? null;
  }
  asksOf(session: string) {
    return this.known.asks.filter((a) => a.session === session);
  }
  objective(session: string) {
    return this.known.objectives.find((o) => o.session_id === session) ?? null;
  }

  say(message: string | null) {
    this.notice = message;
    this.changed();
  }
  private failed(what: string, e: unknown) {
    this.say(`${what} : ${messageOf(e)}`);
  }

  // --- Début et fin de visite

  async start() {
    const [home, unsent] = await Promise.all([this.mac.kept("home"), this.mac.kept("unsent")]).catch(() => [null, null]);
    try {
      if (home) this.known = { ...this.known, ...JSON.parse(home) };
      if (unsent) this.unsent = JSON.parse(unsent);
    } catch {
      // Gardé par une autre version de l'app : le Mac redira tout.
    }
    this.visit();
    await this.mac.follow((told) => this.hear(told));
    this.status = await this.mac.begin();
    this.ready = true;
    this.changed();
  }

  private visit() {
    const { left } = this.known;
    if (left !== null && this.now() - left > VISIT) this.known.since = left;
    this.known.left = null;
  }

  /** L'app quitte l'écran : iOS peut l'arrêter sans prévenir. */
  hide() {
    this.known.left = this.now();
    this.keep();
  }

  /** L'app revient. La liaison ne survit pas à la mise en veille. */
  wake() {
    const away = this.now() - (this.known.left ?? this.now());
    this.visit();
    if (away > 5000) this.mac.wake();
    if (this.linked) this.readHome();
    this.changed();
  }

  private keep() {
    const ignore = () => {};
    this.mac.keep("home", JSON.stringify(this.known)).catch(ignore);
    const view = this.open && !this.stale.has(this.open) ? this.views.get(this.open) : null;
    if (view) this.mac.keep(`session-${this.open}`, JSON.stringify(view)).catch(ignore);
  }

  private keepUnsent() {
    this.mac.keep("unsent", JSON.stringify(this.unsent)).catch((e) => this.failed("Message non gardé", e));
  }

  // --- Ce que le Mac raconte

  hear(told: Told) {
    if (told.told === "paired") this.paired(told.failed, told.refusal);
    else if (told.told === "link") this.link(told);
    else this.learn(told.update);
    this.changed();
  }

  private link({ state, mac, refusal }: Status) {
    const was = this.status.state;
    this.status = { state, mac, refusal };
    if (state === "linked") {
      this.known.seen = this.now();
      this.number = null;
      this.readHome();
      this.flush();
    } else if (was === "linked") this.keep();
  }

  private learn(update: Update) {
    this.known.seen = this.now();
    switch (update.what) {
      case "here":
        this.known.asks = update.asks.map((a) => asAsk(a.session_id, a.event));
        for (const r of this.known.recents) r.running = update.running.includes(r.session.id);
        if (!update.continued) this.readHome();
        break;
      case "session":
        this.read(update.id, update.data);
        break;
      case "unreadable":
        if (update.id === this.open) this.unreadable = update.message;
        break;
      case "events":
        for (const e of update.events) {
          if (e.kind === "signal") this.signal(e.name, e.payload);
          else this.event(e);
        }
    }
    this.soon("keep", 2000, () => this.keep());
  }

  private read(id: string, data: SessionData) {
    this.views.set(id, fromStored(data));
    this.stale.delete(id);
    if (id === this.open) this.unreadable = null;
    this.readChanges(id);
  }

  private event(env: Extract<Extract<Update, { what: "events" }>["events"][number], { kind: "agent" }>) {
    const { session_id: id, event } = env;
    const view = this.views.get(id);
    if (view && id === this.open && !this.stale.has(id)) applyEvent(view, env);
    const recent = this.known.recents.find((r) => r.session.id === id);
    switch (event.type) {
      case "turn_start":
        if (recent) Object.assign(recent, { running: true, doing: null, outcome: null, error: null, said: null });
        this.soon("recents", 300, () => this.readRecents());
        break;
      case "tool_call":
        if (recent && !env.parent) recent.doing = { tool: event.name, arguments: event.arguments };
        break;
      case "turn_end":
        this.known.asks = this.known.asks.filter((a) => a.session !== id);
        if (recent) recent.running = event.next;
        this.soon("recents", 300, () => this.readRecents());
        if (id === this.open) this.readChanges(id);
        break;
      case "permission_request":
        if (!this.known.asks.some((a) => a.id === event.request_id)) this.known.asks = [...this.known.asks, asAsk(id, event)];
        break;
      case "permission_resolved":
        this.settled(event.request_id);
        break;
      case "title": {
        const session = this.session(id);
        if (session) session.title = event.title;
      }
    }
  }

  private settled(request: string) {
    this.answering.delete(request);
    this.known.asks = this.known.asks.filter((a) => a.id !== request);
  }

  private signal(name: string, payload: string) {
    if (name === "objectives") this.soon("objectives", 300, () => this.readInto("objectives", "objectives_list"));
    else if (name === "machine") this.soon("machine", 300, () => this.readInto("machine", "machine_status"));
    else {
      // Des messages retirés du fil : il se relit en entier.
      if (name === "session-reload" && payload === this.open) this.mac.show(payload);
      this.soon("recents", 300, () => this.readRecents());
      if (this.lists.size) this.soon("lists", 300, () => this.readLists());
    }
  }

  // --- Lire

  private async readInto<K extends "projects" | "assistant" | "objectives" | "mac" | "machine">(
    key: K,
    name: "list_projects" | "assistant_project" | "objectives_list" | "mac_status" | "machine_status",
  ) {
    try {
      this.known[key] = await this.mac.run<Known[K]>({ name });
      this.changed();
    } catch (e) {
      if (!isLost(e)) this.failed("Lecture impossible", e);
    }
  }

  private readHome() {
    this.readRecents();
    this.readInto("projects", "list_projects");
    this.readInto("assistant", "assistant_project");
    this.readInto("objectives", "objectives_list");
    this.readInto("machine", "machine_status");
    this.readMac();
  }

  /** L'état du modèle : il peut s'éteindre sans que Willy l'annonce. */
  readMac() {
    if (this.linked) this.readInto("mac", "mac_status");
  }

  private async readRecents() {
    try {
      this.known.recents = await this.mac.run<Recent[]>({ name: "recent", since: this.known.since });
      for (const { session } of this.known.recents) this.sessions.set(session.id, session);
      this.changed();
    } catch (e) {
      if (!isLost(e)) this.failed("Lecture impossible", e);
    }
  }

  async readLists() {
    const projects = [this.known.assistant, ...this.known.projects].filter((p) => p !== null);
    await Promise.all(
      projects.map(async ({ id }) => {
        const list = await this.mac.run<Session[]>({ name: "list_sessions", project_id: id }).catch(() => null);
        if (!list) return;
        this.lists.set(id, list);
        for (const s of list) this.sessions.set(s.id, s);
      }),
    );
    this.changed();
  }

  /** Les fichiers modifiés : rien pour l'Assistant, qui n'a pas de projet. */
  private async readChanges(id: string) {
    const session = this.session(id);
    if (session && session.project_id === this.known.assistant?.id) return;
    try {
      this.changes.set(id, await this.mac.run<Changes | null>({ name: "session_changes", id }));
      this.changed();
    } catch {
      // Le dossier n'est peut-être plus là ; la conversation se lit quand même.
    }
  }

  diff(id: string) {
    return this.mac.run<string>({ name: "session_diff", id });
  }
  image(session: string, name: string) {
    return this.mac.image(session, name);
  }
  direct() {
    return this.mac.direct();
  }

  // --- Agir

  async show(id: string | null) {
    this.keep();
    this.open = id;
    this.unreadable = null;
    this.changed();
    this.mac.show(id);
    if (!id) return;
    if (this.objective(id) && this.linked) this.mac.run({ name: "objective_seen", session_id: id }).catch(() => {});
    if (this.views.has(id)) return;
    const kept = await this.mac.kept(`session-${id}`).catch(() => null);
    // Le Mac a pu répondre entre-temps : sa version est la bonne.
    if (!kept || this.views.has(id)) return;
    try {
      // Une autre version de l'app a pu le garder avec des champs de moins.
      this.views.set(id, { ...emptyView(), ...JSON.parse(kept) });
      this.stale.add(id);
      this.changed();
    } catch {
      // Gardé par une autre version de l'app.
    }
  }

  send(session: string, text: string) {
    this.unsent = [...this.unsent, { id: crypto.randomUUID(), session, text }];
    this.keepUnsent();
    this.changed();
    this.flush();
  }

  /** Envoie ce qui attend, dans l'ordre. Coupé au milieu, le reste attend le retour du Mac. */
  private async flush() {
    if (this.sending) return;
    this.sending = true;
    try {
      while (this.linked && this.unsent.length) {
        const { id, session, text } = this.unsent[0];
        try {
          await this.mac.run({ name: "send_message", session_id: session, text, sent_id: id });
        } catch (e) {
          if (isLost(e)) break;
          // Le Mac n'en veut pas : le garder bloquerait les suivants. Il retourne dans la saisie.
          this.refused.set(session, [this.refused.get(session), text].filter(Boolean).join("\n\n"));
          this.failed(`« ${text.slice(0, 40)} » n'est pas parti`, e);
        }
        this.unsent = this.unsent.filter((m) => m.id !== id);
        this.keepUnsent();
        this.changed();
      }
    } finally {
      this.sending = false;
    }
  }

  /** Le texte que le Mac a refusé pour cette conversation, rendu une fois. */
  takeBack(session: string) {
    const text = this.refused.get(session) ?? "";
    this.refused.delete(session);
    return text;
  }

  async answer(ask: Ask, allow: boolean) {
    if (this.answering.has(ask.id)) return;
    this.answering.add(ask.id);
    this.changed();
    try {
      if (allow) await this.mac.approve(ask.id, faceReason(ask, this.macName));
      else await this.mac.run({ name: "respond_permission", request_id: ask.id, allow: false });
      this.settled(ask.id);
    } catch (e) {
      this.answering.delete(ask.id);
      this.failed(allow ? "Accord non donné" : "Refus non envoyé", e);
    }
    this.changed();
  }

  async stop(session: string) {
    await this.mac.run({ name: "cancel_turn", session_id: session }).catch((e) => this.failed("Arrêt impossible", e));
  }

  async stopAll() {
    await this.mac.run({ name: "stop_all" }).catch((e) => this.failed("Arrêt impossible", e));
    this.readHome();
  }

  async setObjective(session: string, value: "active" | "paused") {
    await this.mac.run({ name: "objective_set_state", session_id: session, value }).catch((e) => this.failed("Changement impossible", e));
  }

  /** Lance une demande ; rend sa conversation, ou rien si elle n'a pas pu naître. */
  async launch({ text, project, isolated, budget }: Launch): Promise<string | null> {
    try {
      if (!project && budget !== null) {
        const session = await this.mac.run<Session>({ name: "objective_create", goal: text, budget_minutes: budget });
        this.sessions.set(session.id, session);
        return session.id;
      }
      const project_id = project ?? this.known.assistant?.id;
      if (!project_id) throw new Error("l'Assistant n'est pas encore connu");
      const session = await this.mac.run<Session>({ name: "create_session", project_id, isolated });
      this.sessions.set(session.id, session);
      this.send(session.id, text);
      return session.id;
    } catch (e) {
      this.failed("Demande non partie", e);
      return null;
    }
  }

  // --- Ajouter et oublier le Mac

  async pair(link: string) {
    this.notice = null;
    try {
      this.number = await this.mac.pair(link.trim());
    } catch (e) {
      this.say(messageOf(e));
    }
    this.changed();
  }

  cancelPair() {
    this.number = null;
    this.mac.cancelPair();
    this.changed();
  }

  private paired(failed: string | null, refusal: Refusal | null) {
    if (failed === null) return;
    this.number = null;
    this.notice = refusal ? refusalText(refusal) : failed;
  }

  async forget() {
    try {
      await this.mac.forget();
    } catch (e) {
      return this.failed("Mac non oublié", e);
    }
    this.known = nothing(this.known.since);
    this.views.clear();
    this.sessions.clear();
    this.lists.clear();
    this.changes.clear();
    this.unsent = [];
    this.open = null;
    this.changed();
  }

  scan() {
    return this.mac.scan();
  }
  stopScan() {
    return this.mac.stopScan();
  }
}
