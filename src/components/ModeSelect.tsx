import type { CSSProperties } from "react";
import type { PermissionMode } from "../api";
import { MODES } from "../appHelpers";
import { SelectBox } from "./SelectBox";

/** Étoile à quatre branches. */
function Star({ className, style }: { className: string; style?: CSSProperties }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" className={`absolute sparkle ${className}`} style={style}>
      <path d="M12 0 L14.2 9.8 L24 12 L14.2 14.2 L12 24 L9.8 14.2 L0 12 L9.8 9.8 Z" fill="currentColor" />
    </svg>
  );
}

/** Étincelles autour du sélecteur en mode Yolo. */
function Sparkles() {
  return (
    <span className="pointer-events-none absolute inset-0">
      <Star className="size-4 -top-2 -right-2 text-yolo" />
      <Star className="size-3 -bottom-2 left-3 text-yolo-2" style={{ animationDelay: "0.6s" }} />
      <Star className="size-3 -top-1 -left-2 text-yolo-2" style={{ animationDelay: "1.2s" }} />
    </span>
  );
}

/**
 * Mode d'autorisation : sous la saisie d'une session, et dans le lanceur de l'accueil pour la
 * session qui va partir. Tout autoriser et Yolo se voient à leur couleur.
 */
export function ModeSelect({ mode, onMode, label = "Mode d'autorisation de la session" }: { mode: PermissionMode; onMode: (mode: PermissionMode) => void; label?: string }) {
  return (
    <span className="relative flex">
      <SelectBox
        title={`${MODES.find((m) => m.value === mode)?.hint} (pour cette session)`}
        aria-label={label}
        className={`h-10 rounded-md text-xs font-medium ${
          mode === "full" ? "bg-warn/10 text-warn" : mode === "yolo" ? "bg-yolo/10 text-yolo" : "bg-raised text-muted hover:text-fg"
        }`}
        value={mode}
        onChange={(e) => onMode(e.target.value as PermissionMode)}
      >
        {MODES.map((m) => (
          <option key={m.value} value={m.value}>
            {m.label}
          </option>
        ))}
      </SelectBox>
      {mode === "yolo" && <Sparkles />}
    </span>
  );
}
