import { useState } from "react";
import type { Role, RoleName, Server } from "../../api";
import { Chevron } from "../icons";
import { SectionTitle, field, label } from "./fields";
import { ROLES } from "./logic";

/** « Modèle par rôle » : serveur, modèle et options de chaque rôle, puis les alertes. */
export function RolesSection({
  roles,
  servers,
  mainId,
  modelsFor,
  warnings,
  onChange,
}: {
  roles: Record<RoleName, Role>;
  servers: Server[];
  mainId: string;
  /** Modèles proposés par le serveur du rôle. */
  modelsFor: (r: RoleName) => string[];
  warnings: string[];
  onChange: (name: RoleName, patch: Partial<Role>) => void;
}) {
  return (
    <section className="space-y-4">
      <SectionTitle>Modèle par rôle</SectionTitle>
      {ROLES.map((r) => (
        <RoleRow
          key={r.name}
          role={r}
          value={roles[r.name]}
          servers={servers}
          mainId={mainId}
          models={modelsFor(r.name)}
          onChange={(patch) => onChange(r.name, patch)}
        />
      ))}
      {warnings.map((w) => (
        <p key={w} className="text-xs text-warn leading-5">
          {w}
        </p>
      ))}
    </section>
  );
}

function RoleRow({
  role,
  value,
  servers,
  mainId,
  models,
  onChange,
}: {
  role: (typeof ROLES)[number];
  value: Role;
  servers: Server[];
  mainId: string;
  models: string[];
  onChange: (patch: Partial<Role>) => void;
}) {
  const [open, setOpen] = useState(false);
  const isMain = role.name === "main";
  const serverValue = isMain ? value.server || mainId : value.server;
  const advanced = value.thinking !== "" || value.temperature != null || value.max_tokens != null || value.images !== "";
  // Seuls les agents reçoivent les images des outils ; résumés et titres n'en lisent que la mention.
  const agent = isMain || role.name === "subagent";
  return (
    <div className="space-y-2">
      <div className="flex items-baseline gap-2">
        <span className="text-xs text-fg">{role.label}</span>
        <span className="text-xs text-faint truncate">{role.hint}</span>
      </div>
      <div className="grid grid-cols-[11rem_1fr_auto] gap-2">
        <select className={field} value={serverValue} onChange={(e) => onChange({ server: e.target.value })}>
          {!isMain && <option value="">Serveur principal</option>}
          {servers.map((x) => (
            <option key={x.id} value={x.id}>
              {x.name}
            </option>
          ))}
        </select>
        {role.name === "embed" ? (
          <>
            <input
              className={field}
              list="embed-models"
              placeholder="Désactivé, ex. qwen3-embedding"
              value={value.model}
              onChange={(e) => onChange({ model: e.target.value })}
            />
            <datalist id="embed-models">
              {models.map((m) => (
                <option key={m} value={m} />
              ))}
            </datalist>
          </>
        ) : (
          <select className={field} value={value.model} onChange={(e) => onChange({ model: e.target.value })}>
            {role.empty !== null && <option value="">{role.empty}</option>}
            {value.model && !models.includes(value.model) && <option value={value.model}>{value.model}</option>}
            {models.map((m) => (
              <option key={m}>{m}</option>
            ))}
          </select>
        )}
        {role.name !== "embed" ? (
          <button
            className={`btn gap-1 ${advanced ? "text-link" : ""}`}
            title="Réflexion, température, longueur maximale, images"
            onClick={() => setOpen(!open)}
          >
            Options <Chevron open={open} />
          </button>
        ) : (
          <span />
        )}
      </div>
      {open && role.name !== "embed" && (
        <div className={`grid items-end gap-2 ${agent ? "grid-cols-4" : "grid-cols-3"}`}>
          <div>
            <label className={label}>Réflexion</label>
            <select
              className={field}
              value={value.thinking}
              onChange={(e) => onChange({ thinking: e.target.value as Role["thinking"] })}
            >
              <option value="">{role.name === "summary" || role.name === "title" ? "Par défaut (non)" : "Par défaut"}</option>
              <option value="on">Oui</option>
              <option value="off">Non</option>
            </select>
          </div>
          <div>
            <label className={label}>Température</label>
            <input
              className={field}
              type="number"
              step={0.1}
              min={0}
              max={2}
              placeholder={role.name === "summary" || role.name === "title" ? "0.2" : "du serveur"}
              value={value.temperature ?? ""}
              onChange={(e) => onChange({ temperature: e.target.value === "" ? null : Number(e.target.value) })}
            />
          </div>
          <div>
            <label className={label}>Tokens max. par réponse</label>
            <input
              className={field}
              type="number"
              min={16}
              step={256}
              placeholder={role.name === "summary" ? "2000" : role.name === "title" ? "40" : "32768"}
              value={value.max_tokens ?? ""}
              onChange={(e) => onChange({ max_tokens: e.target.value === "" ? null : Number(e.target.value) })}
            />
          </div>
          {agent && (
            <div>
              <label className={label}>Images des outils</label>
              <select
                className={field}
                value={value.images}
                onChange={(e) => onChange({ images: e.target.value as Role["images"] })}
              >
                <option value="">{value.vision == null ? "Par défaut" : `Par défaut (${value.vision ? "oui" : "non"})`}</option>
                <option value="on">Oui</option>
                <option value="off">Non</option>
              </select>
            </div>
          )}
          <p className="col-span-full text-xs text-faint leading-5">
            La réflexion se coupe avec <span className="font-mono">enable_thinking</span> (llama.cpp avec{" "}
            <span className="font-mono">--jinja</span>, vLLM) ou <span className="font-mono">think</span> (Ollama), pour
            les modèles qui la gèrent (Qwen, DeepSeek…).
            {agent &&
              " Un modèle qui lit les images reçoit celles des outils (captures, fichiers image ouverts) ; par défaut, Willy suit ce que le serveur annonce."}
          </p>
        </div>
      )}
    </div>
  );
}
