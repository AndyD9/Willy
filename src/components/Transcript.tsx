// Le fil d'une session : blocs regroupés par auteur, actions successives réunies en une ligne,
// étapes d'un tour fini repliées avant sa réponse.
// Les morceaux (outils, messages, Markdown, autorisations) sont dans transcript/.
import { groupBlocks, type Block, type ToolBlock } from "../blocks";
import { BotHeader, BlockView } from "./transcript/Messages";
import { clusterActions, splitBrief, splitTurn } from "./transcript/steps";
import { ActionsLine, StepsLine } from "./transcript/ActionLines";
import { BriefLead, ChangesCard } from "./transcript/TurnSummary";

export type Item = { block: Block; key: string | number };

function Rows({ items, isLast }: { items: Item[]; isLast?: (b: Block) => boolean }) {
  return (
    <>
      {clusterActions(items).map((r) =>
        r.kind === "actions" ? (
          <ActionsLine key={r.key} items={r.items} thinking={r.thinking} />
        ) : (
          <BlockView key={r.item.key} block={r.item.block} last={isLast?.(r.item.block)} reasoning={r.item.reasoning} />
        ),
      )}
    </>
  );
}

/** Les étapes d'un tour fini. Sans phrase ni sous-agent entre elles, leur seule ligne d'actions suffit. */
function Steps({ items, tools }: { items: Item[]; tools: ToolBlock[] }) {
  if (clusterActions(items).length === 1) return <Rows items={items} />;
  return (
    <StepsLine tools={tools}>
      <Rows items={items} />
    </StepsLine>
  );
}

/**
 * Les réponses d'un auteur entre deux messages. Une fois le tour fini, ses étapes se replient ; la
 * réponse finale s'ouvre sur son « En bref » (s'il y en a un), et les fichiers modifiés viennent sous elle.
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
      {steps.length > 0 && <Steps items={steps} tools={tools} />}
      {brief && <BriefLead title={brief.title} detail={brief.detail} />}
      <Rows items={visible} isLast={(b) => isLast(b === rest && answer ? answer : b)} />
      {steps.length > 0 && <ChangesCard tools={tools} />}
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
      <div className="space-y-3 text-sm">
        <Rows items={blocks.map((block, i) => ({ block, key: block.kind === "tool" ? block.id : i }))} />
      </div>
    );

  const groups = groupBlocks(blocks);
  return (
    <div className="space-y-6">
      {groups.map((g, i) =>
        g.kind === "bot" ? (
          <div key={g.items[0].key} className="space-y-2">
            <BotHeader bot={g.bot} />
            <div className="pl-10 space-y-3">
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
