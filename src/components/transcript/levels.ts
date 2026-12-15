// Arrondis des cartes du fil (outils, groupes d'outils) selon leur profondeur, pour tenir la règle
// des arrondis imbriqués : arrondi de la carte = arrondi de ce qu'elle contient + sa marge.
import { createContext, useContext } from "react";

/** Profondeur d'une carte : 0 au premier niveau du fil, 1 dans le corps d'une carte, 2 au-delà. */
export const Depth = createContext(0);

export interface Level {
  /** Arrondi de la carte. */
  card: string;
  /** Marge du corps de la carte (côtés et bas). */
  pad: string;
  /** Arrondi des blocs posés dans le corps (code, diff, images, boutons). */
  inner: string;
  /** Une touche posée dans un bouton du corps, à 4 px de son bord. */
  key: string;
}

export const LEVELS: Level[] = [
  { card: "rounded-lg", pad: "px-2 pb-2", inner: "rounded-sm", key: "h-6 rounded-none" }, // 12 = 4 + 8
  { card: "rounded-sm", pad: "px-1 pb-1", inner: "rounded-none", key: "h-6 rounded-none" }, // 4 = 0 + 4
  { card: "rounded-none", pad: "px-1 pb-1", inner: "rounded-none", key: "h-6 rounded-none" },
];

/** Une demande d'autorisation au premier niveau se détache : 16 = 8 + 8, boutons à 8. */
export const PROMPT: Level = { card: "rounded-xl", pad: "px-2 pb-2", inner: "rounded-md", key: "h-6" };

export function useLevel(prompt = false): Level {
  const depth = useContext(Depth);
  return prompt && depth === 0 ? PROMPT : LEVELS[Math.min(depth, LEVELS.length - 1)];
}
