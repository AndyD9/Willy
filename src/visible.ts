// Les caractères qui ne se voient pas, ou qui changent le sens de lecture : dans une commande à
// autoriser, ils feraient lire autre chose que ce qui sera lancé.

const HIDDEN = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u;
/** Des lettres coréennes sans dessin. */
const BLANK = [0x115f, 0x1160, 0x3164, 0xffa0];
const JOINER = 0x200d;
const isEmoji = (code: number) => (code >= 0x1f000 && code < 0x20000) || (code >= 0x2600 && code < 0x27c0) || code === 0xfe0f;

/** Le même texte, où chacun se lit par son code : « ⟨U+202E⟩ ». */
export function visible(text: string) {
  let [out, before] = ["", 0];
  for (const c of text) {
    const code = c.codePointAt(0)!;
    // Le joint de deux emojis n'en fait qu'un seul : il se voit.
    const plain = c === "\n" || c === "\t" || (code === JOINER && isEmoji(before));
    const hidden = !plain && (HIDDEN.test(c) || BLANK.includes(code));
    out += hidden ? `⟨U+${code.toString(16).toUpperCase().padStart(4, "0")}⟩` : c;
    before = code;
  }
  return out;
}
