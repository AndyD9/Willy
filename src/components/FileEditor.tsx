import { useRef, useState } from "react";
import { api, type OpenedFile } from "../api";
import { Dialog } from "./Dialog";
import { FileIcon, Folder } from "./icons";
import { MOD } from "./Kbd";

interface Props {
  sessionId: string;
  file: OpenedFile;
  onReveal: (path: string) => void;
  /** Le fichier vient d'être enregistré : les modifications de la session ont pu changer. */
  onSaved: () => void;
  onClose: () => void;
}

/**
 * Retoucher un fichier du dossier de la session sans quitter Willy ni passer par le modèle : une
 * valeur dans un `.env`, une ligne de configuration.
 */
export function FileEditor({ sessionId, file, onReveal, onSaved, onClose }: Props) {
  const [saved, setSaved] = useState(file.text);
  const [version, setVersion] = useState(file.version);
  const [text, setText] = useState(file.text);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** Question posée dans le pied : le fichier a changé sur le disque, ou on ferme sans enregistrer. */
  const [question, setQuestion] = useState<"changed" | "leave" | null>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  // Le champ de texte rend des « \n » même pour un fichier en CRLF (gardé à l'enregistrement).
  const dirty = text.replace(/\r\n/g, "\n") !== saved.replace(/\r\n/g, "\n");
  const indent = /^\t/m.test(file.text) ? "\t" : "  ";

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(String(e));
    }
    setBusy(false);
    area.current?.focus();
  }

  const save = (force = false) =>
    run(async () => {
      const next = await api.saveFile(sessionId, file.path, text, version, force);
      if (next === null) return setQuestion("changed");
      setVersion(next);
      setSaved(text);
      setQuestion(null);
      onSaved();
    });

  const reload = () =>
    run(async () => {
      const f = await api.openFile(sessionId, file.path);
      setText(f.text);
      setSaved(f.text);
      setVersion(f.version);
      setQuestion(null);
    });

  /** La croix ou Échap : rien ne se perd sans le bouton qui le dit ; à la question, on revient au texte. */
  const close = () => (dirty ? setQuestion(question === "leave" ? null : "leave") : onClose());

  return (
    <Dialog
      title={<span className="font-mono">{file.path}</span>}
      icon={<FileIcon />}
      size="w-full max-w-4xl h-full max-h-[88vh]"
      actions={
        <button className="btn-icon" title="Afficher dans le Finder" aria-label="Afficher dans le Finder" onClick={() => onReveal(file.abs)}>
          <Folder />
        </button>
      }
      onClose={close}
      footer={
        question === "changed" ? (
          <>
            <span className="flex-1 min-w-0 pl-2 text-xs text-warn truncate">Le fichier a changé sur le disque depuis que tu l'as ouvert.</span>
            <button className="btn btn-ghost" disabled={busy} onClick={reload} title="Tes retouches sont perdues">
              Recharger
            </button>
            <button className="btn" disabled={busy} onClick={() => save(true)} title="Ce qui a changé sur le disque est perdu">
              Écraser
            </button>
          </>
        ) : question === "leave" ? (
          <>
            <span className="flex-1 min-w-0 pl-2 text-xs text-warn truncate">Tes retouches ne sont pas enregistrées.</span>
            <button className="btn btn-ghost" onClick={onClose}>
              Fermer sans enregistrer
            </button>
            <button className="btn" autoFocus onClick={() => setQuestion(null)}>
              Continuer
            </button>
          </>
        ) : (
          <>
            <span className={`flex-1 min-w-0 pl-2 text-xs truncate ${error ? "text-bad" : "text-faint"}`}>
              {error ?? "Enregistré tel quel sur le disque, sans passer par le modèle."}
            </span>
            <button className="btn btn-ghost" onClick={close}>
              Fermer
            </button>
            <button className="btn btn-primary" disabled={!dirty || busy} title={`Enregistrer (${MOD}S)`} onClick={() => save()}>
              {dirty ? "Enregistrer" : "Enregistré"}
            </button>
          </>
        )
      }
    >
      <textarea
        ref={area}
        className="flex-1 min-h-0 w-full resize-none bg-bg p-4 text-xs leading-5 font-mono whitespace-pre overflow-auto outline-none focus-visible:shadow-none selectable"
        aria-label={`Contenu de ${file.path}`}
        wrap="off"
        spellCheck={false}
        autoCapitalize="off"
        autoCorrect="off"
        autoFocus
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          if (question === "leave") setQuestion(null);
        }}
        onKeyDown={(e) => {
          if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
            e.preventDefault();
            if (dirty && !busy) save();
          } else if (e.key === "Tab" && !e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey) {
            // Tab indente, comme dans un éditeur ; Échap sort de la fenêtre. `insertText` garde l'annulation.
            e.preventDefault();
            if (!document.execCommand("insertText", false, indent)) e.currentTarget.setRangeText(indent, e.currentTarget.selectionStart, e.currentTarget.selectionEnd, "end");
          }
        }}
      />
    </Dialog>
  );
}
