// Ce que propose « @ » dans la zone de saisie : les bots de la conversation, les connecteurs MCP du
// projet, puis ses fichiers.
import type { MenuItem } from "../composerMenu";
import type { MentionChoice } from "../mentions";
import { BotTile } from "../speaker";
import { FileIcon, Folder, Plus } from "./icons";

export const FileOrFolder = ({ path, className }: { path: string; className?: string }) => (path.endsWith("/") ? <Folder className={className} /> : <FileIcon className={className} />);

/** Première phrase d'une fiche, pour rappeler à qui on s'adresse. */
const gist = (card: string) => /^[^.\n]*/.exec(card.trim())![0];

/** Le champ garde le curseur : c'est lui qui désigne la ligne choisie aux lecteurs d'écran. */
export const MENTION_MENU = "mentions";
export const mentionOption = (i: number) => `${MENTION_MENU}-${i}`;

export function MentionMenu({ bots, connectors, files, selected, onSelect, onPick }: {
  bots: MentionChoice[];
  connectors: MenuItem[];
  files: string[];
  /** Le choix en surbrillance : les bots, les connecteurs, puis les fichiers. */
  selected: number;
  onSelect: (i: number) => void;
  onPick: (i: number) => void;
}) {
  const option = (i: number) => ({
    id: mentionOption(i),
    role: "option",
    "aria-selected": i === selected,
    onMouseEnter: () => onSelect(i),
    onMouseDown: (e: React.MouseEvent) => {
      // Le champ garde le curseur.
      e.preventDefault();
      onPick(i);
    },
  });
  const tone = (i: number) => (i === selected ? "bg-hover text-fg" : "text-muted");
  return (
    <div id={MENTION_MENU} role="listbox" aria-label="Bots, connecteurs et fichiers" className="menu over-composer inset-x-0 max-h-96 overflow-auto">
      {bots.length > 0 && <div className="label px-3 pt-2 pb-1">Bots</div>}
      {bots.map((c, i) => (
        <button key={c.name} {...option(i)} className={`w-full flex items-center gap-3 h-10 px-2 rounded-sm text-left ${tone(i)}`}>
          {c.bot ? <BotTile face={c.bot} size="sm" /> : <span className="flex items-center justify-center size-6 shrink-0 rounded-sm bg-raised font-mono text-xs">@</span>}
          <span className="text-sm font-medium text-fg">{c.name}</span>
          <span className="flex-1 min-w-0 truncate text-xs">{c.bot ? gist(c.bot.card) : "Tous répondent, l'un après l'autre"}</span>
          {c.absent && (
            <span className="flex items-center gap-1 pr-1 text-xs">
              <Plus className="size-3" /> Inviter
            </span>
          )}
        </button>
      ))}
      {connectors.length > 0 && (
        <>
          {bots.length > 0 && <div className="sep" />}
          <div className="label px-3 pt-1 pb-1">Connecteurs</div>
        </>
      )}
      {connectors.map((c, n) => (
        <button key={c.label} {...option(bots.length + n)} className={`w-full flex items-center gap-3 px-3 h-8 rounded-sm text-left text-xs ${tone(bots.length + n)}`}>
          <span className="font-mono text-fg shrink-0">{c.label}</span>
          <span className="truncate">{c.hint}</span>
        </button>
      ))}
      {bots.length + connectors.length > 0 && files.length > 0 && (
        <>
          <div className="sep" />
          <div className="label px-3 pt-1 pb-1">Fichiers</div>
        </>
      )}
      {files.map((path, n) => (
        <button key={path} {...option(bots.length + connectors.length + n)} className={`w-full flex items-center gap-2 px-3 h-8 rounded-sm text-left text-xs font-mono ${tone(bots.length + connectors.length + n)}`}>
          <FileOrFolder path={path} />
          <span className="truncate">{path}</span>
        </button>
      ))}
    </div>
  );
}
