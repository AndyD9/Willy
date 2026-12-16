import type { ReactNode } from "react";
import type { Navigation } from "../hooks/useNavigation";
import { Plus } from "./icons";
import type { Objective } from "./objectives/objectivesApi";
import { PaneHeader } from "./SessionHeader";
import { AssistantWelcome } from "./Welcome";

interface Props {
  nav: Navigation;
  listToggle: ReactNode;
  model: string | undefined;
  objectives: Objective[];
  onNewObjective: () => void;
}

/** À la place de la session quand aucune n'est ouverte. */
export function NoSession({ nav, listToggle, model, objectives, onNewObjective }: Props) {
  if (nav.space === "assistant")
    return (
      <div className="flex-1 min-h-0 flex flex-col">
        <PaneHeader lead={listToggle} title="Assistant" />
        <AssistantWelcome
          model={model}
          onNewChat={nav.newChat}
          onNewObjective={onNewObjective}
          objectives={objectives}
          onOpenObjective={nav.openObjective}
        />
      </div>
    );
  return (
    <div className="flex-1 min-h-0 flex flex-col">
      <PaneHeader lead={listToggle} title={nav.folderName ?? "Sessions"} />
      <div className="flex-1 min-h-0 flex flex-col items-center justify-center gap-4 p-8 text-center">
        <div className="brand size-12 rounded-lg text-xl">W</div>
        <div>
          <h2 className="text-lg font-semibold tracking-tight">Aucune session ouverte</h2>
          <p className="mt-1 text-sm text-muted">Choisis-en une dans la liste, ou commence-en une nouvelle.</p>
        </div>
        <button className="btn btn-primary" onClick={nav.openNewSession}>
          <Plus /> Nouvelle session{nav.folderName && ` dans ${nav.folderName}`}
        </button>
      </div>
    </div>
  );
}
