// « Bots » : la fiche de chacun (nom, visage, IA, rôle), celui qui mène les nouvelles sessions, et
// combien de fois ils se répondent entre eux. N'importe quel bot passe par n'importe quelle IA.
import { useEffect, useState } from "react";
import { api, type AgentInfo, type Bot, type Settings } from "../../api";
import { activeBots, aiOf, defaultBot, goesOut, isHome, serverOfBot, whereOf, whyMissing } from "../../bots";
import { canBeCited } from "../../mentions";
import { patched, type Patch } from "../../patch";
import { BotTile, ICONS } from "../../speaker";
import type { ConfirmOptions } from "../Confirm";
import { Plus } from "../icons";
import { CommitArea, CommitInput, Group, Row, Select, Stepper } from "./fields";
import { botChoice, COLORS, fromChoice, modelEngine, newBot, type Probe } from "./logic";
import { ModelRows } from "./ModelRows";
import { ModelSelect } from "./ModelSelect";

/** Valeurs du menu « IA » : un modèle, ou l'agent CLI de cet id. */
const MODEL = "model";
const CLI = "cli:";

export function BotsSection({ settings: s, probes, onChange, onTry, onAddOnline, ask }: {
  settings: Settings;
  probes: Record<string, Probe>;
  onChange: (patch: Patch<Settings>) => void;
  /** Ouvrir une session neuve avec ce bot (absent sans projet). */
  onTry?: (bot: string) => void;
  /** Ajouter un fournisseur en ligne, dans « Modèles ». */
  onAddOnline: () => void;
  ask: (o: ConfirmOptions) => Promise<boolean>;
}) {
  const [agents, setAgents] = useState<AgentInfo[]>([]);
  useEffect(() => void api.listAgents().then(setAgents, () => {}), []);
  const bots = activeBots(s);
  const usual = defaultBot(s);
  const [chosen, setChosen] = useState(usual.id);
  const bot = bots.find((b) => b.id === chosen) ?? bots[0];
  const set = (id: string, patch: Patch<Bot>) => onChange((now) => ({ bots: now.bots.map((b) => (b.id === id ? patched(b, patch) : b)) }));
  const add = () => {
    const made = newBot(s.bots, `bot-${crypto.randomUUID()}`);
    onChange((now) => ({ bots: [...now.bots, made] }));
    setChosen(made.id);
  };
  const retire = async (b: Bot) => {
    const ok = await ask({
      title: `Retirer ${b.name} ?`,
      message: `${b.name} ne répondra plus nulle part. Ses réponses passées gardent son nom ; dans les sessions où il a le clavier, tu le donneras à un autre.`,
      confirmLabel: "Retirer",
      danger: true,
    });
    if (ok) set(b.id, { retired: true });
  };
  return (
    <>
      <section className="flex flex-col gap-2">
        <p className="pl-4 text-sm text-muted">Chaque bot a l'IA que tu lui choisis, et son rôle. Invite-les dans une session, puis cite-les avec @.</p>
        <div className="@container">
          <div role="group" aria-label="Bots" className="grid grid-cols-1 @md:grid-cols-2 gap-2">
            {bots.map((b) => (
              <button
                key={b.id}
                aria-pressed={b.id === bot?.id}
                className={`flex items-center gap-3 p-3 rounded-lg frame text-left ${b.id === bot?.id ? "frame-fg" : "frame-edge hover:bg-hover"}`}
                onClick={() => setChosen(b.id)}
              >
                <BotTile face={b} size="lg" />
                <span className="min-w-0">
                  <span className="block text-sm font-semibold truncate">{b.name}</span>
                  <span className="block text-xs text-muted truncate">
                    {aiOf(b, s, agents) || "Aucun modèle"} · {whereOf(b, s)}
                  </span>
                </span>
              </button>
            ))}
            <button className="flex items-center gap-3 p-3 min-h-16 rounded-lg frame frame-edge text-left text-sm text-muted hover:bg-hover hover:text-fg" onClick={add}>
              <span className="flex items-center justify-center size-10 shrink-0 rounded-md bg-raised">
                <Plus />
              </span>
              Nouveau bot
            </button>
          </div>
        </div>
      </section>
      {bot && (
        <Card
          key={bot.id}
          bot={bot}
          settings={s}
          probes={probes}
          agents={agents}
          onChange={(patch) => set(bot.id, patch)}
          onTry={onTry}
          onAddOnline={onAddOnline}
          onRetire={bots.length > 1 ? () => retire(bot) : undefined}
        />
      )}
      <Group title="Dans les sessions">
        <Row label="Bot par défaut" desc={goesOut(usual, s) ? "Il mène tes nouvelles sessions, en ligne : elles sortent de chez toi." : "Il mène tes nouvelles sessions."}>
          <Select label="Bot par défaut" width="lg" value={usual.id} onChange={(default_bot) => onChange({ default_bot })}>
            {bots.map((b) => (
              <option key={b.id} value={b.id}>
                {b.name}
              </option>
            ))}
          </Select>
        </Row>
        <Row
          label="Réponses entre bots"
          desc="Au plus, après chacun de tes messages."
          more="Un bot peut en citer un autre, qui répond alors à son tour. Arrivés à ce nombre, ils attendent ton prochain message. À 0, seuls les bots que tu cites répondent."
        >
          <Stepper label="Réponses entre bots" value={s.bot_replies} min={0} max={20} onChange={(bot_replies) => onChange({ bot_replies })} />
        </Row>
      </Group>
      <Group title="Superviseur d'un salon">
        <Row
          label="Sessions à la fois"
          desc="Celles qu'il fait travailler en même temps."
          more="Le superviseur est le bot que tu nommes dans un salon pour lancer des sessions sans t'attendre : ouvre le salon, puis la liste de ses bots, sous la zone de saisie."
        >
          <Stepper label="Sessions à la fois" value={s.overseer_sessions} min={1} max={8} onChange={(overseer_sessions) => onChange({ overseer_sessions })} />
        </Row>
        <Row label="Lancements par message" desc="Au-delà, il te propose la session et attend." more="Chaque session lancée compte pour un, chaque session renvoyée au travail aussi. Ton prochain message remet le compte à zéro.">
          <Stepper label="Lancements par message" value={s.overseer_launches} min={1} max={20} onChange={(overseer_launches) => onChange({ overseer_launches })} />
        </Row>
      </Group>
    </>
  );
}

function Card({ bot, settings: s, probes, agents, onChange, onTry, onAddOnline, onRetire }: {
  bot: Bot;
  settings: Settings;
  probes: Record<string, Probe>;
  agents: AgentInfo[];
  onChange: (patch: Patch<Bot>) => void;
  onTry?: (bot: string) => void;
  onAddOnline: () => void;
  /** Absent pour le dernier bot : il en faut un. */
  onRetire?: () => void;
}) {
  const { engine } = bot;
  const ai = aiOf(bot, s, agents);
  const missing = whyMissing(bot, s, agents);
  const server = serverOfBot(bot, s);
  const others = activeBots(s).filter((b) => b.id !== bot.id);
  return (
    <Group
      title={bot.name}
      actions={
        <>
          {onRetire && (
            <button className="btn" onClick={onRetire}>
              Retirer
            </button>
          )}
          {onTry && (
            <button className="btn" disabled={!!missing} title={missing ?? `Ouvrir une session neuve avec ${bot.name}`} onClick={() => onTry(bot.id)}>
              Essayer
            </button>
          )}
        </>
      }
    >
      <Row label="Nom" desc="C'est aussi ce que tu tapes après @.">
        <CommitInput
          aria-label="Nom du bot"
          width="lg"
          value={bot.name}
          parse={(text) => (canBeCited(text, others) ? text.trim() : undefined)}
          onCommit={(name) => onChange({ name })}
        />
      </Row>
      <Row label="Couleur">
        <Select label="Couleur du bot" width="lg" value={bot.color} onChange={(color) => onChange({ color })}>
          {COLORS.map((c) => (
            <option key={c.value} value={c.value}>
              {c.label}
            </option>
          ))}
        </Select>
      </Row>
      <Row label="Pictogramme">
        <div role="group" aria-label="Pictogramme du bot" className="flex flex-wrap gap-1">
          {ICONS.map((i) => (
            <button
              key={i.value}
              aria-pressed={bot.icon === i.value}
              aria-label={i.label}
              title={i.label}
              className={`p-1 rounded-group ${bot.icon === i.value ? "frame frame-fg" : "hover:bg-hover"}`}
              onClick={() => onChange({ icon: i.value })}
            >
              <BotTile face={{ color: bot.color, icon: i.value }} size="md" />
            </button>
          ))}
        </div>
      </Row>
      <Row
        label="IA"
        desc={missing ? <span className="text-warn">{missing}.</span> : goesOut(bot, s) ? "En ligne : ce qu'il lit sort de chez toi." : `Chez toi, sur ${server?.name}.`}
        more="Un modèle de n'importe lequel de tes serveurs, ou un agent CLI sur ton abonnement. Pour un autre fournisseur (Venice, OpenRouter, Refuseless…), ajoute-le d'abord dans Modèles avec ta clé : toute API au format OpenAI convient."
      >
        <Select
          label="IA du bot"
          width="lg"
          value={engine.kind === "cli" ? CLI + engine.agent : MODEL}
          onChange={(v) => onChange({ engine: v === MODEL ? modelEngine() : { kind: "cli", agent: v.slice(CLI.length), model: "" } })}
        >
          <option value={MODEL}>Un modèle, par un serveur</option>
          {engine.kind === "cli" && !agents.some((a) => a.id === engine.agent && a.chat) && <option value={CLI + engine.agent}>{ai}</option>}
          {agents
            .filter((a) => a.chat)
            .map((a) => (
              <option key={a.id} value={CLI + a.id}>
                {a.name}
              </option>
            ))}
        </Select>
      </Row>
      {engine.kind === "model" ? (
        <ModelRows
          server={engine.model ? server : null}
          model={engine.model}
          tools={engine.tools ?? null}
          // L'essai a duré : sa réponse ne vaut que si le bot a gardé ce modèle.
          onTools={(tools) =>
            onChange(({ engine: now }) =>
              now.kind === "model" && now.model === engine.model && now.server === engine.server ? { engine: { ...now, tools } } : {},
            )
          }
        >
          {s.servers.every(isHome) && (
            <button className="btn" onClick={onAddOnline}>
              Ajouter un fournisseur en ligne
            </button>
          )}
          <ModelSelect
            label="Modèle du bot"
            servers={s.servers}
            probes={probes}
            value={botChoice(s, engine)}
            model={engine.model}
            empty="Comme l'agent principal"
            onChange={(v) => onChange({ engine: { ...engine, ...fromChoice(v) } })}
          />
        </ModelRows>
      ) : (
        // Un agent ACP garde son modèle : le champ n'aurait aucun effet.
        agents.some((a) => a.id === engine.agent && a.models) && (
          <Row label="Modèle" desc={engine.agent === "codex" ? `Vide : celui de ${ai}, ou à défaut celui que ton compte propose.` : `Vide : celui de ${ai}.`}>
            <CommitInput
              aria-label="Modèle du bot"
              width="lg"
              className="font-mono"
              placeholder={engine.agent === "claude" ? "opus, sonnet…" : ""}
              value={engine.model}
              parse={(text) => text.trim()}
              onCommit={(model) => onChange({ engine: { ...engine, model } })}
            />
          </Row>
        )
      )}
      <Row
        label="Rôle"
        desc={`Envoyé à ${bot.name} avec ses consignes, au début de chaque conversation.`}
        below={
          <div className="px-4 pb-4">
            <CommitArea aria-label={`Rôle de ${bot.name}`} rows={4} value={bot.card} onCommit={(card) => onChange({ card })} />
          </div>
        }
      />
    </Group>
  );
}
