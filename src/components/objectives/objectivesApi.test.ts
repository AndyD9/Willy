import { describe, expect, it } from "vitest";
import { unseen, usedToday, wakeLabel, when, type Objective } from "./objectivesApi";

const now = new Date(2026, 11, 15, 14, 30);
const sec = (d: Date) => Math.floor(d.getTime() / 1000);
const objective = (o: Partial<Objective> = {}): Objective => ({
  session_id: "s",
  goal: "g",
  state: "active",
  created: 0,
  wake: null,
  budget_minutes: 60,
  used_day: "2026-12-15",
  used_secs: 900,
  seen: 100,
  log: [],
  ...o,
});

describe("objectifs", () => {
  it("dit quand vient le réveil", () => {
    expect(when(sec(new Date(2026, 11, 15, 18, 0)), now)).toBe("aujourd'hui à 18:00");
    expect(when(sec(new Date(2026, 11, 16, 8, 0)), now)).toBe("demain à 08:00");
    expect(when(sec(new Date(2026, 11, 20, 9, 15)), now)).toMatch(/^le 20 déc\.? à 09:15$/);
    const wake = { at: sec(new Date(2026, 11, 16, 8, 0)), note: "n", repeat: "daily" as const };
    expect(wakeLabel(objective({ wake }), now)).toBe("Réveil demain à 08:00, puis chaque jour");
    expect(wakeLabel(objective({ wake, state: "paused" }), now)).toBe("En pause");
    expect(wakeLabel(objective(), now)).toBe("Pas de réveil prévu");
  });

  it("compte le budget du jour et le journal non lu", () => {
    expect(usedToday(objective(), now)).toBe(15);
    expect(usedToday(objective({ used_day: "2026-12-14" }), now)).toBe(0);
    const log = [50, 100, 150].map((t) => ({ t, text: String(t), kind: "agent" }));
    expect(unseen(objective({ log })).map((e) => e.t)).toEqual([150]);
  });
});
