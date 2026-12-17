// Ce que l'app sait du Mac, et ce qu'on lui demande : la forme des données de state.ts.
import type { Bot, Project } from "../../src/api";
import type { MachineStatus } from "../../src/components/machine/machineApi";
import type { Objective } from "../../src/components/objectives/objectivesApi";
import { visible } from "../../src/visible";
import type { AskEvent } from "./phone";
import type { Ask, Recent } from "./words";

/** Un message écrit ici que le Mac n'a pas encore. */
export interface Unsent {
  id: string;
  session: string;
  text: string;
}

/** Réponse à `mac_status` (remote/src/protocol.rs). */
interface MacStatus {
  model: string;
  ready: boolean;
  permission_mode: string;
  /** Absents de ce qu'une version d'avant a gardé. */
  bots?: Pick<Bot, "id" | "name" | "color" | "icon">[];
}

/** Ce qui reste lisible sans le Mac. */
export interface Known {
  projects: Project[];
  assistant: Project | null;
  recents: Recent[];
  objectives: Objective[];
  mac: MacStatus | null;
  machine: MachineStatus | null;
  asks: Ask[];
  /** Dernière fois que le Mac a répondu. */
  seen: number | null;
  /** Fin de la visite d'avant, et de celle-ci quand l'app quitte l'écran. */
  since: number;
  left: number | null;
}

/** Une demande lancée depuis « Nouveau ». */
export interface Launch {
  text: string;
  /** Projet où travailler ; null : l'Assistant. */
  project: string | null;
  isolated: boolean;
  /** Minutes de travail seul par jour : en fait un objectif. */
  budget: number | null;
}

/** Ce qu'on sait d'un Mac dont on ne sait rien. */
export const nothing = (since: number): Known => ({
  projects: [],
  assistant: null,
  recents: [],
  objectives: [],
  mac: null,
  machine: null,
  asks: [],
  seen: null,
  since,
  left: null,
});

export const asAsk = (session: string, e: AskEvent): Ask => ({ session, id: e.request_id, tool: e.tool, title: visible(e.title), detail: visible(e.detail), ordinary: e.ordinary });
