import type { Server } from "../../api";
import { Select } from "./fields";
import { choiceValue, type Probe } from "./logic";

/** Les modèles de tous les serveurs, rangés par serveur quand il y en a plusieurs. */
export function ModelSelect({ label, servers, probes, value, model, empty, onChange }: {
  label: string;
  servers: Server[];
  probes: Record<string, Probe>;
  /** Voir `choiceValue` ; "" : aucun modèle choisi. */
  value: string;
  /** Le nom du modèle choisi. */
  model: string;
  /** Ce que veut dire ne rien choisir ; null : il faut choisir. */
  empty: string | null;
  onChange: (value: string) => void;
}) {
  const groups = servers.map((server) => ({
    server,
    options: (probes[server.id]?.models ?? []).map((m) => ({ model: m, value: choiceValue(server.id, m) })),
  }));
  const listed = groups.some((g) => g.options.some((o) => o.value === value));
  const options = (g: (typeof groups)[number]) =>
    g.options.map((o) => (
      <option key={o.value} value={o.value}>
        {o.model}
      </option>
    ));
  return (
    <Select label={label} width="lg" value={value} onChange={onChange}>
      {empty !== null ? <option value="">{empty}</option> : !value && <option value="">À choisir</option>}
      {/* Serveur éteint, ou modèle qu'il n'annonce plus : le choix reste affiché. */}
      {value && !listed && <option value={value}>{model}</option>}
      {groups.length === 1
        ? options(groups[0])
        : groups.map((g) => (
            <optgroup key={g.server.id} label={g.server.name}>
              {options(g)}
            </optgroup>
          ))}
    </Select>
  );
}
