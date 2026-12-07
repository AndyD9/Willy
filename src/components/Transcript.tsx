// Le fil d'une session : blocs regroupés par auteur, lectures successives résumées en une ligne.
// Les morceaux (outils, messages, Markdown, autorisations) sont dans transcript/.
import type { Block } from "../blocks";
import { AgentHeader, BlockView } from "./transcript/Messages";
import { ReadGroup } from "./transcript/ToolCard";
import { READ_TOOLS } from "./transcript/tools";

type Group = { kind: "user" | "agent" | "plain"; items: { block: Block; key: string | number }[] };

/** Regroupe les blocs consécutifs de l'agent (texte, outils, erreurs) sous un seul en-tête. */
function groupBlocks(blocks: Block[]): Group[] {
  const groups: Group[] = [];
  blocks.forEach((block, i) => {
    const kind = block.kind === "user" ? "user" : block.kind === "summary" ? "plain" : "agent";
    const key = block.kind === "tool" ? block.id : i;
    const last = groups[groups.length - 1];
    if (kind === "agent" && last?.kind === "agent") last.items.push({ block, key });
    else groups.push({ kind, items: [{ block, key }] });
  });
  return groups;
}

export type Item = { block: Block; key: string | number };
type Row = { kind: "one"; item: Item } | { kind: "reads"; items: Item[] };

function clusterReads(items: Item[]): Row[] {
  const rows: Row[] = [];
  let buf: Item[] = [];
  const flush = () => {
    if (buf.length >= 2) rows.push({ kind: "reads", items: buf });
    else for (const item of buf) rows.push({ kind: "one", item });
    buf = [];
  };
  for (const item of items) {
    const b = item.block;
    if (b.kind === "tool" && READ_TOOLS.has(b.name) && b.permission?.resolved !== null) buf.push(item);
    else {
      flush();
      rows.push({ kind: "one", item });
    }
  }
  flush();
  return rows;
}

function Rows({ items, isLast }: { items: Item[]; isLast?: (b: Block) => boolean }) {
  return (
    <>
      {clusterReads(items).map((r) =>
        r.kind === "reads" ? (
          <ReadGroup key={r.items[0].key} items={r.items} />
        ) : (
          <BlockView key={r.item.key} block={r.item.block} last={isLast?.(r.item.block)} />
        ),
      )}
    </>
  );
}

export function BlockList({ blocks, nested }: { blocks: Block[]; nested?: boolean }) {
  const lastUser = nested ? null : [...blocks].reverse().find((b) => b.kind === "user");
  const lastBlock = blocks.at(-1);
  const isLast = (b: Block) => (b.kind === "user" ? b === lastUser : b === lastBlock);
  if (nested)
    return (
      <div className="space-y-2 text-sm">
        <Rows items={blocks.map((block, i) => ({ block, key: block.kind === "tool" ? block.id : i }))} />
      </div>
    );

  return (
    <div className="space-y-6">
      {groupBlocks(blocks).map((g) =>
        g.kind === "agent" ? (
          <div key={g.items[0].key} className="space-y-2">
            <AgentHeader />
            <div className="pl-8 space-y-2">
              <Rows items={g.items} isLast={isLast} />
            </div>
          </div>
        ) : (
          <BlockView key={g.items[0].key} block={g.items[0].block} last={isLast(g.items[0].block)} />
        ),
      )}
    </div>
  );
}
