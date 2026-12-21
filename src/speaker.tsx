// Qui parle dans la session ouverte : un bot, l'agent CLI de son terminal, ou Willy lui-même (dans
// l'Assistant). Les demandes d'autorisation, les bandeaux et le champ de saisie nomment celui du
// moment ; le fil nomme l'auteur de chaque réponse.
import { createContext, useContext } from "react";
import type { Bot } from "./api";

export interface Speaker {
  name: string;
  /** Son visage ; null : Willy. */
  face: Pick<Bot, "color" | "icon"> | null;
  /** Il parle par un agent CLI : un message écrit pendant son tour lui arrive à la fin du tour. */
  cli?: boolean;
}

export const WILLY: Speaker = { name: "Willy", face: null };

/** L'agent CLI d'une session en terminal : aucun bot ne parle par lui. */
export const speakerOfAgent = (name: string): Speaker => ({ name, face: { color: "gray", icon: "bot" }, cli: true });

export const speakerOfBot = (bot: Bot): Speaker => ({ name: bot.name, face: bot, cli: bot.engine.kind === "cli" });

/** Quand part un message écrit pendant un tour : un bot de la boucle de Willy le lit à son étape
 * suivante (`agent/step_loop.rs`), un agent CLI le reçoit à la fin du tour. */
export function whenQueuedLeaves(speaker: Speaker): string {
  return speaker.cli ? "il partira à la fin du tour" : `${speaker.name} le lira à sa prochaine étape`;
}

/** Les voix d'une session : celle qui répond en ce moment, et celle de chaque bot. */
export interface Speakers {
  current: Speaker;
  /** Qui est derrière cet id de bot (null : celui du moment). */
  of: (bot: string | null) => Speaker;
  /** Les bots qu'on peut citer avec « @ » (aucun dans l'Assistant). */
  bots: Bot[];
  /** Le superviseur du salon ouvert. */
  overseer?: Bot;
}

const Context = createContext<Speakers>({ current: WILLY, of: () => WILLY, bots: [] });
export const SpeakerProvider = Context.Provider;
/** Celui qui répond en ce moment dans la session ouverte. */
export const useSpeaker = () => useContext(Context).current;
/** L'auteur d'une réponse passée. */
export const useSpeakerOf = (bot: string | null) => useContext(Context).of(bot);

export const useIsOverseer = (bot: string | null) => useContext(Context).overseer?.id === bot;

/** Les bots dont le nom, après « @ », se montre comme une citation. */
export const useCitable = () => useContext(Context).bots;

/** Un trait du pictogramme, dans la couleur du dessin. */
const line = (width: number, d: string) => <path d={d} fill="none" stroke="currentColor" strokeWidth={width} strokeLinecap="round" strokeLinejoin="round" />;

/** Les pictogrammes, par leur nom dans `bots.rs` : silhouettes pleines sur une grille de 24, détails dans la couleur du bot. */
const FACES = {
  apricot: (
    <>
      <circle cx="11.5" cy="14.25" r="7.75" />
      <path d="M11.5 6.25C12 2.75 16 1 20.5 2 19.75 6 15.75 7.75 11.5 6.25z" />
      <path d="M7 14.25a4.5 4.5 0 0 1 4.5-4.5" fill="none" stroke="var(--bot-cut)" strokeWidth={1.75} strokeLinecap="round" />
    </>
  ),
  gecko: (
    <>
      {line(5, "M14.5 4.75C15.25 8.5 11.5 10 11.5 13.5")}
      {line(2.5, "M11.5 13.5C11.5 18 16.5 17 16.5 20c0 1.75-2 2.25-3.25 1.5")}
      {line(1.75, "M15 8.5l4-.75 1.25 2.75M12.5 8.5 8.75 6.5 7 8.75M12.5 13.5l4 .25 1 2.5M11 13.5l-4 .5-1 2.75")}
    </>
  ),
  pelican: (
    <>
      {line(4, "M8.25 6C4.5 9 9.5 12.5 6.5 20.5")}
      <circle cx="8.5" cy="5.75" r="3.5" />
      <path d="M10.5 4.5 22.5 8.25C21 15 12.5 17 10.25 9z" />
      <circle cx="8.75" cy="5.25" r="1" fill="var(--bot-cut)" />
      <path d="M11.5 7.5l10 1" fill="none" stroke="var(--bot-cut)" strokeWidth={1.25} strokeLinecap="round" />
    </>
  ),
  anole: (
    <>
      <path d="M9.5 12.5C7.5 18 10.5 22.5 15 22c4-.5 5.5-5.25 3.5-10.5z" opacity=".55" />
      <path d="M22.5 9C20.5 5.75 17.5 5 15.75 4.5 14 2.75 11.5 3.5 10.5 5.25 6 7.25 3 12.5 1.5 21c3.5-4.25 6.5-6.75 10.5-7.5l8.25-1.5c1.75-.25 2.75-1.5 2.25-3z" />
      <path d="M22 9.75l-6.5.75" fill="none" stroke="var(--bot-cut)" strokeWidth={1.25} strokeLinecap="round" />
      <circle cx="14" cy="7" r="1.25" fill="var(--bot-cut)" />
    </>
  ),
  bot: (
    <>
      {line(2, "M12 7V3.5")}
      <rect x="3.5" y="7" width="17" height="13" rx="3" />
      <circle cx="9" cy="13.5" r="1.5" fill="var(--bot-cut)" />
      <circle cx="15" cy="13.5" r="1.5" fill="var(--bot-cut)" />
    </>
  ),
};

/** Les pictogrammes qu'on peut donner à un bot, et comment les nommer. */
export const ICONS: { value: keyof typeof FACES; label: string }[] = [
  { value: "apricot", label: "Abricot" },
  { value: "gecko", label: "Margouillat" },
  { value: "pelican", label: "Pélican" },
  { value: "anole", label: "Anolis" },
  { value: "bot", label: "Robot" },
];

/** Pictogramme d'un bot ; `tinted` : dans sa couleur, sans tuile autour. */
export function BotFace({ face, tinted, className = "size-4" }: { face: Pick<Bot, "color" | "icon">; tinted?: boolean; className?: string }) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="currentColor"
      data-tint={face.color}
      className={`shrink-0 ${tinted ? "bot-ink" : ""} ${className}`}
      aria-hidden="true"
    >
      {FACES[face.icon as keyof typeof FACES] ?? FACES.bot}
    </svg>
  );
}

const TILES = {
  sm: ["size-6 rounded-sm", "size-5"],
  md: ["size-8 rounded-md", "size-6"],
  lg: ["size-10 rounded-md", "size-8"],
} as const;

/** Le visage d'un bot sur une tuile de sa couleur. */
export function BotTile({ face, size }: { face: Pick<Bot, "color" | "icon">; size: keyof typeof TILES }) {
  const [tile, drawing] = TILES[size];
  return (
    <span className={`bot-tile ${tile}`} data-tint={face.color} aria-hidden="true">
      <BotFace face={face} className={drawing} />
    </span>
  );
}

/** Pastille de celui qui parle, en tête de ses réponses. */
export function SpeakerBadge({ speaker }: { speaker: Speaker }) {
  if (speaker.face) return <BotTile face={speaker.face} size="md" />;
  return (
    <span className="brand size-8 rounded-md text-xs" aria-hidden="true">
      W
    </span>
  );
}
