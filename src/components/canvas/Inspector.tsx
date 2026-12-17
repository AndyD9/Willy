// Panneau de droite du canevas, à la manière de Figma : la place du cadre choisi, et pendant une
// retouche, ses calques (l'arbre de sa page) et les propriétés de l'élément choisi.
import { useRef, useState, type ReactNode } from "react";
import type { CanvasFrame } from "../../api";
import { SelectBox } from "../SelectBox";
import { SECTIONS, shown, toHex, type Field, type LayerNode, type Picked } from "./retouch";
import type { Box } from "./geometry";

interface Props {
  frame: CanvasFrame;
  box: Box;
  onPlace: (box: Box) => void;
  retouching: boolean;
  onRetouch: (on: boolean) => void;
  layers: LayerNode[];
  /** La page a ses propres scripts : l'enregistrer figerait ce qu'ils ont construit. */
  scripted: boolean;
  picked: Picked | null;
  onPick: (path: string) => void;
  /** `key` : propriété JavaScript (fontSize) ; `typed` : ce que l'utilisateur a saisi. */
  onStyle: (key: string, typed: string) => void;
  onText: (text: string) => void;
  canUndo: boolean;
  onUndo: () => void;
}

/**
 * Champ qui n'applique sa valeur qu'à Entrée ou en quittant le champ, une seule fois : Entrée puis
 * un clic ailleurs, avant que la page ait renvoyé la nouvelle valeur, ne la rejoue pas.
 */
function Input({ value, onCommit, label, mono = true }: { value: string; onCommit: (v: string) => void; label: string; mono?: boolean }) {
  const [draft, setDraft] = useState(value);
  const [seen, setSeen] = useState(value);
  /** Dernière valeur appliquée ; une ref, car Entrée et la sortie du champ arrivent avant un rendu. */
  const sent = useRef(value);
  if (value !== seen) {
    setSeen(value);
    setDraft(value);
    sent.current = value;
  }
  const commit = () => {
    if (draft === sent.current) return;
    sent.current = draft;
    onCommit(draft);
  };
  return (
    <input
      aria-label={label}
      className={`field min-w-0 px-2 ${mono ? "font-mono" : ""}`}
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") commit();
        if (e.key === "Escape") setDraft(sent.current);
      }}
    />
  );
}

function FieldRow({ field, value, onStyle }: { field: Field; value: string; onStyle: (key: string, typed: string) => void }) {
  const control =
    field.kind === "select" ? (
      <SelectBox compact aria-label={field.label} box="min-w-0" className="field" value={value} onChange={(e) => onStyle(field.key, e.target.value)}>
        {!field.options!.includes(value) && <option>{value}</option>}
        {field.options!.map((o) => (
          <option key={o}>{o}</option>
        ))}
      </SelectBox>
    ) : field.kind === "color" ? (
      <span className="flex items-center gap-1 min-w-0">
        <input
          type="color"
          aria-label={`${field.label} (nuancier)`}
          className="size-8 shrink-0 rounded-sm bg-transparent border border-line"
          value={toHex(value) ?? "#ffffff"}
          onChange={(e) => onStyle(field.key, e.target.value)}
        />
        <Input label={field.label} value={toHex(value) ?? "transparent"} onCommit={(v) => onStyle(field.key, v)} />
      </span>
    ) : (
      <Input label={field.label} value={shown(value)} onCommit={(v) => onStyle(field.key, v)} />
    );
  return (
    <label className="grid grid-cols-[4.5rem_1fr] items-center gap-2">
      <span className="text-faint truncate">{field.label}</span>
      {control}
    </label>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="px-3 py-3 rule-b flex flex-col gap-2">
      <h3 className="label">{title}</h3>
      {children}
    </section>
  );
}

export function Inspector(p: Props) {
  const { frame, box, picked } = p;
  const flex = picked && /flex|grid/.test(picked.styles.display);
  return (
    <aside className="max-h-1/2 rule-t @xl:w-72 @xl:max-h-none @xl:rule-l shrink-0 bg-panel overflow-y-auto text-xs select-text" onPointerDown={(e) => e.stopPropagation()}>
      <Section title="Cadre">
        <div className="text-fg font-medium truncate" title={`${frame.id}.html`}>
          {frame.title || frame.id}
        </div>
        <div className="grid grid-cols-2 gap-2">
          {(["x", "y", "width", "height"] as const).map((k) => (
            <label key={k} className="grid grid-cols-[1rem_1fr] items-center gap-1">
              <span className="text-faint">{{ x: "X", y: "Y", width: "L", height: "H" }[k]}</span>
              <Input
                label={k}
                value={String(box[k])}
                onCommit={(v) => {
                  const n = Math.round(Number(v));
                  if (Number.isFinite(n)) p.onPlace({ ...box, [k]: n });
                }}
              />
            </label>
          ))}
        </div>
        <div className="flex items-center gap-2">
          <button className={`btn btn-sm ${p.retouching ? "" : "btn-ghost"}`} onClick={() => p.onRetouch(!p.retouching)}>
            {p.retouching ? "Terminer la retouche" : "Retoucher"}
          </button>
          {p.retouching && (
            <button className="btn btn-sm btn-ghost" disabled={!p.canUndo} title="Annuler (⌘Z)" onClick={p.onUndo}>
              Annuler
            </button>
          )}
        </div>
        {!p.retouching && <p className="text-faint">Ou double-clic sur le cadre. Clique un élément de la page pour le modifier.</p>}
      </Section>

      {p.retouching && p.scripted && (
        <Section title="Retouche impossible">
          <p className="text-muted">
            Cette maquette a ses propres scripts : l'enregistrer après retouche figerait ce qu'ils construisent. Demande
            plutôt les changements à Willy.
          </p>
        </Section>
      )}

      {p.retouching && !p.scripted && (
        <>
          <Section title="Calques">
            <ul className="flex flex-col max-h-60 overflow-y-auto -mx-1">
              {p.layers.map((n) => (
                <li key={n.path}>
                  <button
                    className={`w-full flex items-center gap-1 h-6 px-1 rounded-sm text-left truncate hover:bg-hover ${picked?.path === n.path ? "bg-hover text-fg" : "text-muted"}`}
                    style={{ paddingLeft: `${0.25 + n.depth * 0.75}rem` }}
                    onClick={() => p.onPick(n.path)}
                  >
                    <span className="font-mono text-faint">{n.tag}</span>
                    {n.label && <span className="font-mono">{n.label}</span>}
                    {n.text && <span className="truncate">{n.text}</span>}
                  </button>
                </li>
              ))}
            </ul>
          </Section>
          {picked ? (
            <>
              <Section title="Élément">
                <div className="font-mono text-fg truncate">
                  {picked.tag}
                  {picked.label}
                </div>
                {picked.text != null && (
                  <label className="flex flex-col gap-1">
                    <span className="text-faint">Texte</span>
                    <textarea
                      key={picked.path}
                      aria-label="Texte"
                      className="field h-auto min-h-16 px-2 py-1"
                      defaultValue={picked.text}
                      onBlur={(e) => e.target.value !== picked.text && p.onText(e.target.value)}
                    />
                  </label>
                )}
              </Section>
              {SECTIONS.map((s) => (
                <Section key={s.title} title={s.title}>
                  {s.fields
                    .filter((f) => !f.flexOnly || flex)
                    .map((f) => (
                      <FieldRow key={f.key} field={f} value={picked.styles[f.key] ?? ""} onStyle={p.onStyle} />
                    ))}
                </Section>
              ))}
            </>
          ) : (
            <Section title="Propriétés">
              <p className="text-faint">Clique un élément dans la page, ou un calque.</p>
            </Section>
          )}
        </>
      )}
    </aside>
  );
}
