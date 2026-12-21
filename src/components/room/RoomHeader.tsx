import type { Bot, Project } from "../../api";
import { Refresh, Star } from "../icons";
import { HeaderMenu, ProjectTag, Tag } from "../SessionHeader";

/** En-tête du salon : son dossier, son superviseur, et de quoi le vider. Pas de branche, de modifications ni de terminal : on y discute. */
export function RoomHeader({ project, dot, overseer, onReset }: { project: Project; dot: string; overseer?: Bot; onReset: () => void }) {
  return (
    <header data-tauri-drag-region className="shrink-0 flex items-center gap-3 min-h-14 p-2 pl-6 rule-b">
      <div data-tauri-drag-region className="@container flex-1 min-w-0 flex items-center gap-3">
        <h1 className="text-base font-semibold">Salon</h1>
        <ProjectTag project={project} dot={dot} />
        {overseer && (
          <Tag title={`${overseer.name} lance des sessions sans t'attendre, et suit leur travail`}>
            <Star className="shrink-0" />
            <span className="truncate normal-case">{overseer.name} supervise</span>
          </Tag>
        )}
      </div>
      <HeaderMenu>{(item) => item(<Refresh />, "Repartir de zéro…", onReset)}</HeaderMenu>
    </header>
  );
}
