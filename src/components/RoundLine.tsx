import { Fragment } from "react";
import type { Bot } from "../api";
import type { Round } from "../blocks";
import { BotTile } from "../speaker";
import { Chevron } from "./icons";

/** Qui parle, qui suit, et combien de réponses les bots se sont déjà demandées : « Léza › Zabrico · 2 / 6 ». */
export function RoundLine({ speaking, round, botOf }: { speaking: Bot; round: Round; botOf: (id: string) => Bot }) {
  return (
    <div className="flex items-center gap-2 h-10 px-2 text-xs text-muted" role="status">
      <BotTile face={speaking} size="sm" />
      <span className="truncate">
        <span className="text-fg font-medium">{speaking.name}</span> répond
      </span>
      {round.queue.map(botOf).map((b, i) => (
        <Fragment key={b.id}>
          <Chevron className="text-faint shrink-0" />
          <BotTile face={b} size="sm" />
          <span className="truncate">
            {i === 0 && "ensuite "}
            {b.name}
          </span>
        </Fragment>
      ))}
      {round.used > 0 && (
        <span className="ml-auto font-mono text-faint whitespace-nowrap" title="Réponses que les bots se sont demandées entre eux depuis ton message, et leur plafond (Réglages, Bots)">
          {round.used} / {round.max} entre bots
        </span>
      )}
    </div>
  );
}
