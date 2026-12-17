// Les deux bots des préréglages, pour les tests.
import type { Bot } from "./api";

const role = { server: "", model: "", thinking: "", temperature: null, max_tokens: null, images: "" } as const;

export const zabrico: Bot = { id: "zabrico", name: "Zabrico", color: "yellow", icon: "apricot", card: "", engine: { kind: "model", ...role } };
export const leza: Bot = { id: "leza", name: "Léza", color: "coral", icon: "gecko", card: "", engine: { kind: "cli", agent: "claude", model: "" } };
export const botList = [zabrico, leza];
