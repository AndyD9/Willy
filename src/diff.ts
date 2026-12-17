// Les fichiers modifiés par une session, et la lecture de leur diff.
import type { Changes } from "./api";

/** Fichiers touchés, lignes ajoutées et retirées. */
export function changeTotals(changes: Changes | null | undefined) {
  const files = changes?.files ?? [];
  return { files: files.length, added: files.reduce((n, f) => n + f.added, 0), removed: files.reduce((n, f) => n + f.removed, 0) };
}

export interface FileDiff {
  path: string;
  lines: string[];
}

/** Découpe un diff unifié en un bloc par fichier. */
export function parseDiff(diff: string): FileDiff[] {
  const files: FileDiff[] = [];
  let cur: FileDiff | null = null;
  for (const line of diff.split("\n")) {
    if (line.startsWith("diff --git ")) {
      const m = / b\/(.+)$/.exec(line);
      cur = { path: m ? m[1] : line, lines: [] };
      files.push(cur);
      continue;
    }
    if (!cur) continue;
    // Passé l'en-tête, « --- » est une ligne retirée qui commence par « -- ».
    if (cur.lines.some((l) => l.startsWith("@@"))) {
      cur.lines.push(line);
      continue;
    }
    if (line.startsWith("+++ b/")) cur.path = line.slice(6);
    if (/^(index |--- |\+\+\+ |new file mode|deleted file mode|similarity|rename )/.test(line)) continue;
    cur.lines.push(line);
  }
  return files;
}

export interface DiffLine {
  /** Numéro de la ligne, dans le nouveau fichier ou, pour une ligne retirée, dans l'ancien. */
  n: number | null;
  /** « @ » : début d'un morceau ; son texte dit dans quelle fonction, quand git le sait. */
  sign: "+" | "-" | " " | "@";
  text: string;
}

/** Les lignes d'un fichier du diff, numérotées. */
export function numbered(lines: string[]): DiffLine[] {
  let [before, after] = [0, 0];
  const out: DiffLine[] = [];
  for (const line of lines) {
    const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$/.exec(line);
    if (hunk) {
      [before, after] = [Number(hunk[1]), Number(hunk[2])];
      out.push({ n: null, sign: "@", text: hunk[3] });
    } else if (line.startsWith("+")) out.push({ n: after++, sign: "+", text: line.slice(1) });
    else if (line.startsWith("-")) out.push({ n: before++, sign: "-", text: line.slice(1) });
    else if (line.startsWith(" ")) {
      out.push({ n: after++, sign: " ", text: line.slice(1) });
      before++;
    } else if (line === "new mode 100755") out.push({ n: null, sign: "@", text: "devient exécutable" });
    else if (line === "new mode 100644") out.push({ n: null, sign: "@", text: "n'est plus exécutable" });
  }
  return out;
}
