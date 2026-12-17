import type { ReactNode } from "react";
import type { Project } from "../../api";
import { Refresh } from "../icons";
import { HeaderMenu, ProjectTag } from "../SessionHeader";

/** En-tête du salon : son dossier, et de quoi le vider. Pas de branche, de modifications ni de terminal : on y discute. */
export function RoomHeader({ before, project, dot, onReset }: { before?: ReactNode; project: Project; dot: string; onReset: () => void }) {
  return (
    <header data-tauri-drag-region className="shrink-0 flex items-center gap-3 min-h-14 p-2 rule-b">
      {before}
      <div data-tauri-drag-region className="@container flex-1 min-w-0 flex items-center gap-3">
        <h1 className="text-base font-semibold">Salon</h1>
        <ProjectTag project={project} dot={dot} />
      </div>
      <HeaderMenu>{(item) => item(<Refresh />, "Repartir de zéro…", onReset)}</HeaderMenu>
    </header>
  );
}
