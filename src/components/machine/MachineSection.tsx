// Réglages → Machine : la machine de l'Assistant, son état et ses commandes. Tout s'applique
// tout de suite.
import { listen } from "@tauri-apps/api/event";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { useConfirm } from "../Confirm";
import { Trash } from "../icons";
import { Group, Note, Row, Select, Stepper } from "../settings/fields";
import { CPUS, MEMORY_GB, machineApi, percent, size, snapshotDate, stateDot, stateLabel, type MachineStatus, type Snapshot } from "./machineApi";

export function MachineSection() {
  const [status, setStatus] = useState<MachineStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [confirm, confirmNode] = useConfirm();

  const refresh = () => machineApi.status().then(setStatus, (e) => setFailure(String(e)));

  useEffect(() => {
    refresh();
    const un = listen("machine", refresh);
    // La place prise par le disque change sans signal : relue de temps en temps.
    const timer = setInterval(refresh, 5000);
    return () => {
      un.then((f) => f());
      clearInterval(timer);
    };
  }, []);

  async function addFolder() {
    const picked = await pickFolder({ directory: true, title: "Dossier à donner à la machine (lecture seule)" });
    if (typeof picked === "string") run(() => machineApi.shareFolder(picked, false));
  }

  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    setFailure(null);
    try {
      await action();
    } catch (e) {
      setFailure(String(e));
    } finally {
      setBusy(false);
      refresh();
    }
  }

  async function remove() {
    const ok = await confirm({
      title: "Supprimer la machine",
      message:
        "Son disque, ses instantanés et sa mémoire sont effacés, avec tout ce que l'agent y a installé ou écrit. Ça ne se rattrape pas. Le dossier d'échange reste, avec ses fichiers.",
      confirmLabel: "Supprimer",
      danger: true,
    });
    if (ok) run(machineApi.remove);
  }

  async function restore(snap: Snapshot) {
    const ok = await confirm({
      title: "Revenir à cet instantané",
      message: `La machine est éteinte, puis son disque revient à son état du ${snapshotDate(snap)}. Ce qui a changé depuis dans la machine est perdu, sauf si tu prends un instantané avant. Le dossier d'échange n'est pas touché.`,
      confirmLabel: "Revenir",
      danger: true,
    });
    if (ok) run(() => machineApi.restore(snap.id));
  }

  if (!status) return null;
  const s = status;
  const p = percent(s);
  const stopped = s.state === "absent" || s.state === "stopped";
  const error = failure ?? s.error;

  if (!s.supported)
    return (
      <Group title="État">
        <Note tone="bad">Ce Mac ne peut pas faire tourner de machine virtuelle : il faut un Mac Apple Silicon et macOS 14 au moins.</Note>
      </Group>
    );

  const changing = busy || s.state === "starting" || s.state === "stopping";
  const locked = !stopped || busy;
  const setResources = (cpus: number, memory: number) => run(() => machineApi.setResources(cpus, memory));
  return (
    <>
      <Group title="État">
        <Row
          label={stateLabel(s)}
          desc={s.step ?? "Debian 13, bureau Xfce."}
          dot={{ color: stateDot(s) }}
          more={
            s.state === "absent"
              ? "La préparation télécharge l'image officielle de Debian 13 (300 Mo, vérifiée). Au premier démarrage, la machine installe son bureau et Chromium (environ 1,5 Go, plusieurs minutes). Il faut 10 Go libres."
              : "Un ordinateur à l'Assistant, qui tourne sur ton Mac sans toucher à tes fichiers. Il ne voit de ton Mac que le dossier d'échange, et les dossiers que tu lui donnes."
          }
          below={
            p !== null && (
              <div className="flex flex-col gap-2 px-4 pb-4">
                <div className="h-1 rounded-full overflow-hidden bg-raised" role="progressbar" aria-valuenow={p} aria-valuemin={0} aria-valuemax={100}>
                  <div className="h-1 bg-accent" style={{ width: `${p}%` }} />
                </div>
                <div className="text-xs text-faint font-mono">
                  {s.progress && `${size(s.progress[0])} / ${size(s.progress[1])}`} · {p} %
                </div>
              </div>
            )
          }
        >
          <Actions status={s} busy={busy} run={run} />
        </Row>
        {error && <Note tone="bad">{error}</Note>}
        <Row label="Cœurs" desc={locked ? "Se règle machine éteinte." : "Pris en compte au prochain démarrage."}>
          <Stepper label="Cœurs" value={s.config.cpus} {...CPUS} disabled={locked} onChange={(n) => setResources(n, s.config.memory_gb)} />
        </Row>
        <Row label="Mémoire" desc={locked ? "Se règle machine éteinte." : "Prise sur ton Mac, à côté du serveur de modèles."}>
          <Stepper label="Mémoire" unit=" Go" value={s.config.memory_gb} {...MEMORY_GB} disabled={locked} onChange={(n) => setResources(s.config.cpus, n)} />
        </Row>
      </Group>

      <Group
        title="Dossiers partagés"
        actions={
          <button className="btn" disabled={busy} onClick={addFolder}>
            Donner un dossier…
          </button>
        }
      >
        <Row
          label="Dossier d'échange"
          desc={<span className="block truncate selectable">{s.exchange}</span>}
          more="Ce que tu y poses, la machine le voit dans ~/Échange, et inversement. Les dossiers que tu donnes en plus sont sous ~/Mac. Willy te les demande quand il en a besoin, en disant pourquoi. Jamais ton dossier personnel entier, ~/Library ni les dossiers cachés."
        >
          <button className="btn" onClick={() => run(machineApi.openExchange)}>
            Ouvrir
          </button>
        </Row>
        {s.config.folders.map((f) => (
          <Row key={f.name} label={f.name} desc={<span className="block truncate selectable">{f.path}</span>}>
            <Select
              label={`Droits sur ${f.name}`}
              width="sm"
              value={f.write ? "write" : "read"}
              disabled={busy}
              onChange={(v) => run(() => machineApi.shareFolder(f.path, v === "write"))}
            >
              <option value="read">Lecture seule</option>
              <option value="write">Lecture et écriture</option>
            </Select>
            <TrashButton label={`Retirer ${f.name}`} disabled={busy} onClick={() => run(() => machineApi.unshareFolder(f.name))} />
          </Row>
        ))}
      </Group>

      {s.installed && s.state !== "absent" && (
        <Group
          title="Instantanés"
          actions={
            <button className="btn" disabled={changing} onClick={() => run(machineApi.snapshot)}>
              Prendre un instantané
            </button>
          }
        >
          {s.snapshots.length === 0 && <Note>Aucun pour l'instant. Un par jour se prend au démarrage ; les sept derniers sont gardés.</Note>}
          {s.snapshots.map((snap) => (
            <Row key={snap.id} label={snapshotDate(snap)} desc={snap.auto ? "Automatique" : "Pris à la main"}>
              <button className="btn" disabled={busy} onClick={() => restore(snap)}>
                Revenir…
              </button>
              <TrashButton
                label={`Supprimer l'instantané du ${snapshotDate(snap)}`}
                disabled={busy}
                onClick={() => run(() => machineApi.deleteSnapshot(snap.id))}
              />
            </Row>
          ))}
        </Group>
      )}

      {s.state !== "absent" && (
        <Group title="Disque">
          <Row
            label={`${size(s.disk_used)} utilisés sur ${s.config.disk_gb} Go`}
            desc={s.state === "stopped" ? "Supprimer efface tout, instantanés compris." : "Éteins la machine pour pouvoir la supprimer."}
          >
            <button className="btn btn-danger" disabled={busy || s.state !== "stopped"} onClick={remove}>
              Supprimer la machine…
            </button>
          </Row>
        </Group>
      )}
      {confirmNode}
    </>
  );
}

function TrashButton({ label, disabled, onClick }: { label: string; disabled: boolean; onClick: () => void }) {
  return (
    <button className="btn-icon size-10 rounded-md hover:text-bad" disabled={disabled} aria-label={label} title={label} onClick={onClick}>
      <Trash />
    </button>
  );
}

/** Les boutons qui conviennent à l'état de la machine. */
function Actions({ status: s, busy, run }: { status: MachineStatus; busy: boolean; run: (a: () => Promise<unknown>) => void }) {
  const button = (label: string, action: () => Promise<unknown>, primary = false) => (
    <button className={`btn ${primary ? "btn-primary" : ""}`} disabled={busy} onClick={() => run(action)}>
      {label}
    </button>
  );
  switch (s.state) {
    case "absent":
      return button("Préparer la machine", machineApi.prepare, true);
    case "preparing":
      return button("Arrêter", machineApi.cancelPrepare);
    case "stopped":
    case "error":
      return button("Démarrer", machineApi.start, true);
    case "running":
      return (
        <>
          {button("Pause", machineApi.pause)}
          {button("Éteindre", machineApi.stop)}
        </>
      );
    case "paused":
      return (
        <>
          {button("Éteindre", machineApi.stop)}
          {button("Reprendre", machineApi.resume, true)}
        </>
      );
    default:
      return null;
  }
}
