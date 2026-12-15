// Les objectifs de l'Assistant : des conversations qu'il mène seul, réveillé à l'heure qu'il a dite.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import type { Session } from "../../api";

export type ObjectiveState = "active" | "paused" | "done";

export interface Wake {
  /** Secondes depuis 1970. */
  at: number;
  note: string;
  repeat: "hourly" | "daily" | "weekly" | null;
}

export interface LogEntry {
  t: number;
  text: string;
  /** `agent`, `reveil`, `systeme` ou `fin`. */
  kind: string;
}

export interface Objective {
  session_id: string;
  goal: string;
  state: ObjectiveState;
  created: number;
  wake: Wake | null;
  budget_minutes: number;
  used_day: string;
  used_secs: number;
  /** Dernière visite de l'utilisateur. */
  seen: number;
  log: LogEntry[];
}

export const objectivesApi = {
  list: () => invoke<Objective[]>("objectives_list"),
  create: (goal: string, budgetMinutes: number) => invoke<Session>("objective_create", { goal, budgetMinutes }),
  setState: (sessionId: string, value: ObjectiveState) => invoke<void>("objective_set_state", { sessionId, value }),
  setBudget: (sessionId: string, minutes: number) => invoke<void>("objective_set_budget", { sessionId, minutes }),
  wakeNow: (sessionId: string) => invoke<void>("objective_wake_now", { sessionId }),
  seen: (sessionId: string) => invoke<void>("objective_seen", { sessionId }),
  stopAll: () => invoke<void>("objectives_stop_all"),
  openMemory: () => invoke<void>("memory_open"),
};

/** Les objectifs, relus au signal « objectives ». */
export function useObjectives(): Objective[] {
  const [list, setList] = useState<Objective[]>([]);
  useEffect(() => {
    const refresh = () => objectivesApi.list().then(setList, () => setList([]));
    refresh();
    const un = listen("objectives", refresh);
    return () => {
      un.then((f) => f());
    };
  }, []);
  return list;
}

/** Ce que l'agent a écrit depuis la dernière visite. */
export function unseen(o: Objective): LogEntry[] {
  return o.log.filter((e) => e.t > o.seen);
}

/** Date du jour à l'heure locale, AAAA-MM-JJ, comme `clock::today` côté Rust. */
function today(now: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/** Minutes de travail autonome utilisées aujourd'hui. */
export function usedToday(o: Objective, now = new Date()): number {
  return o.used_day === today(now) ? Math.round(o.used_secs / 60) : 0;
}

const REPEAT: Record<NonNullable<Wake["repeat"]>, string> = {
  hourly: "toutes les heures",
  daily: "chaque jour",
  weekly: "chaque semaine",
};

/** « aujourd'hui à 18:00 », « demain à 08:00 », « le 20 déc. à 09:15 ». */
export function when(seconds: number, now = new Date()): string {
  const d = new Date(seconds * 1000);
  const time = d.toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" });
  const tomorrow = new Date(now);
  tomorrow.setDate(now.getDate() + 1);
  if (d.toDateString() === now.toDateString()) return `aujourd'hui à ${time}`;
  if (d.toDateString() === tomorrow.toDateString()) return `demain à ${time}`;
  return `le ${d.toLocaleDateString("fr-FR", { day: "numeric", month: "short" })} à ${time}`;
}

/** Le prochain réveil, en une ligne. */
export function wakeLabel(o: Objective, now = new Date()): string {
  if (o.state === "done") return "Terminé";
  if (o.state === "paused") return "En pause";
  if (!o.wake) return "Pas de réveil prévu";
  const repeat = o.wake.repeat ? `, puis ${REPEAT[o.wake.repeat]}` : "";
  return `Réveil ${when(o.wake.at, now)}${repeat}`;
}

/** Budgets proposés, en minutes de travail seul par jour. */
export const BUDGETS = [15, 30, 60, 120, 240];

export const STATE_LABEL: Record<ObjectiveState, string> = { active: "Actif", paused: "En pause", done: "Terminé" };
