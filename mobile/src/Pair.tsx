// Relier le Mac : lire son QR code (ou coller le lien), puis comparer le nombre.
import { useEffect, useState } from "react";
import { messageOf } from "./phone";
import type { Phone } from "./state";
import { Dot } from "./ui";

export function Pair({ phone }: { phone: Phone }) {
  return phone.number ? <Compare phone={phone} number={phone.number} /> : <Scan phone={phone} />;
}

const Frame = ({ title, text, children }: { title: string; text: string; children: React.ReactNode }) => (
  <main className="flex flex-1 flex-col gap-6 min-h-0 px-4 pt-safe pb-safe">
    <div className="flex flex-col gap-2 px-2 pt-6">
      <h1 className="title">{title}</h1>
      <p className="text-muted">{text}</p>
    </div>
    {children}
  </main>
);

function Scan({ phone }: { phone: Phone }) {
  /** Saisie du lien à la place de l'appareil photo ; `why` : pourquoi il n'y en a pas. */
  const [typing, setTyping] = useState(false);
  const [why, setWhy] = useState<string | null>(null);
  const [link, setLink] = useState("");
  useEffect(() => {
    if (typing) return;
    let gone = false;
    // L'appareil photo se voit à travers la page : elle devient transparente le temps de lire.
    document.documentElement.dataset.camera = "";
    phone.scan().then(
      (text) => void (!gone && phone.pair(text)),
      (e) => {
        if (gone) return;
        setWhy(/not found|not allowed|undefined/i.test(messageOf(e)) ? "Cet appareil n'a pas de lecteur de QR code." : messageOf(e));
        setTyping(true);
      },
    );
    return () => {
      gone = true;
      delete document.documentElement.dataset.camera;
      phone.stopScan();
    };
  }, [phone, typing]);

  if (typing)
    return (
      <Frame title="Relie ton Mac" text="Sur le Mac, ouvre Willy, puis Réglages et Téléphone. Copie le lien sous le QR code, et colle-le ici.">
        <form
          className="flex flex-1 flex-col gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            phone.pair(link);
          }}
        >
          <textarea
            aria-label="Lien copié sur le Mac"
            rows={4}
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
            className="p-3 rounded-lg bg-bg frame frame-line-strong font-mono text-sm resize-none wrap-anywhere"
            placeholder="willy://telephone/…"
            value={link}
            onChange={(e) => setLink(e.target.value)}
          />
          {why && <p className="px-2 text-sm text-muted">{why}</p>}
          <div className="flex-1" />
          <button className="tap tap-ink" disabled={!link.trim()}>
            Relier
          </button>
          <button
            type="button"
            className="tap"
            onClick={() => {
              setWhy(null);
              setTyping(false);
            }}
          >
            Lire le QR code
          </button>
        </form>
      </Frame>
    );
  return (
    <Frame title="Relie ton Mac" text="Sur le Mac, ouvre Willy, puis Réglages et Téléphone. Vise le QR code qui s'affiche.">
      <div data-viewfinder role="img" aria-label="Image de l'appareil photo" className="flex flex-1 items-center justify-center min-h-48 rounded-2xl text-white">
        <svg viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth={0.3} strokeLinecap="round" strokeLinejoin="round" className="size-52">
          <path d="M1 4V2.5A1.5 1.5 0 0 1 2.5 1H4M12 1h1.5A1.5 1.5 0 0 1 15 2.5V4M15 12v1.5a1.5 1.5 0 0 1-1.5 1.5H12M4 15H2.5A1.5 1.5 0 0 1 1 13.5V12" />
        </svg>
      </div>
      <button className="tap" onClick={() => setTyping(true)}>
        Coller le lien à la place
      </button>
    </Frame>
  );
}

function Compare({ phone, number }: { phone: Phone; number: string }) {
  return (
    <Frame title="Le Mac affiche-t-il ce nombre ?" text="Si oui, touche Autoriser sur le Mac. Sinon, quelqu'un d'autre essaie de s'y relier : refuse.">
      <div className="flex flex-1 flex-col items-center justify-center gap-6">
        <div className="font-mono text-[3.5rem] leading-16 font-medium tracking-tighter whitespace-nowrap">{number}</div>
        <div className="flex items-center gap-2 text-sm text-muted" role="status">
          <Dot tone="live" />
          En attente du Mac
        </div>
      </div>
      <button className="tap" onClick={() => phone.cancelPair()}>
        Annuler
      </button>
    </Frame>
  );
}
