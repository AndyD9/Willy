// La machine de WillyAgent (src-tauri/src/machine.rs) : ses commandes, à part de api.ts pour
// que les fusions de Willy n'y touchent pas.
import { invoke } from "@tauri-apps/api/core";

export type MachineState = "absent" | "preparing" | "stopped" | "starting" | "running" | "paused" | "stopping" | "error";

export interface MachineConfig {
  cpus: number;
  memory_gb: number;
  disk_gb: number;
  mac: string;
  installed: boolean;
}

export interface MachineStatus {
  state: MachineState;
  /** Étape en cours (préparation, premier démarrage). */
  step: string | null;
  /** [fait, total] de l'étape. */
  progress: [number, number] | null;
  /** Bureau installé (premier démarrage fini). */
  installed: boolean;
  /** Bureau démarré depuis le dernier démarrage. */
  ready: boolean;
  error: string | null;
  /** Octets réellement écrits sur le disque de la machine. */
  disk_used: number;
  config: MachineConfig;
  /** Dossier d'échange sur le Mac. */
  exchange: string;
  supported: boolean;
}

/** Bornes acceptées par le backend (Config::CPUS, Config::MEMORY_GB). */
export const CPUS = { min: 1, max: 8 };
export const MEMORY_GB = { min: 2, max: 16 };

export const machineApi = {
  status: () => invoke<MachineStatus>("machine_status"),
  prepare: () => invoke<void>("machine_prepare"),
  cancelPrepare: () => invoke<void>("machine_cancel_prepare"),
  start: () => invoke<void>("machine_start"),
  stop: () => invoke<void>("machine_stop"),
  pause: () => invoke<void>("machine_pause"),
  resume: () => invoke<void>("machine_resume"),
  remove: () => invoke<void>("machine_delete"),
  setResources: (cpus: number, memoryGb: number) => invoke<MachineConfig>("machine_set_resources", { cpus, memoryGb }),
  openExchange: () => invoke<void>("machine_open_exchange"),
};

/** Libellé de l'état, pour l'utilisateur. */
export function stateLabel(s: MachineStatus): string {
  switch (s.state) {
    case "absent":
      return "Pas encore créée";
    case "preparing":
      return "Préparation";
    case "stopped":
      return "Éteinte";
    case "starting":
      return "Démarrage";
    case "running":
      return s.ready ? "Allumée" : "Démarrage";
    case "paused":
      return "En pause";
    case "stopping":
      return "Extinction";
    case "error":
      return "En erreur";
  }
}

/** Taille lisible : « 312 Mo », « 4,2 Go ». */
export function size(bytes: number): string {
  if (bytes < 1 << 30) return `${Math.round(bytes / (1 << 20))} Mo`;
  return `${(bytes / (1 << 30)).toFixed(1).replace(".", ",")} Go`;
}

/** Pourcentage de l'avancement, ou null. */
export function percent(s: MachineStatus): number | null {
  if (!s.progress) return null;
  const [done, total] = s.progress;
  return total > 0 ? Math.min(100, Math.floor((done * 100) / total)) : null;
}
