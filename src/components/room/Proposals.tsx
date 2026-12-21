// Dans le salon : une session proposée par un bot (une carte, puis une ligne une fois le choix fait), et
// les nouvelles d'une session qui a fini.
import { useContext, useRef, useState, type ReactNode } from "react";
import type { Proposal } from "../../api";
import { proposedBy, readReport, waitsFor, type ToolBlock } from "../../blocks";
import { READ_MS } from "../../hooks/useShortcuts";
import { BotTile, useSpeakerOf } from "../../speaker";
import { Dots } from "../Dots";
import { ArrowRight, Branch, Chat, Check, Cross, Eye, Keyboard, Spinner } from "../icons";
import { Actions, type RoomActions } from "../transcript/actions";
import { Markdown } from "../transcript/Markdown";
import { parseArgs, str } from "../transcript/tools";

/** Une demande plus longue est coupée dans sa carte, jusqu'au clic. */
const LONG = { chars: 280, lines: 4 };

/** La session que cet appel d'outil propose : à décider, lancée ou ignorée. */
export function ProposalCard({ tool }: { tool: ToolBlock }) {
  const { room } = useContext(Actions);
  const proposal = room?.proposals.find((p) => p.id === proposedBy(tool));
  if (!room || !proposal) return <Said>Session proposée : {str(parseArgs(tool.args).title)}</Said>;
  if (proposal.state === "ignored") return <Said>Session ignorée : {proposal.title}</Said>;
  if (proposal.state === "launched") return <Launched proposal={proposal} room={room} />;
  return <Offer proposal={proposal} why={waitsFor(tool, room.isolated)} room={room} />;
}

const Said = ({ children }: { children: ReactNode }) => <p className="text-sm text-muted">{children}</p>;

/** Arrondi `xl` : boutons `md`, à 8 px du bord. */
function Offer({ proposal: p, why, room }: { proposal: Proposal; why: string | null; room: RoomActions }) {
  const [whole, setWhole] = useState(false);
  // La carte arrive juste au-dessus de la zone de saisie, là où l'on s'apprête à cliquer.
  const since = useRef(performance.now());
  const long = p.task.length > LONG.chars || p.task.trim().split("\n").length > LONG.lines;
  const launching = room.launching === p.id;
  return (
    <div className="card flex flex-col gap-2 p-2">
      <div className="flex flex-col gap-3 p-2">
        <div className="label">Session proposée</div>
        <div className="flex flex-col items-start gap-1">
          <div className="text-base font-semibold">{p.title}</div>
          <div className={`md text-sm text-muted selectable ${long && !whole ? "line-clamp-4" : ""}`}>
            <Markdown text={p.task.trim()} />
          </div>
          {long && (
            <button className="text-xs text-muted underline underline-offset-4 hover:text-fg" aria-expanded={whole} onClick={() => setWhole(!whole)}>
              {whole ? "Réduire" : "Lire toute la demande"}
            </button>
          )}
        </div>
        <div className="flex flex-wrap gap-x-6 gap-y-2 text-xs text-muted">
          <Part icon={<Keyboard />} bot={p.lead} does="écrit" />
          {p.reviewers.map((bot) => (
            <Part key={bot} icon={<Eye />} bot={bot} does="relit" />
          ))}
          {room.isolated && (
            <span className="flex items-center gap-2 h-6">
              <Branch /> Sur sa propre branche
            </span>
          )}
        </div>
        {why && <p className="text-xs text-muted">{why}</p>}
      </div>
      <div className="flex flex-wrap gap-2">
        <button className="btn btn-primary" disabled={room.launching !== null} onClick={() => performance.now() - since.current >= READ_MS && room.onLaunch(p)}>
          {launching && <Spinner />} Lancer la session
        </button>
        <button className="btn" disabled={launching} onClick={() => room.onEdit(p)}>
          Modifier
        </button>
        <button className="btn btn-ghost" disabled={launching} onClick={() => room.onIgnore(p)}>
          Ignorer
        </button>
      </div>
    </div>
  );
}

/** Ce que fera un bot dans la session : « Léza écrit ». */
function Part({ icon, bot, does }: { icon: ReactNode; bot: string; does: string }) {
  const { name, face } = useSpeakerOf(bot);
  return (
    <span className="flex items-center gap-2">
      {icon} {face && <BotTile face={face} size="sm" />} {name} {does}
    </span>
  );
}

/** La session lancée, tant qu'elle travaille ; ensuite, ce sont les nouvelles plus bas dans le fil qui comptent. */
function Launched({ proposal: p, room }: { proposal: Proposal; room: RoomActions }) {
  const lead = useSpeakerOf(p.lead).name;
  const tone = p.session && (room.waiting.has(p.session) ? "waiting" : room.running.has(p.session) ? "working" : null);
  if (!p.session || (!tone && p.outcome)) return <Said>Session lancée : {p.title}</Said>;
  return (
    <SessionRow
      tile={tone ? <Dots size="small" tone={tone} /> : <Chat />}
      tone=""
      title={p.title}
      line={`${tone === "waiting" ? "Attend ton accord" : tone ? "En cours" : "Lancée"} · ${lead} écrit`}
      session={p.session}
      room={room}
    />
  );
}

/** Des nouvelles d'une session : son titre et comment elle a fini. Ce que chacun a répondu est pour les bots, qui n'y étaient pas. */
export function ReportRow({ proposal, text }: { proposal: string; text: string }) {
  const { room } = useContext(Actions);
  const { title, ending, done } = readReport(text);
  return (
    <SessionRow
      tile={done ? <Check /> : <Cross />}
      tone={done ? "tile-g" : "pill-r"}
      title={title}
      line={ending}
      session={room?.proposals.find((p) => p.id === proposal)?.session ?? null}
      room={room}
    />
  );
}

/** Une session sur une ligne, qui l'ouvre tant qu'elle existe. */
function SessionRow({ tile, tone, title, line, session, room }: { tile: ReactNode; tone: string; title: string; line: string; session: string | null; room?: RoomActions }) {
  const open = session && room ? () => room.onOpen(session) : undefined;
  return (
    <button
      className="w-full flex items-center gap-3 px-3 py-2 rounded-lg frame bg-panel text-left enabled:hover:bg-hover"
      disabled={!open}
      title={open && "Ouvrir la session"}
      onClick={open}
    >
      <span className={`tile size-8 rounded-sm ${tone}`}>{tile}</span>
      <span className="flex-1 min-w-0">
        <span className="block text-sm font-medium truncate">{title}</span>
        <span className="block text-xs text-muted truncate">{line}</span>
      </span>
      {open && <ArrowRight className="text-faint" />}
    </button>
  );
}

