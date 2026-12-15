// La machine de l'Assistant (src-tauri/src/machine.rs) : ses commandes, à part de api.ts pour
// que les fusions de Willy n'y touchent pas.
import { invoke } from "@tauri-apps/api/core";

export type MachineState = "absent" | "preparing" | "stopped" | "starting" | "running" | "paused" | "stopping" | "error";

export interface MachineConfig {
  cpus: number;
  memory_gb: number;
  disk_gb: number;
  mac: string;
  installed: boolean;
  /** Internet branché dans la machine (carte réseau et proxy de l'app). */
  internet: boolean;
  /** Dossiers du Mac donnés à la machine, dans ~/Mac/<nom>. */
  folders: MacFolder[];
}

export interface MacFolder {
  name: string;
  /** Chemin absolu sur le Mac. */
  path: string;
  write: boolean;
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
  /** L'utilisateur a la main : l'agent attend qu'il la rende. */
  control: boolean;
  /** Du plus récent au plus ancien. */
  snapshots: Snapshot[];
}

export interface Snapshot {
  id: string;
  /** Secondes depuis 1970. */
  created: number;
  /** Pris de lui-même au démarrage (un par jour), ou à la main. */
  auto: boolean;
}

/** Le journal du réseau, regroupé par heure, domaine et conversation. */
export interface NetworkRow {
  /** Début de l'heure, en secondes depuis 1970. */
  hour: number;
  host: string;
  session: string | null;
  /** Titre de la conversation. */
  title: string | null;
  requests: number;
  /** Requêtes refusées (Internet coupé, adresse du Mac). */
  blocked: number;
}

/** Mémoire et disque vus de l'intérieur de la machine, en octets. */
export interface MachineStats {
  mem_total: number;
  mem_used: number;
  disk_total: number;
  disk_used: number;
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
  shareFolder: (path: string, write: boolean) => invoke<void>("machine_share_folder", { path, write }),
  unshareFolder: (name: string) => invoke<void>("machine_unshare_folder", { name }),
  showScreen: () => invoke<void>("machine_show_screen"),
  takeControl: () => invoke<void>("machine_take_control"),
  giveBack: (note: string) => invoke<void>("machine_give_back", { note }),
  stats: () => invoke<MachineStats>("machine_stats"),
  snapshot: () => invoke<Snapshot>("machine_snapshot"),
  restore: (id: string) => invoke<void>("machine_restore", { id }),
  deleteSnapshot: (id: string) => invoke<void>("machine_delete_snapshot", { id }),
  setInternet: (on: boolean) => invoke<void>("machine_set_internet", { on }),
  network: (hours: number) => invoke<NetworkRow[]>("machine_network", { hours }),
};

/** Les lignes du journal par heure, la plus récente d'abord (l'ordre du backend est gardé). */
export function byHour(rows: NetworkRow[]): [number, NetworkRow[]][] {
  const groups = new Map<number, NetworkRow[]>();
  for (const r of rows) groups.set(r.hour, [...(groups.get(r.hour) ?? []), r]);
  return [...groups.entries()];
}

/** « 15 déc., 14 h » : l'heure d'un groupe du journal. */
export function hourLabel(hour: number): string {
  const d = new Date(hour * 1000);
  return `${d.toLocaleDateString("fr-FR", { day: "numeric", month: "short" })}, ${d.getHours()} h`;
}

/** Couleur de la pastille d'état. */
export function stateDot(s: MachineStatus): string {
  if (s.state === "error" || s.error) return "bg-bad";
  if (s.state === "running" && s.ready) return "bg-ok";
  if (s.state === "absent" || s.state === "stopped") return "bg-faint";
  return "bg-accent";
}

/** « 1,2 / 4,0 Go », « 512 Mo / 4,0 Go » : ce qui est pris sur ce qu'il y a. */
export function usage(used: number, total: number): string {
  const [u, t] = [size(used), size(total)];
  // L'unité n'est dite qu'une fois quand c'est la même.
  return u.endsWith(" Go") && t.endsWith(" Go") ? `${u.slice(0, -3)} / ${t}` : `${u} / ${t}`;
}

/** Date d'un instantané : « 15 déc., 14:02 ». */
export function snapshotDate(s: Snapshot): string {
  return new Date(s.created * 1000).toLocaleString("fr-FR", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
}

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
