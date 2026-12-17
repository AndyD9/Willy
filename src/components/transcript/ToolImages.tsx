import { useContext, useState } from "react";
import { useImage } from "../../hooks/useImage";
import { Dialog } from "../Dialog";
import { Actions } from "./actions";
import { useLevel } from "./levels";

function ToolImage({ name, load, rounded }: { name: string; load: (name: string) => Promise<ArrayBuffer>; rounded: string }) {
  const url = useImage(name, load);
  const [zoom, setZoom] = useState(false);
  if (url === false) return <div className="text-xs text-faint">Image introuvable.</div>;
  if (!url) return <div className={`h-40 w-64 max-w-full ${rounded} frame bg-bg`} aria-label="Image en cours de lecture" />;
  return (
    <>
      <button className={`block max-w-full overflow-hidden ${rounded} frame bg-bg hover:frame-line-strong`} title="Agrandir" onClick={() => setZoom(true)}>
        <img src={url} alt="Image de la session" className="block max-w-full max-h-80" />
      </button>
      {zoom && (
        <Dialog title="Image" size="max-w-[92vw] max-h-[92vh]" onClose={() => setZoom(false)}>
          <div className="overflow-auto">
            <img src={url} alt="Image de la session" className="block max-w-none" />
          </div>
        </Dialog>
      )}
    </>
  );
}

/** Les images d'un résultat d'outil, visibles sans déplier la carte. Rien si l'option est éteinte. */
export function ToolImages({ names }: { names: string[] }) {
  const level = useLevel();
  return <Pictures names={names} className={level.pad} rounded={level.inner} />;
}

/** Des images gardées par Willy, en vignettes qu'un clic agrandit (résultat d'outil, message de l'utilisateur). */
export function Pictures({ names, className, rounded = "rounded-lg" }: { names: string[]; className: string; rounded?: string }) {
  const { loadImage } = useContext(Actions);
  if (!loadImage || names.length === 0) return null;
  return (
    <div className={`${className} flex flex-wrap items-start gap-2`}>
      {names.map((name) => (
        <ToolImage key={name} name={name} load={loadImage} rounded={rounded} />
      ))}
    </div>
  );
}
