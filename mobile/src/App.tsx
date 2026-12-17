// L'écran affiché, et le retour à celui d'avant.
import { useEffect, useState, useSyncExternalStore } from "react";
import { Cross } from "../../src/components/icons";
import { Conversations } from "./Conversations";
import { Diff } from "./Diff";
import { Home } from "./Home";
import { New } from "./New";
import { Pair } from "./Pair";
import type { Phone } from "./state";
import { Talk } from "./Talk";

export type Screen = { at: "home" | "all" | "new" } | { at: "talk" | "diff"; id: string };

export function App({ phone }: { phone: Phone }) {
  useSyncExternalStore(phone.follow, phone.snapshot);
  const [trail, setTrail] = useState<Screen[]>([]);
  const screen: Screen = trail.at(-1) ?? { at: "home" };
  const go = (next: Screen) => setTrail([...trail, next]);
  const back = () => setTrail(trail.slice(0, -1));

  // La conversation ouverte est la seule dont le Mac envoie tout.
  const shown = "id" in screen ? screen.id : null;
  useEffect(() => void (phone.ready && phone.show(shown)), [phone, phone.ready, shown]);
  // Un Mac oublié emporte ses écrans.
  const alone = phone.status.state === "alone";
  useEffect(() => {
    if (alone) setTrail([]);
  }, [alone]);

  return (
    <div className="relative flex flex-col h-(--height) overflow-hidden bg-canvas text-fg">
      {!phone.ready ? null : alone ? (
        <Pair phone={phone} />
      ) : screen.at === "talk" ? (
        // Une conversation n'a ni le brouillon ni le défilement d'une autre.
        <Talk key={screen.id} phone={phone} id={screen.id} onBack={back} onDiff={() => go({ at: "diff", id: screen.id })} />
      ) : screen.at === "diff" ? (
        <Diff phone={phone} id={screen.id} onBack={back} />
      ) : screen.at === "new" ? (
        <New phone={phone} onClose={back} onLaunched={(id) => setTrail([{ at: "talk", id }])} />
      ) : screen.at === "all" ? (
        <Conversations phone={phone} onBack={back} onOpen={(id) => go({ at: "talk", id })} />
      ) : (
        <Home phone={phone} go={go} />
      )}
      {phone.notice && <Notice text={phone.notice} onClose={() => phone.say(null)} />}
    </div>
  );
}

/** Un mot en haut de l'écran : en bas, il couvrirait ce qu'on est en train de faire. */
function Notice({ text, onClose }: { text: string; onClose: () => void }) {
  useEffect(() => {
    const id = setTimeout(onClose, 8000);
    return () => clearTimeout(id);
    // Le compte repart quand le mot change, pas à chaque rendu.
  }, [text]);
  return (
    <div className="absolute inset-x-2 top-0 z-20 pt-safe pointer-events-none">
      <div role="alert" className="flex items-center gap-2 rounded-2xl bg-fg p-2 pl-4 text-sm text-bg shadow-xl pointer-events-auto">
        <span className="flex-1 wrap-anywhere">{text}</span>
        <button className="square" aria-label="Fermer" onClick={onClose}>
          <Cross className="size-5" />
        </button>
      </div>
    </div>
  );
}
