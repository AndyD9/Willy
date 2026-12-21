import { leadName } from "../../bots";
import { authorOf } from "../../blocks";
import { useStickToBottom } from "../../hooks/useStickToBottom";
import { lazyNamed } from "../../lazy";
import { Branch, Columns, ListCheck, Search } from "../icons";
import { RoomHeader } from "../room/RoomHeader";
import { MachineBar, type Machine } from "../machine/MachineBar";
import { PaneHeader, SessionHeader } from "../SessionHeader";
import { SessionStart, type StartAction } from "../Welcome";
import { COLUMN, type SessionProps } from "./props";
import { SessionInput } from "./SessionInput";
import { Thread } from "./Thread";

const AgentTerminal = lazyNamed(() => import("../AgentTerminal").then((m) => m.AgentTerminal));

/** Sessions du même dossier proposées sous une session vide. */
const RECENT = 4;

/** L'écran de la session ouverte : en-tête, fil (ou terminal de l'agent CLI) et zone de saisie. */
export function SessionPane(p: SessionProps & { machine: Machine }) {
  const { open, agents, engine } = p;
  const { session, view, lead, agent } = open;
  const scroll = useStickToBottom(session.id);
  return (
    <>
      <Header {...p} />
      <div className="flex-1 min-h-0 flex flex-col">
        {agent && open.inTerminal ? (
          <AgentTerminal
            session={session}
            bot={lead}
            name={open.ai}
            started={lead ? view.blocks.some((b) => authorOf(b) === lead.id) : session.agent_started}
            status={agents.status[session.id]}
            onStarted={() => {
              p.refreshSessions(session.project_id);
              p.refreshChanges(session.id);
            }}
            onBackToChat={lead ? () => engine.setInTerminal(session.id, false) : undefined}
          />
        ) : (
          <>
            <Thread {...p} scroll={scroll} />
            <SessionInput {...p} />
            {open.empty && (
              <div className="flex-1 min-h-0 overflow-y-scroll">
                <div className={`${COLUMN} min-h-full pb-4 flex flex-col`}>
                  <SessionStart
                    actions={startActions(p)}
                    recent={(open.room ? [] : (p.sessions[session.project_id] ?? []))
                      .filter((s) => s.id !== session.id)
                      .sort((a, b) => b.updated_at - a.updated_at)
                      .slice(0, RECENT)}
                    leadOf={(s) => (open.chat ? "Willy" : leadName(s, p.server.settings?.bots ?? [], agents.agents))}
                    onSelectSession={p.selectSession}
                    chat={open.chat}
                  />
                </div>
              </div>
            )}
          </>
        )}
      </div>
    </>
  );
}

function Header({ open, speakers, machine, lead, changes, panels, nav, dot, terminalToggle, onRename, onResetRoom, onKeepLoose }: SessionProps & { machine: Machine }) {
  const { session, project } = open;
  if (open.chat)
    return (
      <>
        <PaneHeader title={session.title} />
        {/* La machine sur sa ligne : le titre garde sa place. */}
        {machine.status && (
          <div className="shrink-0 flex items-center px-4 py-2 rule-b">
            <MachineBar status={machine.status} stats={machine.stats} onOpenSettings={nav.openSettings} />
          </div>
        )}
      </>
    );
  if (open.room) return <RoomHeader project={project} dot={dot} overseer={speakers.overseer} onReset={onResetRoom} />;
  return (
    <SessionHeader
      onBack={session.asked_in ? () => nav.openRoom(session.project_id) : undefined}
      actions={terminalToggle}
      dot={dot}
      session={session}
      project={project}
      changes={changes}
      lead={lead}
      ai={open.ai || "aucun modèle"}
      showCanvas={panels.showCanvas}
      showPanel={panels.showPanel}
      compared={open.batch.length}
      onCompare={() => panels.openDialog("compare")}
      onOpenChanges={() => panels.openDialog("changes")}
      onOpenDocs={() => panels.openDialog("docs")}
      onToggleCanvas={panels.toggleCanvas}
      onTogglePanel={panels.togglePanel}
      onRename={() => onRename(session.id)}
      onKeep={project.loose ? onKeepLoose : undefined}
    />
  );
}

/** Raccourcis d'une session de code encore vide. */
function startActions({ open, composer, panels, newSession }: SessionProps): StartAction[] {
  const { project } = open;
  if (open.chat || open.room) return [];
  const actions: StartAction[] = [];
  if (!open.agent) actions.push({ label: "/plan", icon: <ListCheck />, mono: true, run: () => composer.fill("/plan ") });
  if (open.canCompare) actions.push({ label: "Comparer des bots", icon: <Columns />, run: () => panels.openDialog("bots") });
  if (project.is_git) actions.push({ label: "Session isolée", icon: <Branch />, run: () => newSession(project.id, true) });
  actions.push({ label: "Chercher", icon: <Search />, run: () => panels.setPalette(true) });
  return actions;
}
