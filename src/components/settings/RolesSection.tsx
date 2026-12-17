import { Fragment, useState } from "react";
import type { Role, RoleName, Settings } from "../../api";
import { Sliders } from "../icons";
import { Choice, CommitInput, Group, Note, Row } from "./fields";
import { ROLES, fromChoice, modelWarnings, numberIn, roleChoice, type Probe } from "./logic";
import { ModelSelect } from "./ModelSelect";

type Info = (typeof ROLES)[number];

/** « Qui fait quoi » : le modèle de chaque rôle, ses options derrière une icône, puis les alertes. */
export function RolesSection({
  settings: s,
  probes,
  onChange,
}: {
  settings: Settings;
  probes: Record<string, Probe>;
  onChange: (name: RoleName, patch: Partial<Role>) => void;
}) {
  /** Rôle dont les options sont ouvertes. */
  const [open, setOpen] = useState<RoleName | null>(null);
  return (
    <Group title="Qui fait quoi">
      {ROLES.map((r) => {
        const value = s.roles[r.name];
        const tuned = value.thinking !== "" || value.temperature != null || value.max_tokens != null || value.images !== "";
        const talks = value.tools === false && (r.name === "main" || r.name === "subagent");
        return (
          <Fragment key={r.name}>
            <Row label={r.label} desc={talks ? <span className="text-warn">Ce modèle ne sait pas se servir d'outils : il discute seulement.</span> : r.hint}>
              <ModelSelect
                label={`Modèle : ${r.label}`}
                servers={s.servers}
                probes={probes}
                value={roleChoice(s, r.name)}
                model={value.model}
                empty={r.empty}
                onChange={(choice) => onChange(r.name, fromChoice(choice))}
              />
              {r.name === "embed" ? (
                // Pas d'options : la place du bouton reste, pour que les menus s'alignent.
                <span className="w-10" />
              ) : (
                <button
                  className={`btn-icon size-10 rounded-md ${open === r.name ? "bg-fg/7 text-fg" : tuned ? "text-fg" : ""}`}
                  aria-expanded={open === r.name}
                  aria-label={`Options : ${r.label}${tuned ? " (modifiées)" : ""}`}
                  title="Réflexion, température, longueur maximale, images"
                  onClick={() => setOpen(open === r.name ? null : r.name)}
                >
                  <Sliders />
                </button>
              )}
            </Row>
            {open === r.name && (
              <div className="rules bg-panel">
                <RoleOptions role={r} value={value} onChange={(patch) => onChange(r.name, patch)} />
              </div>
            )}
          </Fragment>
        );
      })}
      {modelWarnings(s, probes).map((w) => (
        <Note key={w} tone="warn">
          {w}
        </Note>
      ))}
    </Group>
  );
}

const onOff = (byDefault: string) => [
  { value: "" as const, label: byDefault },
  { value: "on" as const, label: "Oui" },
  { value: "off" as const, label: "Non" },
];

/** Réflexion, température, longueur, images : ce que Willy demande au serveur pour ce rôle. */
function RoleOptions({ role, value, onChange }: { role: Info; value: Role; onChange: (patch: Partial<Role>) => void }) {
  // Résumés et titres : réflexion coupée et température basse par défaut.
  const helper = role.name === "summary" || role.name === "title";
  // Seuls les agents reçoivent les images des outils ; résumés et titres n'en lisent que la mention.
  const agent = role.name === "main" || role.name === "subagent";
  const optional = (parse: (text: string) => number | undefined) => (text: string) => (text.trim() ? parse(text) : null);
  return (
    <>
      <Row
        label="Réflexion"
        desc="Pour les modèles qui la gèrent."
        more={
          <>
            Elle se coupe avec <span className="font-mono">enable_thinking</span> (llama.cpp avec <span className="font-mono">--jinja</span>, vLLM) ou{" "}
            <span className="font-mono">think</span> (Ollama), pour Qwen, DeepSeek…
          </>
        }
      >
        <Choice label={`Réflexion : ${role.label}`} options={onOff(helper ? "Défaut (non)" : "Défaut")} value={value.thinking} onChange={(thinking) => onChange({ thinking })} />
      </Row>
      <Row label="Température" desc="Vide : celle par défaut.">
        <CommitInput
          aria-label={`Température : ${role.label}`}
          inputMode="decimal"
          width="sm"
          placeholder={helper ? "0,2" : "Du serveur"}
          value={value.temperature?.toLocaleString("fr-FR") ?? ""}
          parse={optional(numberIn(0, 2))}
          onCommit={(temperature) => onChange({ temperature })}
        />
      </Row>
      <Row label="Longueur maximale" desc="En tokens par réponse. Vide : celle par défaut.">
        <CommitInput
          aria-label={`Longueur maximale : ${role.label}`}
          inputMode="numeric"
          width="sm"
          placeholder={{ summary: "2000", title: "40" }[role.name as string] ?? "32768"}
          value={String(value.max_tokens ?? "")}
          parse={optional(numberIn(16, 1_000_000))}
          onCommit={(n) => onChange({ max_tokens: n && Math.round(n) })}
        />
      </Row>
      {agent && (
        <Row
          label="Images des outils"
          desc="Captures et fichiers image ouverts."
          more="Un modèle qui lit les images reçoit celles des outils. Par défaut, Willy suit ce que le serveur annonce."
        >
          <Choice
            label={`Images des outils : ${role.label}`}
            options={onOff(value.vision == null ? "Défaut" : `Défaut (${value.vision ? "oui" : "non"})`)}
            value={value.images}
            onChange={(images) => onChange({ images })}
          />
        </Row>
      )}
    </>
  );
}
