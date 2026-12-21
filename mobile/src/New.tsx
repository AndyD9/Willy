// Une nouvelle demande : à l'Assistant (une fois, ou un objectif qu'il suit), ou dans un projet.
import { useState } from "react";
import { Check, Cross, Folder } from "../../src/components/icons";
import { BUDGETS } from "../../src/components/objectives/objectivesApi";
import type { Phone } from "./state";
import { Header, Section, Switch } from "./ui";
import { modeText } from "./words";

const budgetLabel = (min: number) => (min < 60 ? `${min} min` : `${min / 60} h`);

export function New({ phone, onClose, onLaunched }: { phone: Phone; onClose: () => void; onLaunched: (id: string) => void }) {
  const { mac } = phone.known;
  // Une session sans dossier a le sien à elle seule : on n'y en lance pas d'autre.
  const projects = phone.known.projects.filter((p) => !p.loose);
  const [inProject, setInProject] = useState(false);
  const [text, setText] = useState("");
  const [goal, setGoal] = useState(false);
  const [budget, setBudget] = useState(60);
  const [picked, setPicked] = useState<string | null>(null);
  const [isolated, setIsolated] = useState(true);
  const [busy, setBusy] = useState(false);
  const project = projects.find((p) => p.id === picked) ?? projects[0];
  const asGoal = !inProject && goal;
  const mode = modeText(mac?.permission_mode);
  const ready = text.trim() && phone.linked && !busy && (!inProject || project);

  async function launch() {
    setBusy(true);
    const id = await phone.launch({
      text: text.trim(),
      project: inProject ? project.id : null,
      isolated: inProject && isolated && project.is_git,
      budget: asGoal ? budget : null,
    });
    setBusy(false);
    if (id) onLaunched(id);
  }

  return (
    <>
      <Header title="Nouvelle demande" back="Fermer" onBack={onClose} icon={<Cross className="size-5" />} />
      <main className="flex flex-1 flex-col gap-6 min-h-0 overflow-y-auto px-4 pt-2 pb-6">
        <div role="group" aria-label="À qui" className="grid grid-cols-2 p-1 rounded-group bg-edge">
          {[false, true].map((here) => (
            <button
              key={String(here)}
              aria-pressed={inProject === here}
              className={`h-11 rounded-md text-sm font-semibold ${inProject === here ? "bg-bg frame frame-line-strong" : "text-muted"}`}
              onClick={() => setInProject(here)}
            >
              {here ? "Dans un projet" : "À l'Assistant"}
            </button>
          ))}
        </div>
        <label className="flex flex-col gap-2">
          <span className="px-2 font-semibold">{asGoal ? "Que doit-il suivre ?" : "Que doit-il faire ?"}</span>
          <textarea
            rows={5}
            className="w-full p-3 rounded-md bg-bg frame frame-line-strong resize-none"
            placeholder={inProject ? "Corrige le test qui échoue" : goal ? "Surveille les annonces de vélos cargo près de Lyon" : "Compare les trois devis reçus ce matin"}
            value={text}
            onChange={(e) => setText(e.target.value)}
          />
        </label>
        {!inProject && (
          <div className="box">
            <Switch on={goal} onChange={setGoal} label="En faire un objectif" hint="Willy y revient seul, jour après jour." />
            {goal && (
              <div className="flex flex-col gap-2 px-2 pt-3 pb-2">
                <span className="text-sm font-medium">Temps de travail seul, par jour</span>
                <div className="grid grid-cols-[repeat(auto-fit,minmax(3.5rem,1fr))] gap-2">
                  {BUDGETS.map((b) => (
                    <button
                      key={b}
                      aria-pressed={budget === b}
                      className={`h-11 rounded-md text-sm font-medium ${budget === b ? "bg-fg text-bg" : "bg-bg frame frame-line-strong"}`}
                      onClick={() => setBudget(b)}
                    >
                      {budgetLabel(b)}
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>
        )}
        {inProject && (
          <>
            {projects.length === 0 ? (
              <p className="px-2 text-muted">Aucun projet sur ce Mac : ajoutes-en un dans Willy.</p>
            ) : (
              <Section title="Dossier">
                {projects.map((p) => (
                  <button key={p.id} aria-pressed={p === project} className="flex items-center gap-3 w-full min-h-12 px-2 rounded-md text-left" onClick={() => setPicked(p.id)}>
                    <Folder className="size-5 text-muted" />
                    <span className="flex-1 min-w-0 font-medium truncate">{p.name}</span>
                    {p === project && <Check className="size-5" />}
                  </button>
                ))}
              </Section>
            )}
            {project && (project.is_git || mode) && (
              <div className="box">
                {project.is_git && <Switch on={isolated} onChange={setIsolated} label="Travailler à part" hint="Sur une copie : tes fichiers ne bougent pas." />}
                {mode && <p className="p-2 text-sm text-muted">{mode} Ce réglage se change sur le Mac.</p>}
              </div>
            )}
          </>
        )}
      </main>
      <div className="flex flex-col gap-2 px-4 pt-2 pb-safe">
        {!phone.linked && <p className="px-2 text-sm text-muted">Une nouvelle demande se lance quand le Mac répond.</p>}
        <button className="tap tap-ink" disabled={!ready} onClick={launch}>
          {busy ? "Envoi…" : asGoal ? "Lancer l'objectif" : "Envoyer"}
        </button>
      </div>
    </>
  );
}
