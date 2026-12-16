import { useState } from "react";
import type { Server } from "../../api";
import { hostOf } from "../../appHelpers";
import { Spinner } from "../icons";
import { Buttons, Choice, CommitInput, Group, Input, Note, Row, Stepper, Value } from "./fields";
import { SOFTWARE, detectedContext, numberIn, softwareOf, type Probe } from "./logic";

/** « Serveurs » : une ligne par serveur, qui s'ouvre pour le modifier, et l'ajout d'un serveur. */
export function ServersSection({
  servers,
  probes,
  onTest,
  onSave,
  onRemove,
  onNew,
}: {
  servers: Server[];
  probes: Record<string, Probe>;
  /** Interroge un serveur tel qu'il est saisi, sans rien enregistrer. */
  onTest: (server: Server) => Promise<Probe>;
  /** Enregistre un serveur (nouveau ou modifié), avec le résultat de son test. */
  onSave: (server: Server, probe: Probe) => void;
  onRemove: (server: Server) => void;
  /** Un serveur vide, à remplir. */
  onNew: () => Server;
}) {
  /** Serveur ouvert, tel qu'il était à l'ouverture. */
  const [edited, setEdited] = useState<Server | null>(null);
  const isNew = !!edited && !servers.some((s) => s.id === edited.id);
  const form = edited && (
    <ServerForm
      key={edited.id}
      initial={edited}
      onTest={onTest}
      onSave={(server, probe) => {
        onSave(server, probe);
        setEdited(null);
      }}
      onCancel={isNew ? () => setEdited(null) : undefined}
      onRemove={!isNew && servers.length > 1 ? () => onRemove(edited) : undefined}
    />
  );
  return (
    <Group
      title="Serveurs"
      actions={
        <button className="btn" disabled={isNew} onClick={() => setEdited(onNew())}>
          Ajouter un serveur
        </button>
      }
    >
      {servers.map((s) => {
        const open = edited?.id === s.id;
        const probe = probes[s.id];
        const ok = !!probe && !probe.loading && !probe.error;
        return (
          <Row
            key={s.id}
            label={s.name}
            dot={{ color: ok ? "bg-ok" : probe?.error ? "bg-bad" : "bg-faint" }}
            desc={[
              hostOf(s.base_url),
              ok && `${probe.models.length} modèle${probe.models.length > 1 ? "s" : ""}`,
              `contexte ${s.context_window.toLocaleString("fr-FR")}`,
              `${s.slots} slot${s.slots > 1 ? "s" : ""}`,
            ]
              .filter(Boolean)
              .join(" · ")}
            below={
              <>
                {probe?.error && !open && <Note tone="bad">{probe.error}</Note>}
                {open && <div className="rules rule-t">{form}</div>}
              </>
            }
          >
            {probe?.loading ? <Spinner className="mx-2 text-muted" /> : probe && <Value tone={ok ? "ok" : "bad"}>{ok ? "Connecté" : "Injoignable"}</Value>}
            <button className="btn" aria-expanded={open} onClick={() => setEdited(open ? null : s)}>
              {open ? "Fermer" : "Modifier"}
            </button>
          </Row>
        );
      })}
      {isNew && <div className="rules">{form}</div>}
    </Group>
  );
}

/** Les lignes d'un serveur ouvert. Rien n'est enregistré avant « Tester et enregistrer ». */
function ServerForm({
  initial,
  onTest,
  onSave,
  onCancel,
  onRemove,
}: {
  initial: Server;
  onTest: (server: Server) => Promise<Probe>;
  onSave: (server: Server, probe: Probe) => void;
  onCancel?: () => void;
  onRemove?: () => void;
}) {
  const [draft, setDraft] = useState(initial);
  const [software, setSoftware] = useState(softwareOf(initial));
  const [probe, setProbe] = useState<Probe | null>(null);
  const [testing, setTesting] = useState(false);
  const set = (patch: Partial<Server>) => {
    setDraft((d) => ({ ...d, ...patch }));
    setProbe(null);
  };

  async function test() {
    setTesting(true);
    const result = await onTest(draft);
    setTesting(false);
    setProbe(result);
    if (result.error) return;
    onSave(
      {
        ...draft,
        context_window: result.info ? detectedContext(result.info, draft.context_window) : draft.context_window,
        slots: result.info?.slots ?? draft.slots,
      },
      result,
    );
  }

  return (
    <>
      <Row label="Nom">
        <Input aria-label="Nom du serveur" value={draft.name} onChange={(e) => set({ name: e.target.value })} />
      </Row>
      <Row label="Logiciel">
        <Choice
          label="Logiciel du serveur"
          options={SOFTWARE.map((x) => ({ value: x.label, label: x.label }))}
          value={software}
          onChange={(name) => {
            const picked = SOFTWARE.find((x) => x.label === name)!;
            setSoftware(name);
            set({ provider: picked.provider, base_url: picked.url || draft.base_url });
          }}
        />
      </Row>
      <Row label="Adresse" desc={draft.provider === "openai" ? "Une API compatible OpenAI." : undefined}>
        <Input aria-label="Adresse du serveur" value={draft.base_url} onChange={(e) => set({ base_url: e.target.value.trim() })} />
      </Row>
      {draft.provider === "openai" && (
        <Row label="Clé d'API" desc="Facultative.">
          <Input aria-label="Clé d'API" type="password" placeholder="Aucune" value={draft.api_key} onChange={(e) => set({ api_key: e.target.value })} />
        </Row>
      )}
      <Row
        label="Contexte"
        desc="En tokens. Relu sur le serveur s'il l'annonce."
        more={
          draft.provider === "ollama" && (
            <>Willy demande cette taille à Ollama au chargement du modèle : plus elle est grande, plus il faut de mémoire.</>
          )
        }
      >
        <CommitInput
          aria-label="Contexte en tokens"
          inputMode="numeric"
          width="sm"
          value={String(draft.context_window)}
          parse={numberIn(2048, 10_000_000)}
          onCommit={(n) => set({ context_window: Math.round(n) })}
        />
      </Row>
      <Row
        label="Slots"
        desc="Requêtes servies en même temps. Relus aussi."
        more={
          draft.provider === "ollama" && (
            <>
              Règle aussi <span className="font-mono">OLLAMA_NUM_PARALLEL</span> du côté d'Ollama.
            </>
          )
        }
      >
        <Stepper label="Slots" value={draft.slots} min={1} max={16} onChange={(slots) => set({ slots })} />
      </Row>
      <div>
        {probe?.error && <Note tone="bad">{probe.error}</Note>}
        <Buttons busy={testing}>
          {onRemove && (
            <button className="btn btn-danger" onClick={onRemove}>
              Retirer…
            </button>
          )}
          {onCancel && (
            <button className="btn" onClick={onCancel}>
              Annuler
            </button>
          )}
          {probe?.error && (
            <button className="btn" onClick={() => onSave(draft, probe)}>
              Enregistrer quand même
            </button>
          )}
          <button className="btn btn-primary" disabled={testing || !draft.base_url || !draft.name.trim()} onClick={test}>
            Tester et enregistrer
          </button>
        </Buttons>
      </div>
    </>
  );
}
