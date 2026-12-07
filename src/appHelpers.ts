// Petites fonctions et constantes de l'écran principal.
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import type { PermissionMode } from "./api";
import type { Block } from "./blocks";

export const MODES: { value: PermissionMode; label: string; hint: string }[] = [
  { value: "manual", label: "Manuel", hint: "Demande avant chaque modification et chaque commande" },
  { value: "auto", label: "Auto", hint: "Modifie les fichiers seul, demande avant les commandes" },
  { value: "full", label: "Tout autoriser", hint: "Ne demande jamais" },
  {
    value: "yolo",
    label: "Yolo",
    hint: "Autonome : ne pose aucune question, enchaîne plan, sous-agents et vérifications, puis fait un résumé",
  },
];

export type Draft = { text: string; attachments: string[] };

export function hostOf(url: string) {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

/** Notification système, si l'utilisateur l'a permise (demandée à la première). */
export async function notify(title: string, body: string) {
  try {
    let ok = await isPermissionGranted();
    if (!ok) ok = (await requestPermission()) === "granted";
    if (ok) sendNotification({ title, body });
  } catch {
    /* notifications indisponibles */
  }
}

/** Une ligne pour résumer la fin d'un tour : l'erreur, ou le début de la dernière réponse. */
export function turnSummary(blocks: Block[]) {
  for (let i = blocks.length - 1; i >= 0; i--) {
    const b = blocks[i];
    if (b.kind === "error") return `Erreur : ${b.message}`;
    if (b.kind === "assistant" && b.text.trim()) {
      const line = b.text.trim().split("\n")[0].replace(/[#*`_>]/g, "").trim();
      return line.length > 140 ? line.slice(0, 140) + "…" : line;
    }
    if (b.kind === "user") break;
  }
  return "Tour terminé.";
}

export function formatTokens(n: number) {
  return n >= 1000 ? `${(n / 1000).toFixed(n >= 10000 ? 0 : 1)}k` : String(n);
}
