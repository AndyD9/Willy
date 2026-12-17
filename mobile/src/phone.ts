// Le seul lien avec la partie Rust de l'app (mobile/src-tauri), qui tient la liaison avec le Mac.
// phone.test.ts le vérifie.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { cancel, checkPermissions, Format, requestPermissions, scan } from "@tauri-apps/plugin-barcode-scanner";
import type { EventEnvelope, SessionData } from "../../src/api";

/** Pourquoi le Mac ne veut pas de la liaison (remote/src/protocol.rs). */
export type Refusal =
  | "unknown"
  | "bad_code"
  | "declined"
  | "removed"
  | "phone_too_old"
  | "mac_too_old"
  | "replaced"
  | "closing"
  | "malformed";

export interface Mac {
  key: string;
  name: string;
  willy: string;
}

/** Où en est la liaison (mobile/src-tauri/src/line.rs). */
export interface Status {
  state: "alone" | "connecting" | "linked" | "away" | "refused";
  mac: Mac | null;
  refusal: Refusal | null;
}

/** Une demande d'accord, telle que le Mac la raconte. */
export type AskEvent = Extract<EventEnvelope["event"], { type: "permission_request" }>;

type Numbered = ({ kind: "agent" } & EventEnvelope) | { kind: "signal"; seq: number; name: string; payload: string };

export type Update =
  | { what: "here"; continued: boolean; running: string[]; asks: { session_id: string; event: AskEvent }[] }
  | { what: "session"; id: string; data: SessionData }
  | { what: "unreadable"; id: string; message: string }
  | { what: "events"; seq: number; events: Numbered[] };

export type Told =
  | ({ told: "link" } & Status)
  | { told: "paired"; failed: string | null; refusal: Refusal | null }
  | { told: "update"; update: Update };

/** Ce qu'un téléphone peut demander (remote/src/protocol.rs) ; un accord passe par `approve`. */
export type Command =
  | { name: "list_projects" | "assistant_project" | "objectives_list" | "machine_status" | "mac_status" | "stop_all" }
  | { name: "list_sessions"; project_id: string }
  | { name: "session_changes" | "session_diff"; id: string }
  | { name: "recent"; since: number }
  | { name: "create_session"; project_id: string; isolated: boolean }
  | { name: "send_message"; session_id: string; text: string; sent_id: string }
  | { name: "cancel_turn"; session_id: string }
  | { name: "respond_permission"; request_id: string; allow: false }
  | { name: "objective_create"; goal: string; budget_minutes: number }
  | { name: "objective_set_state"; session_id: string; value: "active" | "paused" }
  | { name: "objective_seen"; session_id: string };

/** Une demande qui n'a pas abouti. `lost` : le Mac ne l'a peut-être pas reçue ; sinon il a dit non. */
interface Failure {
  lost: boolean;
  message: string;
}
export const isLost = (e: unknown) => !!(e as Failure | null)?.lost;
export const messageOf = (e: unknown) => (e as Failure | null)?.message ?? String(e);

export const phone = {
  /** L'écran s'ouvre et ne sait rien : le Mac lui raconte tout à la prochaine liaison. */
  begin: () => invoke<Status>("begin"),
  /** L'app revient à l'écran : la liaison se refait aussitôt. */
  wake: () => invoke<void>("wake"),
  show: (session: string | null) => invoke<void>("show", { session }),
  /** La liaison passe-t-elle tout droit ? null : pas de liaison. */
  direct: () => invoke<boolean | null>("direct"),
  /** Rend le nombre à comparer ; la suite arrive par `paired`. */
  pair: (link: string) => invoke<string>("pair", { link }),
  cancelPair: () => invoke<void>("cancel_pair"),
  forget: () => invoke<void>("forget"),
  run: <T = null>(command: Command) => invoke<T>("run_on_mac", { command }),
  /** `reason` : ce que dit Face ID, s'il s'impose. Faux : quelqu'un a déjà répondu. */
  approve: (requestId: string, reason: string) => invoke<boolean>("approve", { requestId, reason }),
  image: (session: string, name: string) => invoke<ArrayBuffer>("image", { session, name }),
  keep: (name: string, text: string) => invoke<void>("keep", { name, text }),
  kept: (name: string) => invoke<string | null>("kept", { name }),
  follow: (handler: (told: Told) => void) => listen<Told>("told", ({ payload }) => handler(payload)),
  /** Lit le QR code du Mac : l'appareil photo se voit sous la page, là où elle est transparente. */
  async scan(): Promise<string> {
    if ((await checkPermissions()) !== "granted" && (await requestPermissions()) !== "granted")
      throw new Error("L'appareil photo n'est pas autorisé. Colle le lien à la place.");
    return (await scan({ windowed: true, formats: [Format.QRCode] })).content;
  },
  stopScan: () => cancel().catch(() => {}),
};

export type Backend = typeof phone;
