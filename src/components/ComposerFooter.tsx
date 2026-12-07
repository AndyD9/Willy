import type { CSSProperties } from "react";
import type { ContextUsage, PermissionMode, Settings } from "../api";
import { MODES, formatTokens } from "../appHelpers";

/** Sous la zone de saisie : modèle, mode d'autorisation de la session, occupation du contexte. */
export function ComposerFooter(p: {
  settings: Settings;
  models: string[];
  mode: PermissionMode;
  usage: ContextUsage | null | undefined;
  onModel: (model: string) => void;
  onMode: (mode: PermissionMode) => void;
}) {
  const { settings, models, mode, usage } = p;
  return (
    <>
      <select
        title="Modèle"
        className="btn btn-sm bg-transparent font-mono max-w-48 truncate"
        value={settings.roles.main.model}
        onChange={(e) => p.onModel(e.target.value)}
      >
        {!models.includes(settings.roles.main.model) && <option value={settings.roles.main.model}>{settings.roles.main.model}</option>}
        {models.map((m) => (
          <option key={m}>{m}</option>
        ))}
      </select>
      <span className="relative inline-flex">
        <select
          title={`${MODES.find((m) => m.value === mode)?.hint} (pour cette session)`}
          aria-label="Mode d'autorisation de la session"
          className={`btn btn-sm bg-transparent ${
            mode === "full"
              ? "text-warn hover:text-warn border-warn/40"
              : mode === "yolo"
                ? "text-yolo hover:text-yolo border-yolo/50 bg-yolo/10 font-medium"
                : ""
          }`}
          value={mode}
          onChange={(e) => p.onMode(e.target.value as PermissionMode)}
        >
          {MODES.map((m) => (
            <option key={m.value} value={m.value}>
              {m.label}
            </option>
          ))}
        </select>
        {mode === "yolo" && <Sparkles />}
      </span>
      {usage && (
        <span
          className={`ml-auto text-xs font-mono ${usage.prompt_tokens / usage.context_window > 0.85 ? "text-warn" : "text-faint"}`}
          title="Tokens envoyés au modèle lors du dernier appel / taille du contexte"
        >
          {formatTokens(usage.prompt_tokens)} / {formatTokens(usage.context_window)}
        </span>
      )}
    </>
  );
}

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
