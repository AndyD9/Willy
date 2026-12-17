// Les morceaux communs aux écrans.
import { useEffect, useLayoutEffect, useRef, type ReactNode } from "react";
import { Chevron } from "../../src/components/icons";
import { Back, Face } from "./icons";
import type { Phone } from "./state";
import { askWords, needsFace, type Ask } from "./words";

/** Point d'état : ce qui tourne bat en jaune, sauf hors liaison où l'on n'en sait rien. */
export type Tone = "live" | "ok" | "bad" | "quiet";
const TONES: Record<Tone, string> = { live: "bg-accent dot-pulse", ok: "bg-ok", bad: "bg-bad", quiet: "bg-faint" };
export const Dot = ({ tone, className = "" }: { tone: Tone; className?: string }) => <span aria-hidden="true" className={`mark ${TONES[tone]} ${className}`} />;

/** En-tête d'un écran ouvert depuis un autre. */
export function Header({ title, sub, back, onBack, icon, surface = "", children }: {
  title: string;
  sub?: string;
  /** Où mène le bouton. */
  back: string;
  onBack: () => void;
  icon?: ReactNode;
  surface?: string;
  children?: ReactNode;
}) {
  return (
    <header className={`flex items-center gap-1 px-2 pb-2 pt-safe ${surface}`}>
      <button className="square" aria-label={back} onClick={onBack}>
        {icon ?? <Back className="size-5" />}
      </button>
      <div className="flex-1 min-w-0">
        <h1 className="font-semibold truncate">{title}</h1>
        {sub && <div className="text-xs text-muted truncate">{sub}</div>}
      </div>
      {children}
    </header>
  );
}

export function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="flex flex-col gap-2">
      <h2 className="px-2 text-sm font-semibold text-muted">{title}</h2>
      <div className="box">{children}</div>
    </section>
  );
}

/** Feuille qui monte du bas, par-dessus l'écran. */
export function Sheet({ label, onClose, children }: { label: string; onClose: () => void; children: ReactNode }) {
  const sheet = useRef<HTMLElement>(null);
  useEffect(() => sheet.current?.focus(), []);
  return (
    <div className="absolute inset-0 z-10 flex flex-col justify-end">
      <button className="absolute inset-0 bg-black/45" aria-label="Fermer" onClick={onClose} />
      <section ref={sheet} tabIndex={-1} role="dialog" aria-modal="true" aria-label={label} className="relative flex flex-col gap-2 rounded-t-2xl bg-sheet px-2 pt-2 pb-safe focus-visible:outline-none focus-visible:shadow-none">
        {children}
      </section>
    </div>
  );
}

export function Switch({ on, onChange, label, hint }: { on: boolean; onChange: (on: boolean) => void; label: string; hint: string }) {
  return (
    <button role="switch" aria-checked={on} className="flex items-center gap-4 w-full p-2 rounded-lg text-left" onClick={() => onChange(!on)}>
      <span className="flex-1">
        <span className="block font-medium">{label}</span>
        <span className="block text-sm text-muted">{hint}</span>
      </span>
      <span aria-hidden="true" className={`flex w-12 p-1 rounded-full ${on ? "justify-end bg-on" : "bg-line-strong"}`}>
        <span className="size-5 rounded-full bg-white" />
      </span>
    </button>
  );
}

/** Une ligne qui ouvre une conversation, avec ce qu'elle attend. */
export function OpenRow({ title, line, onOpen }: { title: string; line: string; onOpen: () => void }) {
  return (
    <button className="flex items-center gap-2 w-full min-h-11 px-2 py-1 text-left" onClick={onOpen}>
      <span className="flex-1 min-w-0">
        <span className="block font-semibold truncate">{title}</span>
        <span className="block text-sm text-muted">{line}</span>
      </span>
      <Chevron className="size-5" />
    </button>
  );
}

/** Refuser ou autoriser. Hors liaison, un accord attendrait sans qu'on le sache : les boutons s'éteignent. */
export function AskButtons({ phone, ask, onDenied, tall, unread }: { phone: Phone; ask: Ask; onDenied?: () => void; tall?: boolean; unread?: boolean }) {
  // Une demande qui vient d'en remplacer une autre sous le doigt n'a pas été lue.
  const changed = useRef(0);
  const list = phone.known.asks.map((a) => a.id).join();
  useLayoutEffect(() => {
    changed.current = performance.now();
  }, [list]);
  const answer = (allow: boolean) => {
    if (performance.now() - changed.current < 500) return;
    phone.answer(ask, allow);
    if (!allow) onDenied?.();
  };
  const off = !phone.linked || phone.answering.has(ask.id);
  const size = tall ? "h-14" : "h-12";
  return (
    <div className="grid grid-cols-2 gap-2">
      <button
        className={`tap ${size}`}
        disabled={off}
        onClick={() => answer(false)}
      >
        Refuser
      </button>
      <button className={`tap tap-ink ${size}`} disabled={off || unread} onClick={() => answer(true)}>
        {needsFace(ask) && <Face className="size-5" />}
        Autoriser
      </button>
    </div>
  );
}

/** Ce qui est demandé, en entier. Une modification montre ses lignes retirées et ajoutées. */
export function AskDetail({ ask, className = "" }: { ask: Ask; className?: string }) {
  const text = ask.detail.trimEnd();
  if (!text) return null;
  if (ask.tool !== "edit_file") return <pre className={`command selectable ${className}`}>{text}</pre>;
  return (
    <pre className={`command selectable px-0 ${className}`}>
      {text.split("\n").map((l, i) => (
        <div key={i} className={`px-3 ${l.startsWith("+ ") ? "bg-ok/10 text-ok" : l.startsWith("- ") ? "bg-bad/10 text-bad" : "text-muted"}`}>
          {l || " "}
        </div>
      ))}
    </pre>
  );
}

/** Trait d'union insécable : un nom de dossier ne se coupe pas en fin de ligne. */
const NO_BREAK = "\u2011";

/** Le dossier ou l'Assistant, pour dire où une commande partirait. */
export function askPlace(phone: Phone, ask: Ask) {
  const { recents, assistant } = phone.known;
  // Par son identifiant : un projet peut aussi s'appeler « Assistant ».
  if (assistant && phone.session(ask.session)?.project_id === assistant.id) return "dans la machine de l'Assistant";
  const project = recents.find((r) => r.session.id === ask.session)?.project;
  return project ? `dans ${project.replace(/-/g, NO_BREAK)}` : "";
}

export const askLine = (phone: Phone, ask: Ask) => [askWords(ask).short, ask.tool === "bash" ? askPlace(phone, ask) : ""].filter(Boolean).join(" ");
