import { describe, expect, it } from "vitest";
import { byHour, percent, size, stateLabel, usage, type MachineStatus, type NetworkRow } from "./machineApi";

const base: MachineStatus = {
  state: "absent",
  step: null,
  progress: null,
  installed: false,
  ready: false,
  error: null,
  disk_used: 0,
  config: { cpus: 4, memory_gb: 4, disk_gb: 20, mac: "", installed: false, internet: true, folders: [] },
  exchange: "/Users/demo/WillyAgent/Échange",
  supported: true,
  control: false,
  snapshots: [],
};

describe("machine", () => {
  it("une machine allumée n'est « Allumée » qu'une fois le bureau prêt", () => {
    expect(stateLabel({ ...base, state: "running" })).toBe("Démarrage");
    expect(stateLabel({ ...base, state: "running", ready: true })).toBe("Allumée");
  });

  it("tailles et avancement", () => {
    expect(size(312 << 20)).toBe("312 Mo");
    expect(size(4.2 * (1 << 30))).toBe("4,2 Go");
    expect(percent(base)).toBeNull();
    expect(percent({ ...base, progress: [150, 300] })).toBe(50);
    expect(percent({ ...base, progress: [5, 0] })).toBeNull();
    expect(usage(1.2 * (1 << 30), 4 * (1 << 30))).toBe("1,2 / 4,0 Go");
    expect(usage(512 << 20, 4 * (1 << 30))).toBe("512 Mo / 4,0 Go");
  });

  it("le journal se regroupe par heure, dans l'ordre reçu", () => {
    const row = (hour: number, host: string): NetworkRow => ({ hour, host, session: null, title: null, requests: 1, blocked: 0 });
    const groups = byHour([row(7200, "a.fr"), row(7200, "b.fr"), row(3600, "a.fr")]);
    expect(groups.map(([h, rows]) => [h, rows.map((r) => r.host)])).toEqual([
      [7200, ["a.fr", "b.fr"]],
      [3600, ["a.fr"]],
    ]);
  });
});
