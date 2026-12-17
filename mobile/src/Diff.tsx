// Les modifications d'une conversation, un fichier à la fois.
import { useEffect, useMemo, useState } from "react";
import { Chevron } from "../../src/components/icons";
import { visible } from "../../src/visible";
import { numbered, parseDiff, type DiffLine } from "../../src/diff";
import { Back } from "./icons";
import { messageOf } from "./phone";
import type { Phone } from "./state";
import { Header } from "./ui";

/** Lignes montrées d'un fichier : au-delà, l'écran ramerait pour rien. */
const MOST = 2000;

const LOOK = { "+": "bg-ok/10 text-ok", "-": "bg-bad/10 text-bad", " ": "text-muted" };

export function Diff({ phone, id, onBack }: { phone: Phone; id: string; onBack: () => void }) {
  const [text, setText] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [at, setAt] = useState(0);
  useEffect(() => {
    phone.diff(id).then(setText, (e) => setFailure(messageOf(e)));
  }, [phone, id]);
  const files = useMemo(() => parseDiff(text ?? ""), [text]);
  const file = files[at];
  const lines = useMemo(() => numbered(file?.lines ?? []), [file]);
  const cut = file ? file.path.lastIndexOf("/") : -1;
  const count = (sign: string) => lines.filter((l) => l.sign === sign).length;

  return (
    <>
      <Header title={file ? file.path.slice(cut + 1) : "Modifications"} sub={file?.path.slice(0, Math.max(cut, 0))} back="Retour à la conversation" onBack={onBack} surface="bg-bg rule-b">
        {file && (
          <span className="pr-2 font-mono text-xs whitespace-nowrap">
            <span className="text-ok">+{count("+")}</span> <span className="text-bad">−{count("-")}</span>
          </span>
        )}
      </Header>
      {/* Un autre fichier se lit depuis le haut. */}
      <main key={at} className="flex-1 min-h-0 overflow-y-auto bg-bg py-2 font-mono text-xs leading-5 selectable">
        {failure && <p className="px-4 py-2 font-sans text-sm text-bad">Modifications illisibles : {failure}</p>}
        {!failure && text === null && <p className="px-4 py-2 font-sans text-sm text-muted">Lecture des modifications…</p>}
        {text !== null && !file && <p className="px-4 py-2 font-sans text-sm text-muted">Rien n'a changé dans ce dossier.</p>}
        {file && lines.length === 0 && <p className="px-4 py-2 font-sans text-sm text-muted">Pas de texte à montrer : fichier binaire, vide ou seulement renommé.</p>}
        {lines.slice(0, MOST).map((l, i) => (
          <Line key={i} line={l} />
        ))}
        {lines.length > MOST && <p className="px-4 py-2 font-sans text-sm text-muted">Encore {lines.length - MOST} lignes, à lire sur le Mac.</p>}
      </main>
      {files.length > 1 && (
        <nav aria-label="Fichiers" className="flex items-center gap-2 bg-bg px-4 pt-2 pb-safe rule-t">
          <button className="square frame frame-line-strong" aria-label="Fichier précédent" disabled={at === 0} onClick={() => setAt(at - 1)}>
            <Back className="size-5" />
          </button>
          <span className="flex-1 text-center text-sm text-muted">
            Fichier {at + 1} sur {files.length}
          </span>
          <button className="square frame frame-line-strong" aria-label="Fichier suivant" disabled={at === files.length - 1} onClick={() => setAt(at + 1)}>
            <Chevron className="size-5" />
          </button>
        </nav>
      )}
    </>
  );
}

function Line({ line: { n, sign, text: raw } }: { line: DiffLine }) {
  const text = visible(raw);
  if (sign === "@") return <div className="mt-2 px-4 py-1 bg-hover text-faint wrap-anywhere">{text || "…"}</div>;
  const indent = text.length - text.trimStart().length;
  return (
    <div className={`flex gap-2 pr-4 ${LOOK[sign]}`}>
      <span className="w-10 shrink-0 text-right text-faint select-none">{n}</span>
      <span className="w-2 shrink-0 select-none">{sign === "-" ? "−" : sign}</span>
      {/* Une ligne trop longue se poursuit sous elle, décalée de deux caractères. */}
      <span className="flex-1 min-w-0 whitespace-pre-wrap wrap-anywhere -indent-[2ch]" style={{ paddingLeft: `${Math.min(indent, 16) + 2}ch` }}>
        {text.trimStart() || " "}
      </span>
    </div>
  );
}
