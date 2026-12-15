import { describe, expect, it } from "vitest";
import { percent, size, stateLabel, type MachineStatus } from "./machineApi";

const base: MachineStatus = {
  state: "absent",
  step: null,
  progress: null,
  installed: false,
  ready: false,
  error: null,
  disk_used: 0,
  config: { cpus: 4, memory_gb: 4, disk_gb: 20, mac: "", installed: false },
  exchange: "/Users/demo/WillyAgent/Échange",
  supported: true,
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
  });
});
