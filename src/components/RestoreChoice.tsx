import { files } from "../appHelpers";

/**
 * Case « remettre les fichiers dans leur état d'avant », proposée quand la conversation reprend à
 * un message : en le modifiant ou en le rejouant.
 */
export function RestoreChoice(p: {
  /** Fichiers écrits par l'agent depuis ce message, que Willy peut remettre en état. */
  restorable: string[];
  restore: boolean;
  onRestore: (restore: boolean) => void;
  /** Voir ce que la restauration changerait. */
  onPreview: () => void;
}) {
  return (
    <label
      className="flex items-center gap-2 mt-1 text-fg cursor-pointer"
      title={`Remet dans leur état d'avant : ${p.restorable.join(", ")}. Tes propres modifications de ces fichiers seraient perdues. Hors d'un dépôt git, ce qu'une commande du terminal a changé n'est pas couvert.`}
    >
      <input type="checkbox" checked={p.restore} onChange={(e) => p.onRestore(e.target.checked)} />
      Remettre aussi {files(p.restorable.length)} dans {p.restorable.length > 1 ? "leur" : "son"} état d'avant
      <button
        className="h-6 px-1 text-muted underline hover:text-fg"
        onClick={(e) => {
          e.preventDefault();
          p.onPreview();
        }}
      >
        Voir ce qui change
      </button>
    </label>
  );
}
