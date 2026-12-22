// « Agent » : contexte utile, sous-agents, images.
import type { Settings } from "../../api";
import { Choice, Group, Row, Select, Stepper, Toggle } from "./fields";
import { roleServer } from "./logic";

/** Tailles proposées pour le contexte utile ; 0 = toute la fenêtre du serveur. */
const CONTEXTS = [16384, 32768, 65536, 131072];
/** Celle de départ (DEFAULT_USEFUL_CONTEXT, types/settings.rs). */
const ADVISED = 65536;

const contextLabel = (n: number) => `${n.toLocaleString("fr-FR")} tokens${n === ADVISED ? " (conseillé)" : ""}`;

export function AgentSections({ settings: s, onChange }: { settings: Settings; onChange: (patch: Partial<Settings>) => void }) {
  const slots = roleServer(s, "subagent")?.slots ?? 1;
  // Une taille choisie avant que le menu existe reste proposée.
  const contexts = [...new Set([...CONTEXTS, s.useful_context])].filter(Boolean).sort((a, b) => a - b);
  return (
    <>
      <Group title="Contexte">
        <Row
          label="Taille utile"
          desc="Au-delà, Willy résume l'historique."
          more="Les modèles locaux se répètent et tournent en boucle bien avant la fin d'une grande fenêtre. Willy résume donc plus tôt que ne l'impose le serveur."
        >
          <Select label="Taille utile du contexte" width="lg" value={String(s.useful_context)} onChange={(v) => onChange({ useful_context: Number(v) })}>
            {contexts.map((n) => (
              <option key={n} value={n}>
                {contextLabel(n)}
              </option>
            ))}
            <option value="0">Toute la fenêtre du serveur</option>
          </Select>
        </Row>
      </Group>

      <Group title="Sous-agents">
        <Row
          label="En parallèle"
          desc={`Au plus le nombre de slots de leur serveur (${slots}).`}
          more="Au-delà, ils attendraient leur tour."
        >
          <Stepper label="Sous-agents en parallèle" value={s.parallel_agents} min={1} max={16} onChange={(parallel_agents) => onChange({ parallel_agents })} />
        </Row>
        <Row
          label="Réserver un slot à l'agent principal"
          desc="Ses réponses repartent plus vite."
          more={
            <>
              Avec llama.cpp, l'agent principal garde le slot 0 et les sous-agents prennent les autres : ils n'effacent pas son cache. Il faut au moins 2
              slots (<span className="font-mono">--parallel 2</span>), et un sous-agent de moins tourne en parallèle.
            </>
          }
        >
          <Toggle label="Réserver un slot à l'agent principal" on={s.pin_slots} onChange={(pin_slots) => onChange({ pin_slots })} />
        </Row>
        <Row
          label="Découper les grosses tâches"
          desc="Dès 4 étapes, un sous-agent par étape."
          more={
            <>
              Chaque étape part d'un contexte neuf, au lieu de tout faire dans une conversation qui s'encombre. Tape{" "}
              <span className="font-mono">/plan</span> devant un message pour le demander quelle que soit la taille.
            </>
          }
        >
          <Toggle label="Découper les grosses tâches" on={s.auto_split} onChange={(auto_split) => onChange({ auto_split })} />
        </Row>
      </Group>

      <Group title="Images">
        <Row
          label="Afficher les images dans le fil"
          desc="Captures, rendus et pièces jointes."
          more="Coupé, le fil n'en garde que la mention en texte. Un modèle qui lit les images les reçoit dans les deux cas."
        >
          <Toggle label="Afficher les images dans le fil" on={s.show_images} onChange={(show_images) => onChange({ show_images })} />
        </Row>
        <Row
          label="Finesse envoyée au modèle"
          desc={{ low: "Environ 800 tokens par capture.", "": "Environ 2 000 tokens par capture.", high: "Environ 4 000 tokens par capture." }[s.image_detail]}
          more="Une image plus grande est réduite avant l'envoi : à 1024 px de côté (Économe), 1568 (Normale) ou 2576 (Fine). Plus fine, le modèle lit mieux les petits textes, mais elle prend plus de contexte."
        >
          <Choice
            label="Finesse des images envoyées au modèle"
            options={[
              { value: "low", label: "Économe" },
              { value: "", label: "Normale" },
              { value: "high", label: "Fine" },
            ]}
            value={s.image_detail}
            onChange={(image_detail) => onChange({ image_detail })}
          />
        </Row>
      </Group>
    </>
  );
}
