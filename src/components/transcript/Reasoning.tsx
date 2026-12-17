// La réflexion du modèle : une ligne « Réflexion » quand elle est seule ou dans le détail des actions ;
// celle d'une réponse s'ouvre par une icône sous elle, au survol.
import { useState, type KeyboardEvent } from "react";
import { Chevron } from "../icons";

export function ReasoningText({ text }: { text: string }) {
  return <div className="ml-2 pl-3 rule-l text-xs text-faint whitespace-pre-wrap selectable">{text}</div>;
}

/** Ligne dépliable : la réflexion en cours, ou une réflexion que rien ne suit. */
export function ReasoningLine({ text, streaming }: { text: string; streaming: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="text-xs text-faint space-y-1">
      <button className="flex items-center gap-1 h-6 hover:text-muted" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Chevron open={open} />
        {streaming ? "Réflexion…" : "Réflexion"}
      </button>
      {open && <ReasoningText text={text} />}
    </div>
  );
}

/** Propriétés d'un en-tête cliquable qui contient lui-même des boutons (un `button` ne peut pas en contenir). */
export function pressable(onPress: () => void) {
  return {
    role: "button",
    tabIndex: 0,
    onClick: onPress,
    onKeyDown: (e: KeyboardEvent) => {
      if (e.target === e.currentTarget && (e.key === "Enter" || e.key === " ")) {
        e.preventDefault();
        onPress();
      }
    },
  };
}

