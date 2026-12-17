// Le fil : tes messages, les réponses, et les étapes repliées sur une ligne.
import { useState, type ReactNode } from "react";
import type { Bot, Proposal } from "../../src/api";
import { groupBlocks, proposedBy, readReport, type Activity, type Block, type SessionView, type ToolBlock } from "../../src/blocks";
import { Chevron, Clock } from "../../src/components/icons";
import { Markdown } from "../../src/components/transcript/Markdown";
import { splitBrief, splitTurn, toolsLabel } from "../../src/components/transcript/steps";
import { parseArgs, str } from "../../src/components/transcript/tools";
import { useImage } from "../../src/hooks/useImage";
import { BotTile } from "../../src/speaker";
import type { Unsent } from "./known";
import type { Phone } from "./state";
import { Dot, type Tone } from "./ui";
import { doingLine } from "./words";

type Item = { block: Block; key: string | number };
/** Des étapes qui se suivent, une session proposée dans le salon, ou un bloc à lire. */
type Part = { key: string | number; steps: Block[] } | { key: string | number; offer: ToolBlock } | { key: string | number; block: Exclude<Block, ToolBlock> };

const isStep = (b: Block) => b.kind === "tool" || (b.kind === "assistant" && !b.text.trim());

/**
 * Les étapes qui se suivent tiennent sur une ligne. Un tour fini n'en garde qu'une, avec les phrases
 * dites en chemin ; seule sa réponse reste déployée.
 */
export function partsOf(items: Item[], live: boolean): Part[] {
  const { steps, shown } = live ? { steps: [], shown: items } : splitTurn(items);
  const parts: Part[] = steps.length ? [{ key: steps[0].key, steps: steps.map((i) => i.block) }] : [];
  for (const { block, key } of shown) {
    const last = parts.at(-1);
    if (block.kind === "tool" && proposedBy(block)) parts.push({ key, offer: block });
    else if (!isStep(block)) parts.push({ key, block: block as Exclude<Block, ToolBlock> });
    else if (last && "steps" in last) last.steps.push(block);
    else parts.push({ key, steps: [block] });
  }
  // Une réflexion seule n'est pas une étape à montrer.
  return parts.filter((p) => !("steps" in p) || p.steps.some((b) => b.kind === "tool"));
}

export function Thread({ phone, view, session, unsent }: { phone: Phone; view: SessionView; session: string; unsent: Unsent[] }) {
  const groups = groupBlocks(view.blocks);
  const live = phone.linked && !phone.stale.has(session);
  const image = (name: string) => phone.image(session, name);
  // Le fil enregistré ne dit pas comment le dernier tour a fini : le Mac le garde à part.
  const recent = phone.known.recents.find((r) => r.session.id === session);
  // Le nom de qui parle n'apprend rien tant qu'un seul bot répond.
  const several = new Set(groups.map((g) => g.bot).filter(Boolean)).size > 1;
  const silent = !view.running && view.blocks.at(-1)?.kind !== "error";
  return (
    <>
      {groups.flatMap((g, i) => {
        const [{ block, key }] = g.items;
        if (block.kind === "user") return <Mine key={key} text={block.text} from={block.origin} images={block.images} load={image} />;
        if (block.kind === "summary") return <Fold key={key} label={block.pending ? "Résumé de la conversation en cours" : "Début de la conversation résumé"} tone={block.pending && live ? "live" : "quiet"} text={block.text} />;
        if (block.kind === "report") return <News key={key} text={block.text} />;
        const running = view.running && i === groups.length - 1;
        const bot = several && phone.known.mac?.bots?.find((b) => b.id === g.bot);
        const parts = partsOf(g.items, running).map((p, n, all) =>
          "steps" in p ? (
            <Steps key={p.key} blocks={p.steps} live={live && running && n === all.length - 1} load={image} />
          ) : "offer" in p ? (
            <Offer key={p.key} tool={p.offer} proposals={view.proposals} mac={phone.macName} />
          ) : (
            <Words key={p.key} block={p.block} />
          ),
        );
        return bot ? [<Who key={`qui ${key}`} bot={bot} />, ...parts] : parts;
      })}
      {silent && recent?.outcome === "failed" && <Ending message={recent.error ?? "Échec, sans plus de détail."} />}
      {silent && recent?.outcome === "stopped" && <Ending message={STOPPED} />}
      {view.running && view.activity && view.activity.phase !== "tool" && phone.asksOf(session).length === 0 && <Doing activity={view.activity} live={live} />}
      {view.queued && <Mine text={view.queued.text} note="Partira à la fin du tour" />}
      {unsent.map((m) => (
        <Mine key={m.id} text={m.text} note={phone.linked ? "Envoi…" : "Pas encore envoyé"} />
      ))}
    </>
  );
}

function Who({ bot }: { bot: Pick<Bot, "name" | "color" | "icon"> }) {
  return (
    <div className="flex items-center gap-2 px-1 text-sm font-semibold">
      <BotTile face={bot} size="sm" />
      {bot.name}
    </div>
  );
}

function Mine({ text, from, note, images = [], load }: { text: string; from?: string; note?: string; images?: string[]; load?: (name: string) => Promise<ArrayBuffer> }) {
  return (
    <div className="flex flex-col items-end gap-1 self-end max-w-[85%]">
      {from && <span className="text-xs text-muted">{from === "reveil" ? "Réveil programmé" : from}</span>}
      <div className="rounded-lg bg-raised px-4 py-3 whitespace-pre-wrap wrap-anywhere selectable">{text}</div>
      {load && images.map((name) => <Picture key={name} name={name} load={load} />)}
      {note && (
        <span className="flex items-center gap-1 text-xs text-muted">
          <Clock />
          {note}
        </span>
      )}
    </div>
  );
}

/** Ce que dit le cœur d'un tour arrêté (src-tauri/src/agent/mod.rs). */
const STOPPED = "Interrompu.";

/** Comment un tour a mal fini. Un arrêt voulu est neutre ; un échec est rouge. */
function Ending({ message }: { message: string }) {
  const stopped = message === STOPPED;
  return (
    <p className={`rounded-md px-4 py-3 text-sm wrap-anywhere selectable ${stopped ? "bg-raised text-muted" : "bg-bad-soft text-bad"}`}>
      {stopped ? "Arrêté. Le travail déjà fait est gardé." : message}
    </p>
  );
}

function Words({ block }: { block: Exclude<Block, ToolBlock> }) {
  if (block.kind === "error") return <Ending message={block.message} />;
  if (block.kind === "notice") return <p className="px-1 text-sm text-muted wrap-anywhere">{block.message}</p>;
  if (block.kind !== "assistant") return null;
  const brief = splitBrief(block.text);
  if (!brief)
    return (
      <div className="md px-1 selectable">
        <Markdown text={block.text} />
      </div>
    );
  return (
    <div className="md flex flex-col gap-4 px-1 selectable *:mt-0">
      <div className="font-semibold">
        <Markdown text={brief.title} />
      </div>
      {brief.detail && <Markdown text={brief.detail} />}
      {brief.rest && <Markdown text={brief.rest} />}
    </div>
  );
}

/** Une session proposée dans le salon. Elle se lance du Mac, où la demande se relit en entier. */
function Offer({ tool, proposals, mac }: { tool: ToolBlock; proposals: Proposal[]; mac: string }) {
  const p = proposals.find((x) => x.id === proposedBy(tool));
  const title = p?.title ?? str(parseArgs(tool.args).title);
  if (p?.state !== "open") return <p className="px-1 text-sm text-muted">{p?.state === "ignored" ? "Session ignorée" : "Session lancée"} : {title}</p>;
  return (
    <div className="flex flex-col gap-1 rounded-lg frame bg-panel px-4 py-3">
      <span className="text-xs text-muted">Session proposée</span>
      <span className="font-semibold">{title}</span>
      <p className="text-sm text-muted whitespace-pre-wrap wrap-anywhere selectable">{p.task}</p>
      <span className="pt-1 text-sm">À lancer depuis {mac}.</span>
    </div>
  );
}

/** Dans le salon, des nouvelles d'une session : son titre, et comment elle a fini. */
function News({ text }: { text: string }) {
  const { title, ending } = readReport(text);
  return (
    <p className="flex flex-col rounded-lg frame bg-panel px-4 py-3">
      <span className="font-medium">{title}</span>
      <span className="text-sm text-muted">{ending}</span>
    </p>
  );
}

function Fold({ label, text, tone, detail, after, children }: { label: string; text?: string; detail?: string; tone: Tone; after?: ReactNode; children?: ReactNode }) {
  const [open, setOpen] = useState(false);
  const body = children ?? (text ? <p className="text-sm text-muted whitespace-pre-wrap wrap-anywhere selectable">{text}</p> : null);
  return (
    <div className="flex flex-col gap-2">
      <div className="rounded-md bg-panel frame">
        <button aria-expanded={open} disabled={!body} className="flex items-center gap-2 w-full min-h-11 px-3 py-2 text-sm text-left" onClick={() => setOpen(!open)}>
          <Dot tone={tone} />
          <span className="flex-1 min-w-0 truncate">
            <span className="font-medium">{label}</span>
            {detail && <span className="text-muted"> {detail}</span>}
          </span>
          {body && <Chevron open={open} />}
        </button>
        {open && <div className="flex flex-col gap-3 px-3 pb-3">{body}</div>}
      </div>
      {after}
    </div>
  );
}

/** « 6 étapes, 3 fichiers lus, 2 commandes » ; pendant le tour, ce qui tourne. */
function Steps({ blocks, live, load }: { blocks: Block[]; live: boolean; load: (name: string) => Promise<ArrayBuffer> }) {
  const tools = blocks.filter((b) => b.kind === "tool");
  const running = live ? tools.filter((t) => t.status === "running").at(-1) : undefined;
  const one = running ?? (tools.length === 1 ? tools[0] : null);
  const [label, ...rest] = one ? doingLine(one.name, one.args).split(" : ") : [`${tools.length} étapes`, toolsLabel(tools)];
  // Une étape en échec au milieu a souvent été reprise : seule la dernière compte.
  const last = tools.at(-1);
  const refused = last?.permission?.resolved === false;
  const tone: Tone = running ? "live" : refused ? "quiet" : last?.status === "error" ? "bad" : last?.status === "running" ? "quiet" : "ok";
  const images = tools.flatMap((t) => t.images);
  return (
    <Fold label={label} detail={rest.join(" : ")} tone={tone} after={images.map((name) => <Picture key={name} name={name} load={load} />)}>
      {blocks.map((b, i) =>
        b.kind === "tool" ? (
          <Step key={b.id} tool={b} />
        ) : b.kind === "assistant" && b.text.trim() ? (
          <p key={i} className="text-sm text-muted wrap-anywhere">
            {b.text.trim()}
          </p>
        ) : null,
      )}
    </Fold>
  );
}

/** Dernières lignes de la sortie d'une commande. */
const OUTPUT = 12;

function Step({ tool }: { tool: ToolBlock }) {
  const refused = tool.permission?.resolved === false;
  const output = tool.name === "bash" || tool.isError ? (tool.result ?? "").trim().split("\n").slice(-OUTPUT).join("\n") : "";
  const command = tool.name === "bash" ? str(parseArgs(tool.args).command) : null;
  return (
    <div className="flex flex-col gap-1 text-xs leading-5 selectable">
      <span className={`font-mono wrap-anywhere whitespace-pre-wrap ${refused ? "line-through text-faint" : ""}`}>{command ? `$ ${command}` : doingLine(tool.name, tool.args)}</span>
      {refused ? (
        <span className="text-muted">Tu as refusé.</span>
      ) : (
        output && <pre className={`font-mono whitespace-pre-wrap wrap-anywhere ${tool.isError ? "text-bad" : "text-muted"}`}>{output}</pre>
      )}
    </div>
  );
}

const PHASE: Record<Activity["phase"], string> = { prompt: "Lit la conversation", thinking: "Réfléchit", writing: "Écrit", tool: "", compacting: "Résume la conversation" };

function Doing({ activity: { phase, progress }, live }: { activity: Activity; live: boolean }) {
  const toRead = progress ? progress.total - progress.cache : 0;
  const part = phase === "prompt" && progress && toRead > 0 ? ` (${Math.round((Math.max(progress.processed - progress.cache, 0) / toRead) * 100)} %)` : "";
  return (
    <p role="status" className="flex items-center gap-2 px-1 text-sm text-muted">
      <Dot tone={live ? "live" : "quiet"} />
      {PHASE[phase]}
      {part}
    </p>
  );
}

/** Une image du fil, demandée au Mac quand elle s'affiche. Un relais y met parfois deux secondes. */
function Picture({ name, load }: { name: string; load: (name: string) => Promise<ArrayBuffer> }) {
  const url = useImage(name, load);
  const [zoom, setZoom] = useState(false);
  if (url === false) return <p className="px-1 text-sm text-muted">Image restée sur le Mac.</p>;
  if (!url) return <div className="h-40 w-full rounded-md frame bg-panel" aria-label="Image en cours de lecture" />;
  return (
    <>
      <button className="rounded-md frame overflow-hidden" aria-label="Agrandir l'image" onClick={() => setZoom(true)}>
        <img src={url} alt="" className="block w-full max-h-80 object-contain bg-panel" />
      </button>
      {zoom && (
        <button className="fixed inset-0 z-30 overflow-auto bg-black" aria-label="Fermer l'image" onClick={() => setZoom(false)}>
          <img src={url} alt="Image de la conversation" className="block m-auto max-w-none w-[200vw]" />
        </button>
      )}
    </>
  );
}
