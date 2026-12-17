// Les bots cités avec « @ » dans un texte : les mêmes règles que le cœur (src-tauri/src/rounds.rs), qui
// décide qui répond. Ici, de quoi les proposer pendant la saisie et les montrer dans le fil.
import type { Bot } from "./api";

/** Après « @ », cite tous les bots présents ; le premier est celui qu'on propose. */
const EVERYONE = ["tous", "all"];

/** Minuscules sans accents, pour chercher « reglages » comme « Réglages ». */
export const fold = (s: string) =>
  s
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();

/** Un morceau de texte ; `cite` : c'est un « @Nom », et la couleur de ce bot (aucune pour « @tous »). */
export interface Part {
  text: string;
  cite?: { color: string };
}

const inWord = (c: string | undefined) => !!c && /[\p{L}\p{N}_\-/@]/u.test(c);

/** Découpe le texte autour des bots cités. Une adresse (`moi@leza.fr`) ou un chemin (`@leza/a.md`) ne citent personne. */
export function mentions(text: string, bots: Bot[]): Part[] {
  // « @Léza Deux » cite Léza Deux, pas Léza.
  const names = [...bots.map((b) => ({ name: fold(b.name.trim()), color: b.color })), ...EVERYONE.map((name) => ({ name, color: "gray" }))]
    .filter((n) => n.name)
    .sort((a, b) => b.name.length - a.name.length);
  // Un accent écrit à part ne compte pas : chaque lettre garde sa place d'origine.
  const letters = [...text.matchAll(/./gsu)].flatMap((m) => fold(m[0]).split("").map((c) => ({ c, at: m.index })));
  const plain = letters.map((l) => l.c).join("");
  const parts: Part[] = [];
  let done = 0;
  for (let i = plain.indexOf("@"); i >= 0; i = plain.indexOf("@", i + 1)) {
    if (i > 0 && (inWord(plain[i - 1]) || plain[i - 1] === ".")) continue;
    const hit = names.find(({ name }) => {
      const next = plain[i + 1 + name.length];
      const file = next === "." && inWord(plain[i + 2 + name.length]);
      return plain.startsWith(name, i + 1) && !inWord(next) && !file;
    });
    if (!hit) continue;
    const start = letters[i].at;
    const end = letters[i + 1 + hit.name.length]?.at ?? text.length;
    if (start > done) parts.push({ text: text.slice(done, start) });
    parts.push({ text: text.slice(start, end), cite: { color: hit.color } });
    done = end;
  }
  if (done < text.length) parts.push({ text: text.slice(done) });
  return parts;
}

/** Ce que propose « @ » : un bot présent, un bot à inviter, ou tous à la fois. */
export interface MentionChoice {
  /** Ce qui s'écrit après « @ ». */
  name: string;
  /** null : tous les bots présents. */
  bot: Bot | null;
  /** Il n'est pas encore dans la conversation. */
  absent: boolean;
}

/** Les bots dont le nom commence par `query`, présents d'abord, puis « tous » s'ils sont plusieurs. */
export function mentionChoices(query: string, members: Bot[], others: Bot[]): MentionChoice[] {
  const all = [
    ...members.map((bot) => ({ name: bot.name, bot, absent: false })),
    ...(members.length > 1 ? [{ name: EVERYONE[0], bot: null, absent: false }] : []),
    ...others.map((bot) => ({ name: bot.name, bot, absent: true })),
  ];
  return all.filter((c) => fold(c.name).startsWith(fold(query)));
}

/** Il ne reste rien à compléter : le nom est écrit, et ce bot est là. */
export const isWritten = (choice: MentionChoice | undefined, query: string) => !!choice && !choice.absent && fold(choice.name) === fold(query);

/** Un nom qu'on peut citer : pas vide, sans « @ », et pas déjà pris. */
export function canBeCited(name: string, others: Bot[]) {
  const wanted = fold(name.trim());
  return !!wanted && !name.includes("@") && !EVERYONE.includes(wanted) && others.every((b) => fold(b.name.trim()) !== wanted);
}
