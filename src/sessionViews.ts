// Les fils affichés, par session : lus une fois auprès du cœur, puis tenus à jour par ses
// événements, sans trou ni doublon même s'ils arrivent pendant la lecture.
import type { EventEnvelope, SessionData } from "./api";
import { applyEvent, fromStored, type SessionView } from "./blocks";

/** Appelé quand un événement est dans le fil. */
type Shown = (view: SessionView) => void;
/** Un événement arrivé pendant une lecture ; `shown` : encore à appeler. */
type Arrived = { env: EventEnvelope; shown: Shown | null };

export class SessionViews {
  readonly map = new Map<string, SessionView>();
  /** Événements arrivés pendant la lecture d'une session. */
  private arrived = new Map<string, Arrived[]>();
  /** Dernière lecture demandée pour chaque session. */
  private reads = new Map<string, Promise<SessionView>>();

  constructor(
    private read: (id: string) => Promise<SessionData>,
    private changed: () => void,
  ) {}

  /** Le fil de la session, lu s'il ne l'est pas encore. `quiet` : voir `SessionView.quiet`. */
  async open(id: string, quiet = false): Promise<SessionView> {
    const view = this.map.get(id) ?? (await (this.reads.get(id) ?? this.reload(id, quiet)));
    if (!quiet) view.quiet = false;
    return view;
  }

  /** Relit le fil. Les lectures d'une session se suivent : la dernière demandée est la dernière affichée. */
  reload(id: string, quiet = false): Promise<SessionView> {
    if (!this.arrived.has(id)) this.arrived.set(id, []);
    const before = this.reads.get(id)?.catch(() => {}) ?? Promise.resolve();
    const next: Promise<SessionView> = before.then(() => this.load(id, quiet));
    this.reads.set(id, next);
    const done = () => {
      if (this.reads.get(id) === next) this.reads.delete(id);
    };
    next.then(done, done);
    return next;
  }

  private async load(id: string, quiet: boolean) {
    const arrived = this.arrived.get(id) ?? [];
    this.arrived.set(id, arrived);
    try {
      const view = fromStored(await this.read(id));
      view.quiet = this.map.get(id)?.quiet ?? quiet;
      for (const { env } of arrived) applyEvent(view, env);
      this.map.set(id, view);
      for (const { shown } of arrived) shown?.(view);
      this.changed();
      return view;
    } finally {
      this.arrived.delete(id);
    }
  }

  /**
   * Un événement du cœur. `shown` : appelé une fois qu'il est dans le fil ; jamais pour une session
   * que rien ne suit. Un tour qui commence dans une session jamais ouverte (objectif, superviseur,
   * autre écran) la fait lire : on sait ainsi qu'elle travaille, et si elle attend un accord.
   */
  receive(env: EventEnvelope, shown: Shown) {
    const id = env.session_id;
    const view = this.map.get(id);
    if (view) {
      applyEvent(view, env);
      shown(view);
      this.changed();
    } else if (!this.arrived.has(id)) {
      if (env.event.type !== "turn_start") return;
      this.reload(id, true).catch(() => {});
    }
    this.arrived.get(id)?.push({ env, shown: view ? null : shown });
  }
}
