// Le fil d'une session : blocs regroupés par auteur, lectures successives résumées en une ligne,
// étapes d'un tour fini repliées sous sa réponse.
// Les morceaux (outils, messages, Markdown, autorisations) sont dans transcript/.
import { groupBlocks, type Block, type ToolBlock } from "../blocks";
import { ListCheck } from "./icons";
import { AgentHeader, BlockView } from "./transcript/Messages";
import { attachReasoning, splitBrief, splitTurn } from "./transcript/steps";
import { Fold, ReadGroup } from "./transcript/ToolCard";
import { ToolImages } from "./transcript/ToolImages";
import { BriefLead, ChangesCard, FilesRead } from "./transcript/TurnSummary";
import { READ_TOOLS } from "./transcript/tools";

/** `reasoning` : réflexion sans texte qui précédait ce bloc (un outil), rattachée à lui. */
export type Item = { block: Block; key: string | number; reasoning?: string };
type Row = { kind: "one"; item: Item } | { kind: "reads"; items: Item[] };

function clusterReads(items: Item[]): Row[] {
  const rows: Row[] = [];
  let buf: Item[] = [];
  const flush = () => {
    if (buf.length >= 2) rows.push({ kind: "reads", items: buf });
    else for (const item of buf) rows.push({ kind: "one", item });
    buf = [];
  };
  for (const item of attachReasoning(items)) {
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
          <BlockView key={r.item.key} block={r.item.block} last={isLast?.(r.item.block)} reasoning={r.item.reasoning} />
        ),
      )}
    </>
  );
}

/** « 9 étapes · 6 commandes, 2 fichiers lus » : les étapes d'un tour fini, dépliables. Leurs images restent visibles. */
function StepsFold({ items }: { items: Item[] }) {
  const tools = items.map((i) => i.block).filter((b): b is ToolBlock => b.kind === "tool");
  return (
    <Fold
      icon={<ListCheck />}
      label={`${tools.length} étape${tools.length > 1 ? "s" : ""}`}
      tools={tools}
      closed={<ToolImages names={tools.flatMap((t) => t.images)} />}
    >
      <Rows items={items} />
    </Fold>
  );
}

/**
 * Les réponses d'un auteur entre deux messages. Une fois le tour fini, ses étapes se replient ; la
 * réponse finale s'ouvre sur son « En bref » (s'il y en a un), et les fichiers modifiés puis lus
 * viennent sous elle.
 */
function Turn({ items, live, isLast }: { items: Item[]; live: boolean; isLast: (b: Block) => boolean }) {
  if (live) return <Rows items={items} isLast={isLast} />;
  const { steps, shown } = splitTurn(items);
  const at = shown.findIndex((i) => i.block.kind === "assistant");
  const answer = shown[at]?.block;
  const brief = answer?.kind === "assistant" ? splitBrief(answer.text) : null;
  // La réponse s'affiche sans son « En bref », repris dans la carte ; `isLast` la reconnaît toujours.
  const rest = brief && answer?.kind === "assistant" ? { ...answer, text: brief.rest } : null;
  const visible = rest ? shown.flatMap((i, n) => (n !== at ? [i] : rest.text ? [{ ...i, block: rest }] : [])) : shown;
  const tools = steps.map((i) => i.block).filter((b): b is ToolBlock => b.kind === "tool");
  return (
    <>
      {steps.length > 0 && <StepsFold items={steps} />}
      {brief && <BriefLead title={brief.title} detail={brief.detail} />}
      <Rows items={visible} isLast={(b) => isLast(b === rest && answer ? answer : b)} />
      {steps.length > 0 && <ChangesCard tools={tools} />}
      {steps.length > 0 && <FilesRead tools={tools} />}
    </>
  );
}

/** `running` : un tour est en cours, ses étapes restent dépliées jusqu'à sa fin. */
export function BlockList({ blocks, nested, running }: { blocks: Block[]; nested?: boolean; running?: boolean }) {
  const lastUser = nested ? null : [...blocks].reverse().find((b) => b.kind === "user");
  const lastSummary = nested ? null : [...blocks].reverse().find((b) => b.kind === "summary");
  const lastBlock = blocks.at(-1);
  const isLast = (b: Block) => (b.kind === "user" ? b === lastUser : b.kind === "summary" ? b === lastSummary : b === lastBlock);
  if (nested)
    return (
      <div className="space-y-2 text-sm">
        <Rows items={blocks.map((block, i) => ({ block, key: block.kind === "tool" ? block.id : i }))} />
      </div>
    );

  const groups = groupBlocks(blocks);
  return (
    <div className="space-y-6">
      {groups.map((g, i) =>
        g.kind === "agent" ? (
          <div key={g.items[0].key} className="space-y-2">
            <AgentHeader agent={g.agent} />
            <div className="pl-10 space-y-4">
              <Turn items={g.items} live={!!running && i === groups.length - 1} isLast={isLast} />
            </div>
          </div>
        ) : (
          <BlockView key={g.items[0].key} block={g.items[0].block} last={isLast(g.items[0].block)} />
        ),
      )}
    </div>
  );
}
