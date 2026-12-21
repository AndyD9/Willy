// Une conversation : son fil en direct, ce qu'elle attend, et de quoi lui répondre.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ArrowUp, Chevron, Stop } from "../../src/components/icons";
import { usedToday, wakeLabel } from "../../src/components/objectives/objectivesApi";
import { changeTotals } from "../../src/diff";
import { useStickToBottom } from "../../src/hooks/useStickToBottom";
import type { Phone } from "./state";
import { Thread } from "./Thread";
import { AskButtons, AskDetail, askPlace, Header } from "./ui";
import { askWords, type Ask } from "./words";

export function Talk({ phone, id, onBack, onDiff }: { phone: Phone; id: string; onBack: () => void; onDiff: () => void }) {
  const session = phone.session(id);
  const view = phone.views.get(id);
  const objective = phone.objective(id);
  const { assistant, projects } = phone.known;
  const [ask] = phone.asksOf(id);
  const [denied, setDenied] = useState(false);
  const { scroller, onScroll } = useStickToBottom(id);
  const place = objective ? "Objectif de l'Assistant" : session?.project_id === assistant?.id ? "Assistant" : (projects.find((p) => p.id === session?.project_id)?.name ?? "");
  const unsent = phone.unsent.filter((m) => m.session === id);

  return (
    <>
      <Header title={session?.title ?? "Conversation"} sub={place} back="Retour" onBack={onBack} surface="bg-bg">
        {view?.running && (
          <button className="tap tap-sm pl-3 mr-2" disabled={!phone.linked} onClick={() => phone.stop(id)}>
            <Stop className="size-5" />
            Arrêter
          </button>
        )}
      </Header>
      <ChangesRow phone={phone} id={id} onOpen={onDiff} />
      {objective && objective.state !== "done" && (
        <div className="flex items-center gap-3 bg-bg py-3 px-4 rule-t">
          <div className="flex flex-1 flex-col gap-1 min-w-0">
            <span className="text-sm font-medium">{wakeLabel(objective)}</span>
            <span className="text-xs text-muted">
              {usedToday(objective)} min sur {objective.budget_minutes} utilisées aujourd'hui
            </span>
            <span aria-hidden="true" className="h-1 rounded-full bg-raised overflow-hidden">
              <span className="block h-full bg-accent" style={{ width: `${Math.min((usedToday(objective) / objective.budget_minutes) * 100, 100)}%` }} />
            </span>
          </div>
          <button className="tap tap-sm" disabled={!phone.linked} onClick={() => phone.setObjective(id, objective.state === "active" ? "paused" : "active")}>
            {objective.state === "active" ? "Pause" : "Reprendre"}
          </button>
        </div>
      )}
      <main ref={scroller} onScroll={onScroll} className="flex-1 min-h-0 overflow-y-auto overflow-x-hidden bg-bg rule-t">
        <div className="flex flex-col gap-4 p-4">
          {phone.unreadable ? (
            <p className="px-1 text-muted">Conversation illisible : {phone.unreadable}</p>
          ) : view ? (
            <Thread phone={phone} view={view} session={id} unsent={unsent} />
          ) : (
            <p className="px-1 text-muted">{phone.linked ? "Lecture de la conversation…" : "Cette conversation se lit sur le Mac, qui ne répond pas."}</p>
          )}
        </div>
      </main>
      {ask ? (
        <AskDock key={ask.id} phone={phone} ask={ask} onDenied={() => setDenied(true)} />
      ) : (
        <Composer
          session={id}
          placeholder={denied ? "Dis-lui quoi faire à la place" : objective ? "Réponds à Willy" : "Écris à Willy"}
          focus={denied}
          takeBack={() => phone.takeBack(id)}
          onSend={(text) => {
            setDenied(false);
            phone.send(id, text);
          }}
        />
      )}
    </>
  );
}

function ChangesRow({ phone, id, onOpen }: { phone: Phone; id: string; onOpen: () => void }) {
  const { files, added, removed } = changeTotals(phone.changes.get(id));
  if (files === 0) return null;
  return (
    <button className="flex items-center gap-3 min-h-11 bg-bg px-4 text-sm text-left rule-t disabled:opacity-50" disabled={!phone.linked} onClick={onOpen}>
      <span className="flex-1 font-medium">{files === 1 ? "1 fichier modifié" : `${files} fichiers modifiés`}</span>
      <span className="font-mono text-xs">
        <span className="text-ok">+{added}</span> <span className="text-bad">−{removed}</span>
      </span>
      <Chevron />
    </button>
  );
}

/** La demande d'accord, à la place de la saisie : il n'y a rien d'autre à faire d'abord. */
function AskDock({ phone, ask, onDenied }: { phone: Phone; ask: Ask; onDenied: () => void }) {
  const place = askPlace(phone, ask);
  const box = useRef<HTMLDivElement>(null);
  // Tant que la fin n'a pas été vue, la demande n'a pas été lue.
  const [read, setRead] = useState(false);
  const look = () => {
    const el = box.current;
    if (el && el.scrollTop + el.clientHeight >= el.scrollHeight - 4) setRead(true);
  };
  useLayoutEffect(look, []);
  return (
    <div className="bg-bg px-2 pb-safe">
      <section aria-label="Demande d'accord" className="ask flex flex-col gap-2">
        <div className="px-2 py-1">
          <h2 className="font-semibold wrap-anywhere">{askWords(ask).full}</h2>
          <p className="text-sm text-muted">
            Sur {phone.macName}
            {place && `, ${place}`}
          </p>
        </div>
        <div ref={box} onScroll={look} className="max-h-48 overflow-y-auto rounded-md">
          <AskDetail ask={ask} />
        </div>
        {!read && (
          <button className="tap tap-sm" onClick={() => box.current?.scrollBy({ top: box.current.clientHeight - 24, behavior: "smooth" })}>
            <Chevron className="size-5 rotate-90" />
            Lis la suite pour pouvoir autoriser
          </button>
        )}
        {!phone.linked && <p className="px-2 text-sm text-muted">Le Mac ne répond pas : un accord ne se donne qu'en direct.</p>}
        <AskButtons phone={phone} ask={ask} onDenied={onDenied} tall unread={!read} />
      </section>
    </div>
  );
}

/** Ce qui s'écrit, par conversation : une demande d'accord prend la place du champ, et on peut partir et revenir. */
const drafts = new Map<string, string>();

function Composer({ session, placeholder, focus, takeBack, onSend }: { session: string; placeholder: string; focus: boolean; takeBack: () => string; onSend: (text: string) => void }) {
  const [text, setText] = useState(() => drafts.get(session) ?? "");
  useEffect(() => void drafts.set(session, text), [session, text]);
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (focus) field.current?.focus();
  }, [focus]);
  // Un message que le Mac a refusé revient ici, avant ce qui est en train de s'écrire.
  useEffect(() => {
    const back = takeBack();
    if (back) setText((now) => [back, now].filter(Boolean).join("\n\n"));
  });
  // Le champ grandit avec le texte, jusqu'à quelques lignes.
  useEffect(() => {
    const el = field.current;
    if (!el) return;
    el.style.height = "";
    el.style.height = `${el.scrollHeight}px`;
  }, [text]);
  const ready = text.trim().length > 0;
  return (
    <div className="bg-bg px-4 pt-2 pb-safe">
      <div className="flex items-end gap-1 rounded-group p-1 frame frame-line-strong">
        <textarea
          ref={field}
          data-composer
          rows={1}
          aria-label="Message à Willy"
          className="flex-1 min-w-0 max-h-40 py-2 px-3 bg-transparent resize-none min-h-11 content-center"
          placeholder={placeholder}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
        <button
          className="square bg-fg text-bg"
          aria-label="Envoyer"
          disabled={!ready}
          onClick={() => {
            onSend(text.trim());
            setText("");
          }}
        >
          <ArrowUp className="size-5" />
        </button>
      </div>
    </div>
  );
}
