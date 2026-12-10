// La réflexion du modèle : une ligne « Réflexion » tant qu'elle est seule, sinon un petit bouton
// sur la réponse ou l'outil qui la suit, pour ne pas lui donner une ligne à elle.
import { useState, type KeyboardEvent } from "react";
import { Chevron, Spark } from "../icons";

export function ReasoningText({ text }: { text: string }) {
  return <div className="ml-2 pl-3 border-l border-line text-xs text-faint whitespace-pre-wrap selectable">{text}</div>;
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

/** Petit bouton qui montre ou cache la réflexion rattachée à une réponse ou à un outil. */
export function ReasoningToggle({ open, onToggle }: { open: boolean; onToggle: () => void }) {
  return (
    <button
      className={`btn-icon btn-icon-sm ${open ? "text-fg" : "text-faint"}`}
      title={open ? "Cacher la réflexion" : "Voir la réflexion"}
      aria-label="Réflexion"
      aria-expanded={open}
      onClick={(e) => {
        e.stopPropagation();
        onToggle();
      }}
    >
      <Spark />
    </button>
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

