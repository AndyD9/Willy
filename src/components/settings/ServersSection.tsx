import { openUrl } from "@tauri-apps/plugin-opener";
import { useState, type ReactNode } from "react";
import type { Server } from "../../api";
import { hostOf } from "../../appHelpers";
import { isHome } from "../../bots";
import { External, Spinner } from "../icons";
import { Buttons, CommitInput, Group, Input, Note, Row, Select, Stepper, Value } from "./fields";
import { SOFTWARE, detectedContext, keyWarning, numberIn, onlineOf, sameOrigin, softwareOf, withSoftware, type Probe, type Software } from "./logic";

const KINDS: { label: string; has: (x: Software) => boolean }[] = [
  { label: "Chez toi", has: (x) => !!x.url && !x.keys },
  { label: "En ligne, avec ta clé", has: (x) => !!x.keys },
  { label: "Toute API au format OpenAI", has: (x) => !x.url },
];

/** « Serveurs » : une ligne par serveur, qui s'ouvre pour le modifier, et l'ajout d'un serveur. */
export function ServersSection({
  servers,
  probes,
  onTest,
  onSave,
  onRemove,
  onNew,
  online,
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
  /** Ouvre tout de suite l'ajout d'un fournisseur en ligne. */
  online?: boolean;
}) {
  /** Serveur ouvert, tel qu'il était à l'ouverture. */
  const [edited, setEdited] = useState<Server | null>(() => (online ? withSoftware(onNew(), SOFTWARE.find((x) => x.keys)!.label) : null));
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
        const home = isHome(s);
        const warning = keyWarning(s, !!s.key || !!s.api_key);
        const state = !ok ? "Injoignable" : onlineOf(s) && warning ? "Clé manquante" : "Connecté";
        return (
          <Row
            key={s.id}
            label={s.name}
            dot={{ color: ok ? "bg-ok" : probe?.error ? "bg-bad" : "bg-faint" }}
            desc={[
              hostOf(s.base_url),
              ok && `${probe.models.length} modèle${probe.models.length > 1 ? "s" : ""}`,
              // En ligne, le contexte dépend du modèle : il se lit sur la fiche du bot.
              home ? `contexte ${s.context_window.toLocaleString("fr-FR")}` : s.key && "payé à l'usage",
              home && `${s.slots} slot${s.slots > 1 ? "s" : ""}`,
            ]
              .filter(Boolean)
              .join(" · ")}
            below={
              <>
                {probe?.error && !open && <Note tone="bad">{probe.error}</Note>}
                {warning && !open && <Note tone="warn">{warning}</Note>}
                {open && <div className="rules rule-t">{form}</div>}
              </>
            }
          >
            {probe?.loading ? <Spinner className="mx-2 text-muted" /> : probe && <Value tone={state === "Connecté" ? "ok" : ok ? "faint" : "bad"}>{state}</Value>}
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
  const online = onlineOf(draft);
  // Une clé enregistrée ne suit pas vers une autre adresse.
  const stored = !!draft.key && sameOrigin(draft.base_url, initial.base_url);
  const warning = keyWarning(draft, stored || !!draft.api_key?.trim());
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
      <Row label="Type" desc={online ? "En ligne : ce que lisent ses modèles sort de chez toi." : undefined}>
        <Select
          label="Type de serveur"
          width="xl"
          value={software}
          onChange={(name) => {
            setSoftware(name);
            set(withSoftware(draft, name));
          }}
        >
          {KINDS.map((kind) => (
            <optgroup key={kind.label} label={kind.label}>
              {SOFTWARE.filter(kind.has).map((x) => (
                <option key={x.label}>{x.label}</option>
              ))}
            </optgroup>
          ))}
        </Select>
      </Row>
      <Row label="Adresse" desc={draft.provider === "openai" ? "Une API compatible OpenAI." : undefined}>
        <Input aria-label="Adresse du serveur" value={draft.base_url} onChange={(e) => set({ base_url: e.target.value.trim() })} />
      </Row>
      {draft.provider === "openai" && (
        <Row
          label="Clé d'API"
          desc={
            <>
              {online ? `C'est ton compte ${online.label} qui paie, à l'usage.` : "Facultative."}
              {stored && !draft.api_key ? (
                <TextButton onClick={() => set({ key: "" })}>Oublier la clé</TextButton>
              ) : (
                online && (
                  <TextButton title={online.keys} onClick={() => openUrl(online.keys!).catch(() => {})}>
                    Créer une clé <External className="size-3" />
                  </TextButton>
                )
              )}
            </>
          }
          more="Willy la range dans le trousseau de ton ordinateur, ne la montre plus ensuite et ne l'envoie qu'à cette adresse."
          below={warning && <Note tone="warn">{warning}</Note>}
        >
          <Input
            aria-label="Clé d'API"
            type="password"
            autoComplete="off"
            placeholder={stored ? "Enregistrée dans le trousseau" : "Aucune"}
            value={draft.api_key ?? ""}
            onChange={(e) => set({ api_key: e.target.value })}
          />
        </Row>
      )}
      {!online && (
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
      )}
      <Row
        label="Slots"
        desc={online ? "Requêtes envoyées en même temps, au plus." : "Requêtes servies en même temps. Relus aussi."}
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

/** Une action discrète, sous la phrase qui l'explique. */
function TextButton({ title, onClick, children }: { title?: string; onClick: () => void; children: ReactNode }) {
  return (
    <button className="flex items-center gap-1 h-6 text-muted underline underline-offset-4 hover:text-fg" title={title} onClick={onClick}>
      {children}
    </button>
  );
}
