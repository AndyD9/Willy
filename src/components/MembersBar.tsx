// La barre des bots, sous la zone de saisie : qui est dans la conversation, et qui a le clavier. Elle
// ouvre le menu qui les invite, les retire et passe le clavier de l'un à l'autre.
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { AgentInfo, Bot, Overseer, SessionModel } from "../api";
import { choiceKey, fromChoiceKey, type ModelGroup } from "../botModels";
import { cliOf, type Lead } from "../bots";
import { useDismiss } from "../hooks/useDismiss";
import { BotTile } from "../speaker";
import { Cross, Keyboard, Plus, Star, Terminal } from "./icons";
import { SelectBox } from "./SelectBox";
import { Toggle } from "./settings/fields";

export interface Members {
  /** Dans le salon, personne n'a le clavier : `lead` ne fait que répondre quand personne n'est cité. */
  room: boolean;
  /** Celui qui répond quand personne n'est cité, et le seul à modifier les fichiers. */
  lead: Bot | null;
  present: Bot[];
  /** Ceux qu'on peut inviter. */
  others: Bot[];
  /** Ceux qui ne peuvent pas répondre (voir `whyMissing`, bots.ts). */
  missing: Bot[];
  /** Agents CLI qui peuvent prendre la conversation, encore vide, dans leur terminal. */
  terminals: AgentInfo[];
  /** L'IA d'un bot, pour la nommer à côté de lui. */
  aiOf: (bot: Bot) => string;
  /** Pourquoi il ne peut pas répondre. */
  whyMissing: (bot: Bot) => string | null;
  /** Par où il passe : chez toi, en ligne, ton abonnement. */
  whereOf: (bot: Bot) => string;
  /** Ce qu'il lit sort de chez l'utilisateur. */
  goesOut: (bot: Bot) => boolean;
  /** Son modèle ne sait pas appeler d'outils. */
  onlyTalks: (bot: Bot) => boolean;
  /** Le bot tel que ses réglages le décrivent, sans le modèle choisi dans cette session. */
  usual: (bot: Bot) => Bot;
  /** Le modèle choisi pour lui dans cette session ; null : celui de ses réglages. */
  chosen: (bot: Bot) => SessionModel | null;
  /** Les modèles qu'on peut lui choisir ici. */
  modelGroups: (bot: Bot) => Promise<ModelGroup[]>;
  onModel: (bot: string, model: SessionModel | null) => void;
  onInvite: (bot: string) => void;
  onDismiss: (bot: string) => void;
  /** Le superviseur du salon, ce qui le borne, et de quoi en changer. */
  overseer: Overseer | null;
  limits: { sessions: number; launches: number };
  onOverseer: (overseer: Overseer | null) => void;
  /** Donner le clavier à ce bot, ou confier la session à cet agent en terminal. */
  onLead: (lead: Lead) => void;
  /** Ouvrir le terminal de celui qui a le clavier, s'il en a un. */
  onTerminal?: () => void;
}

/** `running` : un tour est en cours, on peut inviter mais pas retirer ni passer le clavier. */
export function MembersBar({ members: m, running, disabled }: { members: Members; running: boolean; disabled: boolean }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useDismiss(open, box, () => setOpen(false));
  return (
    // Sans `relative` : le menu se place sur la carte de saisie, plus large que la barre.
    <div ref={box} className="min-w-0">
      <button
        type="button"
        className="group flex items-center gap-1 max-w-full rounded-md disabled:opacity-50"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`Bots de la conversation : ${m.present.map((b) => (b.id === m.lead?.id ? `${b.name} (${m.room ? "répond par défaut" : "a le clavier"})` : b.name)).join(", ")}`}
        title={`Les bots de la conversation : inviter, retirer, ${m.room ? "choisir qui répond par défaut" : "passer le clavier"}`}
        disabled={disabled}
        onClick={() => setOpen(!open)}
      >
        {m.present.map((b) => {
          const lead = b.id === m.lead?.id;
          return (
            <span
              key={b.id}
              className={`flex items-center gap-2 h-10 px-2 rounded-md text-xs min-w-0 group-hover:bg-hover ${lead ? "bg-raised font-medium" : "text-muted"}`}
            >
              <BotTile face={b} size="sm" />
              <span className={`truncate ${lead ? "" : m.present.length > 3 ? "hidden @3xl:inline" : "hidden @xl:inline"}`}>{b.name}</span>
              {lead && !m.room && m.present.length > 1 && <Keyboard className="text-muted" />}
              {b.id === m.overseer?.bot && <Star className="text-muted" />}
            </span>
          );
        })}
        <span className="flex items-center justify-center size-10 shrink-0 rounded-md text-muted group-hover:bg-hover group-hover:text-fg">
          <Plus />
        </span>
      </button>
      {open && <MembersMenu members={m} running={running} onClose={() => setOpen(false)} />}
    </div>
  );
}

function MembersMenu({ members: m, running, onClose }: { members: Members; running: boolean; onClose: () => void }) {
  const wait = running ? "Attends la fin du tour" : null;
  const leaveTo = (run: () => void) => () => {
    onClose();
    run();
  };
  const does = (b: Bot, lead: boolean) => {
    if (m.room) return lead ? "Répond si tu ne cites personne" : "Répond quand il est cité";
    return m.onlyTalks(b) ? "Discute seulement" : lead ? "Modifie les fichiers" : "Lit et conseille";
  };
  const give = (b: Bot) => m.room ? (
    <button className="btn btn-sm" disabled={running} title={wait ?? `${b.name} répondra quand tu ne cites personne`} onClick={() => m.onLead({ bot: b.id })}>
      Par défaut
    </button>
  ) : (
    <button className="btn btn-sm" disabled={running} title={wait ?? `${b.name} répondra par défaut et pourra modifier les fichiers`} onClick={() => m.onLead({ bot: b.id })}>
      <Keyboard />
      <span className="hidden @md:inline">Donner le clavier</span>
      <span className="@md:hidden">Clavier</span>
    </button>
  );
  const online = m.others.some(m.goesOut);
  return (
    <div role="dialog" aria-label="Bots de la conversation" className="@container menu over-composer left-0 w-full max-w-lg max-h-112 overflow-y-auto">
      <h2 className="label px-3 pt-2 pb-1">Dans la conversation</h2>
      {m.present.map((b) => {
        const lead = b.id === m.lead?.id;
        return (
          <MemberRow key={b.id} bot={b} note={<><span className={lead ? "" : "hidden @md:inline"}>{does(b, lead)}</span><span className="hidden @md:inline">·</span><Ai bot={b} members={m} running={running} /></>}>
            {lead ? (
              <>
                {m.onTerminal && (
                  <button className="btn btn-sm" aria-label="Terminal" disabled={running} title={wait ?? `Continuer dans le terminal de ${m.aiOf(b)}`} onClick={leaveTo(m.onTerminal)}>
                    <Terminal /> <span className="hidden @md:inline">Terminal</span>
                  </button>
                )}
                {!m.room && (
                  <span className="inline-flex items-center gap-1 h-8 px-3 text-xs text-muted whitespace-nowrap">
                    <Keyboard /> <span className="hidden @md:inline">A le</span> clavier
                  </span>
                )}
              </>
            ) : (
              <>
                {give(b)}
                <button className="btn-icon size-8" disabled={running} aria-label={`Retirer ${b.name} de la conversation`} title={wait ?? "Retirer de la conversation"} onClick={() => m.onDismiss(b.id)}>
                  <Cross />
                </button>
              </>
            )}
          </MemberRow>
        );
      })}
      {m.room && <OverseerChoice members={m} />}
      {m.others.length + m.missing.length > 0 && (
        <>
          <div className="sep" />
          <h2 className="label px-3 pt-1 pb-1">Inviter</h2>
          {m.others.map((b) => (
            <MemberRow key={b.id} bot={b} note={<Passes by={[m.onlyTalks(b) ? "discute seulement" : "", m.whereOf(b), m.aiOf(b)]} />}>
              {!m.room && give(b)}
              <button className="btn btn-sm" title={`${b.name} répondra quand il est cité, sans modifier les fichiers`} onClick={() => m.onInvite(b.id)}>
                <Plus /> Inviter
              </button>
            </MemberRow>
          ))}
          {m.missing.map((b) => (
            <MemberRow key={b.id} bot={b} off note={<span className="truncate">{m.whyMissing(b)}</span>} />
          ))}
          {online && <p className="px-3 pt-1 pb-2 text-xs text-muted">Un bot en ligne reçoit le compte rendu de la conversation : elle sort de ta machine.</p>}
        </>
      )}
      {m.terminals.length > 0 && (
        <>
          <div className="sep" />
          <h2 className="label px-3 pt-1 pb-1">Seul, dans son terminal</h2>
          {m.terminals.map((a) => (
            <button key={a.id} className="menu-item" onClick={leaveTo(() => m.onLead({ agent: a.id }))}>
              <Terminal /> {a.name}
            </button>
          ))}
        </>
      )}
    </div>
  );
}

/**
 * Qui lance des sessions sans attendre l'utilisateur. Se change en plein tour : c'est aussi de quoi l'arrêter.
 * Tout bot prêt se choisit, présent ou non : un absent entre dans le salon en même temps. Un bot dont le
 * modèle ne sait pas appeler d'outils reste visible, grisé, pour qu'on sache pourquoi il ne se choisit pas.
 */
function OverseerChoice({ members: m }: { members: Members }) {
  const candidates = [...m.present, ...m.others];
  const { sessions, launches } = m.limits;
  return (
    <>
      <div className="sep" />
      <div className="flex items-center gap-2 pl-3 pr-2 pt-1">
        <h2 className="label flex-1">Superviseur</h2>
        <SelectBox
          aria-label="Superviseur du salon"
          className="btn btn-sm"
          value={m.overseer?.bot ?? ""}
          onChange={(e) => m.onOverseer(e.target.value ? { bot: e.target.value, answers: false } : null)}
        >
          <option value="">Personne</option>
          {candidates.map((b) => (
            <option key={b.id} value={b.id} disabled={m.onlyTalks(b)}>
              {m.onlyTalks(b) ? `${b.name} · discute seulement` : m.present.some((p) => p.id === b.id) ? b.name : `${b.name} · sera invité`}
            </option>
          ))}
        </SelectBox>
      </div>
      <p className="px-3 pt-1 pb-2 text-xs text-muted">
        {m.overseer
          ? `Lance des sessions sans t'attendre et suit leur travail : ${sessions} à la fois, ${launches} par message. Chacune reste sur sa branche, c'est toi qui fusionnes.`
          : "Un bot que tu nommes ici lance des sessions sans t'attendre et te dit ce qu'elles ont donné."}
      </p>
      {m.overseer && (
        <div className="flex items-center gap-2 pl-3 pb-1">
          <div className="flex-1 min-w-0">
            <div className="text-sm">Répondre à ta place aux demandes d'accord</div>
            <div className="text-xs text-muted">Il autorise ou refuse les commandes de ses sessions. Publier, fusionner ou toucher au vrai dossier du projet reste à toi.</div>
          </div>
          <Toggle label="Répondre à ta place aux demandes d'accord" on={m.overseer.answers} onChange={(answers) => m.overseer && m.onOverseer({ ...m.overseer, answers })} />
        </div>
      )}
    </>
  );
}

/** Par où passe un bot à inviter. Le nom de son modèle vient en dernier : c'est lui qui se coupe s'il manque de la place. */
function Passes({ by }: { by: string[] }) {
  const all = by.filter(Boolean).join(" · ");
  const text = all.charAt(0).toUpperCase() + all.slice(1);
  return (
    <span className="truncate" title={text}>
      {text}
    </span>
  );
}

function MemberRow({ bot, note, off, children }: { bot: Bot; note: ReactNode; off?: boolean; children?: ReactNode }) {
  return (
    <div className="flex items-center gap-2 min-h-14 px-2 py-1">
      <span className={off ? "opacity-50" : ""}>
        <BotTile face={bot} size="md" />
      </span>
      <div className="flex-1 min-w-0 pl-1">
        <div className={`text-sm font-medium truncate ${off ? "text-muted" : ""}`}>{bot.name}</div>
        {/* À l'étroit, l'IA passe sous le rôle de qui mène ; pour les autres, elle reste seule. */}
        <div className="flex flex-wrap @md:flex-nowrap items-center gap-x-1 text-xs text-muted @md:whitespace-nowrap">{note}</div>
      </div>
      {children}
    </div>
  );
}

/** L'IA d'un bot présent, et son modèle pour cette session quand il y en a un à choisir. */
function Ai({ bot, members: m, running }: { bot: Bot; members: Members; running: boolean }) {
  const [groups, setGroups] = useState<ModelGroup[]>([]);
  const source = cliOf(bot) ?? "";
  useEffect(() => {
    let current = true;
    m.modelGroups(bot).then((g) => current && setGroups(g));
    return () => {
      current = false;
    };
    // Sa liste ne change qu'avec son agent : `m` est refait à chaque rendu.
  }, [bot.id, source]);
  const chosen = m.chosen(bot);
  const ai = m.aiOf(bot);
  if (!groups.length && !chosen) return <span className="truncate min-w-0">{ai}</span>;
  // Un agent CLI garde son nom devant le modèle : « opus » seul ne dit pas qui répond.
  const named = (model: string) => (source ? `${ai} · ${model}` : model);
  const usual = m.usual(bot);
  const usualModel = usual.engine.kind === "cli" ? usual.engine.model : m.aiOf(usual);
  const listed = groups.some((g) => g.choices.some((c) => chosen && choiceKey(c) === choiceKey(chosen)));
  const options = (g: ModelGroup) =>
    g.choices.map((c) => (
      <option key={choiceKey(c)} value={choiceKey(c)}>
        {named(c.model)}
      </option>
    ));
  return (
    <SelectBox
      compact
      aria-label={`Modèle de ${bot.name} dans cette conversation`}
      title={running ? "Attends la fin du tour" : `Le modèle de ${bot.name} ici seulement ; ses réglages gardent le leur`}
      box="min-w-0 max-w-full"
      className={`h-6 rounded-sm bg-raised text-xs hover:bg-hover ${source ? "" : "font-mono"}`}
      disabled={running}
      value={chosen ? choiceKey(chosen) : ""}
      onChange={(e) => m.onModel(bot.id, e.target.value ? fromChoiceKey(e.target.value) : null)}
    >
      <option value="">{usualModel ? `${named(usualModel)}, par défaut` : `${ai}, par défaut`}</option>
      {chosen && !listed && <option value={choiceKey(chosen)}>{named(chosen.model)}</option>}
      {groups.map((g) =>
        g.label ? (
          <optgroup key={g.label} label={g.label}>
            {options(g)}
          </optgroup>
        ) : (
          options(g)
        ),
      )}
    </SelectBox>
  );
}
