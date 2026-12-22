import type { KeptCopy } from "../api";
import { homePath } from "../appHelpers";

/** Après le retrait d'un projet : les copies de sessions isolées restées sur le disque, et où. */
export function keptCopies(kept: KeptCopy[]) {
  return (
    <>
      <p>Willy n'efface que les copies où il est sûr de ne rien perdre. Reste sur le disque :</p>
      <ul className="mt-2 flex flex-col gap-2">
        {kept.map((c) => (
          <li key={c.path}>
            <div className="text-fg">{c.title}</div>
            <div className="font-mono break-all">{homePath(c.path)}</div>
          </li>
        ))}
      </ul>
    </>
  );
}
