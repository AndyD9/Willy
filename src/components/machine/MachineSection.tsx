// Réglages → Machine : la machine de l'Assistant, son état et ses commandes. Tout s'applique
// tout de suite, sans passer par « Enregistrer ».
import { listen } from "@tauri-apps/api/event";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { useConfirm } from "../Confirm";
import { SectionTitle, field } from "../settings/fields";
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

  return (
    <>
      <section className="space-y-3">
        <SectionTitle hint="Un ordinateur à l'Assistant : Debian 13 avec le bureau Xfce, qui tourne sur ton Mac sans toucher à tes fichiers. Elle ne voit de ton Mac que le dossier d'échange, et les dossiers que tu lui donnes.">
          La machine
        </SectionTitle>
        {!s.supported ? (
          <p className="text-xs text-bad leading-5">
            Ce Mac ne peut pas faire tourner de machine virtuelle : il faut un Mac Apple Silicon et macOS 14 au moins.
          </p>
        ) : (
          <div className="rounded-xl border border-line bg-panel p-3 space-y-3">
            <div className="flex items-center gap-3">
              <span className={`mark ${stateDot(s)}`} aria-hidden="true" />
              <div className="flex-1 min-w-0">
                <div className="text-sm">{stateLabel(s)}</div>
                {s.step && <div className="text-xs text-muted truncate">{s.step}</div>}
              </div>
              <Actions status={s} busy={busy} run={run} />
            </div>
            {p !== null && (
              <div className="space-y-1">
                <div className="h-1 bg-raised" role="progressbar" aria-valuenow={p} aria-valuemin={0} aria-valuemax={100}>
                  <div className="h-1 bg-accent" style={{ width: `${p}%` }} />
                </div>
                <div className="text-xs text-faint font-mono">
                  {s.progress && `${size(s.progress[0])} / ${size(s.progress[1])}`} · {p} %
                </div>
              </div>
            )}
            {s.state === "absent" && (
              <p className="text-xs text-faint leading-5">
                La préparation télécharge l'image officielle de Debian 13 (300 Mo, vérifiée). Au premier démarrage, la
                machine installe son bureau et Chromium (environ 1,5 Go, plusieurs minutes). Il faut 10 Go libres.
              </p>
            )}
          </div>
        )}
        {error && <p className="text-xs text-bad leading-5 selectable">{error}</p>}
      </section>

      {s.supported && (
        <>
          <Resources status={s} disabled={!stopped || busy} onSaved={refresh} />

          <section className="space-y-3">
            <SectionTitle hint="Ce que tu y poses, la machine le voit dans ~/Échange, et inversement. Elle ne voit rien d'autre de ton Mac, sauf les dossiers que tu lui donnes ci-dessous.">
              Dossier d'échange
            </SectionTitle>
            <div className="flex items-center gap-2">
              <span className="selectable flex-1 min-w-0 truncate font-mono text-xs">{s.exchange}</span>
              <button className="btn btn-sm shrink-0" onClick={() => run(machineApi.openExchange)}>
                Ouvrir dans le Finder
              </button>
            </div>
          </section>

          <section className="space-y-3">
            <SectionTitle hint="D'autres dossiers de ton Mac, visibles dans la machine sous ~/Mac. Willy te les demande quand il en a besoin, en disant pourquoi ; tu peux aussi en donner ici. Lecture seule, sauf si tu permets l'écriture. Jamais ton dossier personnel entier, ~/Library ni les dossiers cachés.">
              Dossiers du Mac
            </SectionTitle>
            {s.config.folders.length === 0 ? (
              <p className="text-xs text-faint">Aucun : la machine ne voit que le dossier d'échange.</p>
            ) : (
              <ul className="rounded-xl overflow-hidden border border-line divide-y divide-line">
                {s.config.folders.map((f) => (
                  <li key={f.name} className="flex items-center gap-3 px-3 py-2 text-sm">
                    <div className="flex-1 min-w-0">
                      <div className="truncate font-mono text-xs">~/Mac/{f.name}</div>
                      <div className="truncate text-xs text-faint selectable">{f.path}</div>
                    </div>
                    <select
                      className={`${field} w-auto`}
                      value={f.write ? "write" : "read"}
                      disabled={busy}
                      onChange={(e) => run(() => machineApi.shareFolder(f.path, e.target.value === "write"))}
                      aria-label={`Droits sur ${f.name}`}
                    >
                      <option value="read">Lecture seule</option>
                      <option value="write">Lecture et écriture</option>
                    </select>
                    <button className="btn btn-sm" disabled={busy} onClick={() => run(() => machineApi.unshareFolder(f.name))}>
                      Retirer
                    </button>
                  </li>
                ))}
              </ul>
            )}
            <button className="btn btn-sm" disabled={busy} onClick={addFolder}>
              Donner un dossier…
            </button>
          </section>

          {s.installed && s.state !== "absent" && (
            <section className="space-y-3">
              <SectionTitle hint="Copies du disque de la machine, prises en un instant et sans place au départ. Une par jour se prend au démarrage ; les sept dernières sont gardées.">
                Instantanés
              </SectionTitle>
              {s.snapshots.length > 0 && (
                <ul className="rounded-xl overflow-hidden border border-line divide-y divide-line">
                  {s.snapshots.map((snap) => (
                    <li key={snap.id} className="flex items-center gap-2 px-3 py-2">
                      <span className="flex-1 min-w-0 text-sm">
                        {snapshotDate(snap)}
                        <span className="text-xs text-faint"> · {snap.auto ? "automatique" : "à la main"}</span>
                      </span>
                      <button className="btn btn-sm" disabled={busy} onClick={() => restore(snap)}>
                        Revenir…
                      </button>
                      <button
                        className="btn btn-sm"
                        disabled={busy}
                        aria-label={`Supprimer l'instantané du ${snapshotDate(snap)}`}
                        onClick={() => run(() => machineApi.deleteSnapshot(snap.id))}
                      >
                        Supprimer
                      </button>
                    </li>
                  ))}
                </ul>
              )}
              <button className="btn btn-sm" disabled={busy || s.state === "starting" || s.state === "stopping"} onClick={() => run(machineApi.snapshot)}>
                Prendre un instantané
              </button>
            </section>
          )}

          {s.state !== "absent" && (
            <section className="space-y-3">
              <SectionTitle>Disque</SectionTitle>
              <p className="text-xs text-muted">
                {size(s.disk_used)} écrits, sur {s.config.disk_gb} Go au plus.
              </p>
              {s.state === "stopped" && (
                <button className="btn btn-sm border-bad/60 text-bad hover:text-bad hover:bg-bad/10" disabled={busy} onClick={remove}>
                  Supprimer la machine…
                </button>
              )}
            </section>
          )}
        </>
      )}
      {confirmNode}
    </>
  );
}

/** Les boutons qui conviennent à l'état de la machine. */
function Actions({ status: s, busy, run }: { status: MachineStatus; busy: boolean; run: (a: () => Promise<unknown>) => void }) {
  const button = (label: string, action: () => Promise<unknown>, primary = false) => (
    <button key={label} className={`btn btn-sm ${primary ? "btn-primary" : ""}`} disabled={busy} onClick={() => run(action)}>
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
        <div className="flex gap-2">
          {button("Pause", machineApi.pause)}
          {button("Éteindre", machineApi.stop)}
        </div>
      );
    case "paused":
      return (
        <div className="flex gap-2">
          {button("Reprendre", machineApi.resume, true)}
          {button("Éteindre", machineApi.stop)}
        </div>
      );
    default:
      return null;
  }
}

/** Cœurs et mémoire, modifiables machine éteinte ; pris en compte au démarrage suivant. */
function Resources({ status: s, disabled, onSaved }: { status: MachineStatus; disabled: boolean; onSaved: () => void }) {
  const [cpus, setCpus] = useState(String(s.config.cpus));
  const [memory, setMemory] = useState(String(s.config.memory_gb));
  useEffect(() => {
    setCpus(String(s.config.cpus));
    setMemory(String(s.config.memory_gb));
  }, [s.config.cpus, s.config.memory_gb]);

  const save = () => {
    const c = Number(cpus) || s.config.cpus;
    const m = Number(memory) || s.config.memory_gb;
    if (c === s.config.cpus && m === s.config.memory_gb) return;
    machineApi.setResources(c, m).then(onSaved, onSaved);
  };

  return (
    <section className="space-y-3">
      <SectionTitle hint="Prise sur ton Mac, à côté du serveur de modèles. Modifiable machine éteinte, pris en compte au démarrage suivant.">
        Ressources
      </SectionTitle>
      <div className="grid grid-cols-[8rem_1fr] gap-2 items-center">
        <input
          className={field}
          type="number"
          min={CPUS.min}
          max={CPUS.max}
          value={cpus}
          disabled={disabled}
          onChange={(e) => setCpus(e.target.value)}
          onBlur={save}
          aria-label="Cœurs"
        />
        <p className="text-xs text-faint">Cœurs ({CPUS.min} à {CPUS.max})</p>
        <input
          className={field}
          type="number"
          min={MEMORY_GB.min}
          max={MEMORY_GB.max}
          value={memory}
          disabled={disabled}
          onChange={(e) => setMemory(e.target.value)}
          onBlur={save}
          aria-label="Mémoire en Go"
        />
        <p className="text-xs text-faint">
          Mémoire, en Go ({MEMORY_GB.min} à {MEMORY_GB.max})
        </p>
      </div>
    </section>
  );
}
