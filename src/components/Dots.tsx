const TONES = { text: "bg-fg", working: "bg-ok", waiting: "bg-accent-edge" };

interface Props {
  size?: "small" | "normal";
  /** `working` : une session travaille (vert) ; `waiting` : elle attend l'utilisateur (jaune). */
  tone?: keyof typeof TONES;
  /** Ce que disent les points, quand aucun texte voisin ne le fait. */
  label?: string;
}

/** Trois points qui clignotent l'un après l'autre. */
export function Dots({ size = "normal", tone = "text", label }: Props) {
  return (
    <span className="inline-flex items-center gap-1 shrink-0" title={label} {...(label ? { role: "img", "aria-label": label } : { "aria-hidden": true })}>
      {[0, 1, 2].map((i) => (
        <span key={i} className={`mark dot-pulse ${TONES[tone]} ${size === "small" ? "size-1" : ""}`} style={{ animationDelay: `${i * 0.18}s` }} />
      ))}
    </span>
  );
}
