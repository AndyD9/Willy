// L'accueil : ce qui t'attend, ce qui tourne, ce qui est fini depuis ta dernière visite.
import { useEffect, useState } from "react";
import { Chevron, Plus, Stop } from "../../src/components/icons";
import { stateLabel } from "../../src/components/machine/machineApi";
import { clockOrAgo } from "../../src/time";
import type { Screen } from "./App";
import { Off } from "./icons";
import type { Phone } from "./state";
import { AskButtons, AskDetail, askLine, Dot, OpenRow, Section, Sheet, type Tone } from "./ui";
import { clock, fitsHome, headline, home, macLine, recentLine, refusalText, type Recent, type Waiting } from "./words";

export function Home({ phone, go }: { phone: Phone; go: (to: Screen) => void }) {
  const [sheet, setSheet] = useState<"mac" | "stop" | null>(null);
  const { known, status } = phone;
  const open = (id: string) => go({ at: "talk", id });
  const { waiting, running, done } = home(known.recents, known.asks, known.objectives, known.since);
  const gone = status.state === "away" || status.state === "refused";
  // Un modèle éteint ne s'annonce pas.
  useEffect(() => {
    const id = setInterval(() => phone.readMac(), 60_000);
    return () => clearInterval(id);
  }, [phone]);

  return (
    <>
      <header className="flex items-center gap-2 px-4 pb-2 pt-safe">
        <button className="flex flex-1 items-center gap-3 min-w-0 min-h-11 text-left" onClick={() => setSheet("mac")}>
          <span aria-hidden="true" className="brand size-10 rounded-md text-base">
            W
          </span>
          <span className="flex-1 min-w-0">
            <span className="block text-sm font-semibold truncate">{phone.macName}</span>
            <MacLine phone={phone} />
          </span>
        </button>
        <button className="tap tap-sm pl-3" disabled={!phone.linked} onClick={() => setSheet("stop")}>
          <Stop className="size-5" />
          Tout arrêter
        </button>
      </header>
      <main className="flex flex-1 flex-col gap-6 min-h-0 overflow-y-auto px-4 pt-4 pb-6">
        <h1 className="title px-2">{headline(waiting.length)}</h1>
        {gone && (
          <p className="flex gap-3 rounded-xl bg-bg frame frame-edge px-4 py-3 text-sm text-muted">
            <Off className="size-5" />
            <span>
              {status.state === "refused"
                ? refusalText(status.refusal)
                : `${known.seen ? `État à ${clock(known.seen)}. ` : ""}Tes messages partiront au retour du Mac. Un accord, lui, ne se donne qu'en direct.`}
            </span>
          </p>
        )}
        {status.state === "refused" && (
          <button className="tap" onClick={() => phone.forget()}>
            Relier de nouveau
          </button>
        )}
        {waiting.length > 0 && (
          <section aria-label="T'attend" className="flex flex-col gap-3">
            {waiting.map((w) => (
              <WaitingCard key={w.ask?.id ?? w.session} phone={phone} waiting={w} onOpen={() => open(w.session)} />
            ))}
          </section>
        )}
        {running.length > 0 && (
          <Section title={gone && known.seen ? `En cours à ${clock(known.seen)}` : "En cours"}>
            {running.map((r) => (
              <RecentRow key={r.session.id} recent={r} gone={gone} onOpen={() => open(r.session.id)} />
            ))}
          </Section>
        )}
        {done.length > 0 && (
          <Section title="Fini depuis ta dernière visite">
            {done.map((r) => (
              <RecentRow key={r.session.id} recent={r} gone={gone} onOpen={() => open(r.session.id)} />
            ))}
          </Section>
        )}
        <button className="flex items-center justify-between min-h-11 px-2 font-medium" onClick={() => go({ at: "all" })}>
          Toutes les conversations
          <Chevron className="size-5" />
        </button>
      </main>
      <div className="px-4 pt-2 pb-safe rule-t">
        <button className="flex items-center justify-between w-full rounded-group bg-bg frame frame-line-strong p-1 pl-4 text-faint" onClick={() => go({ at: "new" })}>
          <span className="truncate">Demande quelque chose à Willy</span>
          <span className="square bg-fg text-bg">
            <Plus className="size-5" />
          </span>
        </button>
      </div>
      {sheet === "mac" && <MacSheet phone={phone} onClose={() => setSheet(null)} />}
      {sheet === "stop" && (
        <Sheet label="Tout arrêter" onClose={() => setSheet(null)}>
          <div className="px-2 pt-3 pb-2">
            <h2 className="text-lg font-semibold">Arrêter tout ce que fait Willy ?</h2>
            <p className="pt-1 text-muted">Les conversations en cours s'arrêtent, les objectifs et la machine passent en pause. Le travail déjà fait est gardé.</p>
          </div>
          <button
            className="tap tap-ink h-14"
            onClick={() => {
              phone.stopAll();
              setSheet(null);
            }}
          >
            <Stop className="size-5" />
            Tout arrêter
          </button>
          <button className="tap" onClick={() => setSheet(null)}>
            Laisser travailler
          </button>
        </Sheet>
      )}
    </>
  );
}

function MacLine({ phone }: { phone: Phone }) {
  const { known, status } = phone;
  const { state } = status;
  const color = state === "linked" ? (known.mac && !known.mac.ready ? "text-warn" : "text-ok") : state === "connecting" ? "text-muted" : "text-bad";
  return (
    <span className={`flex items-center gap-2 text-xs ${color}`} role="status">
      <span aria-hidden="true" className="mark bg-current" />
      <span className="truncate">{macLine(status, known.mac?.ready ?? null, known.seen)}</span>
    </span>
  );
}

/** Une demande d'accord, ou la question d'un objectif. La commande trop longue se lit en entier d'abord. */
function WaitingCard({ phone, waiting: { session, ask, question }, onOpen }: { phone: Phone; waiting: Waiting; onOpen: () => void }) {
  const title = phone.session(session)?.title ?? "Conversation";
  if (!ask)
    return (
      <article className="box flex flex-col gap-2">
        <OpenRow title={title} line={question ?? ""} onOpen={onOpen} />
        <button className="tap" onClick={onOpen}>
          Répondre
        </button>
      </article>
    );
  const fits = fitsHome(ask.detail);
  return (
    <article className="ask flex flex-col gap-2">
      <OpenRow title={title} line={askLine(phone, ask)} onOpen={onOpen} />
      {fits && <AskDetail ask={ask} />}
      {fits ? (
        <AskButtons phone={phone} ask={ask} onDenied={onOpen} />
      ) : (
        <button className="tap" onClick={onOpen}>
          Lire et répondre
        </button>
      )}
    </article>
  );
}

function RecentRow({ recent: r, gone, onOpen }: { recent: Recent; gone: boolean; onOpen: () => void }) {
  const tone: Tone = r.running ? (gone ? "quiet" : "live") : r.outcome === "failed" ? "bad" : r.outcome === "stopped" ? "quiet" : "ok";
  return (
    <button className="flex items-start gap-3 w-full p-2 rounded-md text-left" onClick={onOpen}>
      <Dot tone={tone} className="mt-2" />
      <span className="flex-1 min-w-0">
        <span className="flex items-baseline gap-2">
          <span className="flex-1 min-w-0 font-medium truncate">{r.session.title}</span>
          <span className="text-xs text-faint whitespace-nowrap">{clockOrAgo(r.session.updated_at)}</span>
        </span>
        <span className={`block text-sm line-clamp-2 wrap-anywhere ${r.outcome === "failed" ? "text-bad" : "text-muted"}`}>{recentLine(r)}</span>
      </span>
    </button>
  );
}

function MacSheet({ phone, onClose }: { phone: Phone; onClose: () => void }) {
  const [direct, setDirect] = useState<boolean | null>(null);
  const [sure, setSure] = useState(false);
  const { known, status, linked } = phone;
  useEffect(() => void phone.direct().then(setDirect, () => {}), [phone, linked]);
  const link = linked ? (direct === null ? "Chiffrée" : direct ? "Directe, chiffrée" : "Par un relais, chiffrée") : known.seen ? `Coupée à ${clock(known.seen)}` : "Coupée";
  const rows = [
    ["Liaison", link],
    ["Modèle", !linked || !known.mac ? "Inconnu" : known.mac.ready ? known.mac.model || "Prêt" : "Ne répond pas"],
    ["Machine de l'Assistant", linked && known.machine ? stateLabel(known.machine) : "Inconnue"],
    ["Willy", status.mac?.willy ?? ""],
  ];
  return (
    <Sheet label={phone.macName} onClose={onClose}>
      <h2 className="px-2 pt-3 pb-1 text-lg font-semibold">{phone.macName}</h2>
      <dl className="rounded-md bg-bg frame frame-edge px-4 rules">
        {rows.map(([name, value]) => (
          <div key={name} className="flex justify-between gap-4 py-3">
            <dt className="text-muted">{name}</dt>
            <dd className="font-medium text-right wrap-anywhere">{value}</dd>
          </div>
        ))}
      </dl>
      {sure ? (
        <>
          <p className="px-2 py-1 text-sm text-muted">Pour revenir, il faudra lire un nouveau QR code. Sur le Mac, retire aussi ce téléphone dans Réglages, Téléphone.</p>
          <button className="tap text-bad" onClick={() => phone.forget()}>
            Oublier {phone.macName}
          </button>
        </>
      ) : (
        <button className="tap text-bad" onClick={() => setSure(true)}>
          Oublier ce Mac
        </button>
      )}
    </Sheet>
  );
}
