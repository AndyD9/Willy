// Briques des réglages : un groupe (titre, actions, carte), des lignes de 56px (libellé et une phrase
// à gauche, contrôle de 40px à droite, à 8px des bords de la carte), et les contrôles eux-mêmes.
import { useEffect, useId, useRef, useState, type InputHTMLAttributes, type KeyboardEvent, type ReactNode, type TextareaHTMLAttributes } from "react";
import { Chevron, Info, Spinner } from "../icons";
import { SelectBox } from "../SelectBox";

/** Un groupe de réglages : titre et actions au-dessus, lignes dans une carte. */
export function Group({ title, actions, children }: { title: string; actions?: ReactNode; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2 min-h-10 pl-4">
        <h2 className="flex-1 text-sm leading-6 font-semibold">{title}</h2>
        {actions}
      </div>
      <div className="card rules overflow-hidden">{children}</div>
    </section>
  );
}

/** Une ligne : libellé et phrase courte à gauche, contrôles à droite, détails en dessous. */
export function Row({
  label,
  desc,
  more,
  dot,
  mono,
  below,
  children,
}: {
  label?: ReactNode;
  desc?: ReactNode;
  /** Explication longue, derrière un ⓘ. */
  more?: ReactNode;
  /** Pastille d'état : une classe bg-*, et ce qu'elle veut dire. */
  dot?: { color: string; title?: string };
  /** Libellé en chasse fixe (commande, domaine). */
  mono?: boolean;
  /** Sous la ligne, dans toute la largeur de la carte. */
  below?: ReactNode;
  children?: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <div>
      <div className="flex flex-wrap items-center gap-2 min-h-14 py-2 pr-2 pl-4">
        {dot && <span className={`mark mr-2 ${dot.color}`} title={dot.title} />}
        <div className="flex-[1_1_12rem] min-w-0">
          {label && (
            <div className="flex items-center gap-1">
              <span className={`min-w-0 truncate font-medium ${mono ? "font-mono text-xs leading-5" : "text-sm"}`}>{label}</span>
              {more && (
                <button
                  type="button"
                  className="inline-flex items-center justify-center size-6 -my-1 shrink-0 rounded-sm text-faint hover:text-fg"
                  aria-expanded={open}
                  aria-controls={id}
                  aria-label={typeof label === "string" ? `En savoir plus : ${label}` : "En savoir plus"}
                  onClick={() => setOpen(!open)}
                >
                  <Info />
                </button>
              )}
            </div>
          )}
          {desc && <div className="text-xs text-faint">{desc}</div>}
        </div>
        {children}
      </div>
      {more && open && (
        <div id={id} className="max-w-xl px-4 pb-4 text-xs leading-5 text-muted">
          {more}
        </div>
      )}
      {below}
    </div>
  );
}

/** Une phrase dans une carte : liste vide, alerte, erreur. */
export function Note({ tone = "faint", children }: { tone?: "faint" | "bad" | "warn"; children: ReactNode }) {
  const color = { faint: "text-faint", bad: "text-bad selectable", warn: "text-warn" }[tone];
  return (
    <p role={tone === "bad" ? "alert" : undefined} className={`px-4 py-3 text-xs leading-5 ${color}`}>
      {children}
    </p>
  );
}

/** Texte à la place d'un contrôle (état, valeur lue). */
export function Value({ tone = "faint", children }: { tone?: "faint" | "ok" | "bad"; children: ReactNode }) {
  return <span className={`px-2 text-xs ${{ faint: "text-faint", ok: "text-ok", bad: "text-bad" }[tone]}`}>{children}</span>;
}

/** Interrupteur : s'applique tout de suite. */
export function Toggle({ label, on, disabled, onChange }: { label: string; on: boolean; disabled?: boolean; onChange: (on: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!on)}
      className={`flex w-10 h-6 m-2 p-1 shrink-0 rounded-full transition-colors disabled:opacity-50 ${on ? "bg-fg justify-end" : "bg-faint"}`}
    >
      <span className="size-4 rounded-full bg-bg" />
    </button>
  );
}

/** Quelques options côte à côte, une seule choisie. */
export function Choice<T extends string>({
  label,
  options,
  value,
  disabled,
  onChange,
}: {
  label: string;
  options: { value: T; label: string }[];
  value: T;
  disabled?: boolean;
  onChange: (value: T) => void;
}) {
  /** Les flèches passent à l'option voisine, comme dans un groupe de boutons radio natif. */
  function onKeyDown(e: KeyboardEvent<HTMLDivElement>) {
    const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
    if (!by || disabled) return;
    e.preventDefault();
    const next = (options.findIndex((o) => o.value === value) + by + options.length) % options.length;
    onChange(options[next].value);
    (e.currentTarget.children[next] as HTMLElement).focus();
  }
  return (
    <div role="radiogroup" aria-label={label} className="seg" onKeyDown={onKeyDown}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          tabIndex={o.value === value ? 0 : -1}
          disabled={disabled}
          className="seg-item"
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

/** Un petit nombre, réglé d'un cran à la fois. */
export function Stepper({
  label,
  value,
  min,
  max,
  unit = "",
  disabled,
  onChange,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  unit?: string;
  disabled?: boolean;
  onChange: (value: number) => void;
}) {
  const step = (by: number, name: string, sign: string) => (
    <button
      type="button"
      className="size-8 rounded-sm text-muted hover:text-fg hover:bg-hover disabled:opacity-50"
      aria-label={`${label} : ${name}`}
      disabled={disabled || value + by < min || value + by > max}
      onClick={() => onChange(value + by)}
    >
      {sign}
    </button>
  );
  return (
    <div role="group" aria-label={label} className={`flex items-center p-1 rounded-menu bg-raised ${disabled ? "opacity-50" : ""}`}>
      {step(-1, "moins", "−")}
      <span className="min-w-12 text-center font-mono text-xs" aria-live="polite">
        {value}
        {unit}
      </span>
      {step(1, "plus", "+")}
    </div>
  );
}

/** Largeurs des champs d'une ligne : celles d'un même groupe s'alignent. */
const WIDTH = { sm: "w-44", md: "w-60", lg: "w-70", xl: "w-80" };
type Width = keyof typeof WIDTH;

/** Menu déroulant. */
export function Select({
  label,
  value,
  width = "md",
  disabled,
  onChange,
  children,
}: {
  label: string;
  value: string;
  width?: Width;
  disabled?: boolean;
  onChange: (value: string) => void;
  children: ReactNode;
}) {
  return (
    <SelectBox
      aria-label={label}
      value={value}
      disabled={disabled}
      onChange={(e) => onChange(e.target.value)}
      box={`max-w-full ${WIDTH[width]}`}
      className="h-10 rounded-md bg-raised text-sm hover:bg-hover disabled:opacity-50"
    >
      {children}
    </SelectBox>
  );
}

/** Champ de texte d'une ligne. */
export function Input({ width = "xl", className = "", ...props }: InputHTMLAttributes<HTMLInputElement> & { width?: Width }) {
  return (
    <input
      className={`max-w-full h-10 px-3 rounded-md bg-raised text-sm placeholder:text-faint disabled:opacity-50 ${WIDTH[width]} ${className}`}
      {...props}
    />
  );
}

/**
 * Saisie dont la valeur ne part qu'une fois finie (en quittant le champ), pas à chaque frappe. `parse`
 * rend la valeur à retenir, ou undefined si la saisie ne convient pas : l'ancienne revient.
 */
function useCommit<T>(value: string, parse: (text: string) => T | undefined, onCommit: (value: T) => void) {
  /** Saisie en cours ; null = la valeur enregistrée. */
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    if (draft !== null && draft !== value) {
      const next = parse(draft);
      if (next !== undefined) onCommit(next);
    }
    setDraft(null);
  };
  // Quitter la page au clavier (Échap) retire le champ sans qu'il perde d'abord le focus.
  const last = useRef(commit);
  last.current = commit;
  useEffect(() => () => last.current(), []);
  return { value: draft ?? value, onChange: (e: { target: { value: string } }) => setDraft(e.target.value), onBlur: commit };
}

/** Champ d'une ligne enregistré avec Entrée, ou en le quittant (voir `useCommit`). */
export function CommitInput<T>({
  value,
  parse,
  onCommit,
  ...props
}: Omit<InputHTMLAttributes<HTMLInputElement>, "value" | "onChange" | "width"> & {
  value: string;
  width?: Width;
  parse: (text: string) => T | undefined;
  onCommit: (value: T) => void;
}) {
  return (
    <Input
      {...props}
      {...useCommit(value, parse, onCommit)}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
      }}
    />
  );
}

/** Texte de plusieurs lignes, enregistré en le quittant (voir `useCommit`). */
export function CommitArea({ value, onCommit, ...props }: Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "value" | "onChange"> & { value: string; onCommit: (value: string) => void }) {
  return (
    <textarea
      {...props}
      {...useCommit(value, (text) => text.trim(), onCommit)}
      className="block w-full resize-y rounded-md bg-raised px-3 py-2 text-sm leading-6 selectable placeholder:text-faint"
    />
  );
}

/** Bouton qui ouvre les détails d'une ligne. */
export function Expand({ label, open, onClick }: { label: string; open: boolean; onClick: () => void }) {
  return (
    <button type="button" className="btn-icon size-10 rounded-md" aria-expanded={open} aria-label={label} title={label} onClick={onClick}>
      <Chevron open={open} />
    </button>
  );
}

/** Boutons d'un formulaire, en bas d'une carte. */
export function Buttons({ busy, children }: { busy?: boolean; children: ReactNode }) {
  return (
    <div className="flex flex-wrap items-center justify-end gap-2 p-2">
      {busy && <Spinner className="text-muted" />}
      {children}
    </div>
  );
}

/** Où ranger ce qu'on ajoute (skill, connecteur) : pour tous les projets, ou pour celui qui est ouvert. */
export function ScopeChoice({ global, onChange }: { global: boolean; onChange: (global: boolean) => void }) {
  return (
    <Choice
      label="Ajouter pour"
      options={[
        { value: "all", label: "Tous les projets" },
        { value: "one", label: "Ce projet" },
      ]}
      value={global ? "all" : "one"}
      onChange={(v) => onChange(v === "all")}
    />
  );
}

/** « global » ou « projet », tel que le backend le dit, en clair. */
export const scopeLabel = (scope: string) => (scope === "projet" ? "Ce projet" : "Tous les projets");
