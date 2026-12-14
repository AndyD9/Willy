// Sections sur le travail de l'agent : contexte utile, sous-agents en parallèle, fil de la session.
import type { Server, Settings } from "../../api";
import { SectionTitle, field, label } from "./fields";

/** « Contexte utile » : taille à laquelle Willy résume l'historique. */
export function UsefulContextSection({ value, onChange }: { value: number; onChange: (patch: Partial<Settings>) => void }) {
  return (
    <section className="space-y-3">
      <SectionTitle>Contexte utile</SectionTitle>
      <div className="grid grid-cols-[8rem_1fr] gap-2 items-center">
        <input
          className={field}
          type="number"
          min={0}
          step={8192}
          value={value}
          onChange={(e) => onChange({ useful_context: Math.max(0, Number(e.target.value) || 0) })}
        />
        <p className="text-xs text-faint leading-5">
          Tokens. Willy résume l'historique comme si le contexte faisait au plus cette taille : les modèles
          locaux se mettent à répéter et à tourner en boucle bien avant la fin d'une grande fenêtre. 0 = toute
          la fenêtre du serveur.
        </p>
      </div>
    </section>
  );
}

/** « Sous-agents en parallèle » : leur nombre, le slot réservé, le découpage des grosses tâches. */
export function ParallelSection({
  settings: s,
  subServer,
  onChange,
}: {
  settings: Settings;
  /** Serveur des sous-agents, pour rappeler son nombre de slots. */
  subServer: Server | undefined;
  onChange: (patch: Partial<Settings>) => void;
}) {
  return (
    <section className="space-y-3">
      <SectionTitle>Sous-agents en parallèle</SectionTitle>
      <div className="grid grid-cols-[8rem_1fr] gap-2 items-center">
        <input
          className={field}
          type="number"
          min={1}
          max={16}
          value={s.parallel_agents}
          onChange={(e) => onChange({ parallel_agents: Math.max(1, Number(e.target.value) || 1) })}
        />
        <p className="text-xs text-faint leading-5">
          Au plus le nombre de slots du serveur des sous-agents ({subServer?.slots ?? 1}). Au-delà, ils
          attendraient leur tour.
        </p>
      </div>
      <label className="flex items-start gap-2 text-xs cursor-pointer">
        <input
          type="checkbox"
          className="mt-1"
          checked={s.pin_slots}
          onChange={(e) => onChange({ pin_slots: e.target.checked })}
        />
        <span>
          Réserver un slot à l'agent principal
          <span className="block text-xs text-faint leading-5 mt-1">
            llama.cpp : l'agent principal reste sur le slot 0 et les sous-agents prennent les autres, pour qu'ils
            n'effacent pas son cache. Il faut au moins 2 slots (<span className="font-mono">--parallel 2</span>),
            et un sous-agent de moins tourne en parallèle.
          </span>
        </span>
      </label>
      <label className="flex items-start gap-2 text-xs cursor-pointer">
        <input
          type="checkbox"
          className="mt-1"
          checked={s.auto_split}
          onChange={(e) => onChange({ auto_split: e.target.checked })}
        />
        <span>
          Découper les grosses tâches
          <span className="block text-xs text-faint leading-5 mt-1">
            Quand le modèle écrit un plan d'au moins 4 étapes, Willy exécute chaque étape avec un sous-agent au
            contexte neuf, au lieu de tout faire dans une seule conversation qui s'encombre. Tape{" "}
            <span className="font-mono">/plan</span> devant un message pour le demander quelle que soit la taille.
          </span>
        </span>
      </label>
    </section>
  );
}

/** « Fil de la session » : ce qui s'y affiche en plus du texte. */
export function TranscriptSection({ settings: s, onChange }: { settings: Settings; onChange: (patch: Partial<Settings>) => void }) {
  return (
    <section className="space-y-3">
      <SectionTitle>Fil de la session</SectionTitle>
      <label className="flex items-start gap-2 text-xs cursor-pointer">
        <input
          type="checkbox"
          className="mt-1"
          checked={s.show_images}
          onChange={(e) => onChange({ show_images: e.target.checked })}
        />
        <span>
          Afficher les images dans le fil
          <span className="block text-xs text-faint leading-5 mt-1">
            Une image renvoyée par un outil (capture du navigateur, rendu Figma) apparaît sous l'outil dès qu'il a
            fini, et une image jointe à un message, sous ce message. Décoché, le fil n'en garde que la mention en
            texte. Un modèle qui lit les images les reçoit dans les deux cas.
          </span>
        </span>
      </label>
      <div className="space-y-1">
        <label className={label}>Finesse des images envoyées au modèle</label>
        <select
          className={field}
          value={s.image_detail}
          onChange={(e) => onChange({ image_detail: e.target.value as Settings["image_detail"] })}
        >
          <option value="low">Économe · 1024 px, ≈ 800 tokens</option>
          <option value="">Normale · 1568 px, ≈ 2 000 tokens</option>
          <option value="high">Fine · 2576 px, ≈ 4 000 tokens</option>
        </select>
        <p className="text-xs text-faint leading-5">
          Pour un modèle qui lit les images ; les tokens sont ceux d'une capture d'écran. Une image plus grande est réduite
          à ce côté long avant l'envoi : plus fine,
          le modèle lit mieux les petits textes, mais elle prend plus de contexte.
        </p>
      </div>
    </section>
  );
}
