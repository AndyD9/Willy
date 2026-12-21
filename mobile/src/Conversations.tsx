// Toutes les conversations, par projet.
import { useEffect } from "react";
import type { Session } from "../../src/api";
import { clockOrAgo } from "../../src/time";
import type { Phone } from "./state";
import { Header, Section } from "./ui";

export function Conversations({ phone, onBack, onOpen }: { phone: Phone; onBack: () => void; onOpen: (id: string) => void }) {
  const { known, linked, lists } = phone;
  useEffect(() => void (linked && phone.readLists()), [phone, linked]);
  const listOf = (id: string) => lists.get(id) ?? [];
  // Chaque session sans dossier a son projet caché : elles se réunissent sous « Sans dossier ».
  const loose = known.projects.filter((p) => p.loose).flatMap((p) => listOf(p.id)).sort((a, b) => b.updated_at - a.updated_at);
  const places: { id: string; name: string; list: Session[] }[] = [
    ...(known.assistant ? [{ id: known.assistant.id, name: "Assistant", list: listOf(known.assistant.id) }] : []),
    ...known.projects.filter((p) => !p.loose).map((p) => ({ id: p.id, name: p.name, list: listOf(p.id) })),
    { id: "loose", name: "Sans dossier", list: loose },
  ].filter((p) => p.list.length > 0);
  const when = (id: string, at: number) => {
    if (known.asks.some((a) => a.session === id)) return "t'attend";
    const recent = known.recents.find((r) => r.session.id === id);
    return recent?.running ? "en cours" : clockOrAgo(at);
  };
  return (
    <>
      <Header title="Toutes les conversations" back="Retour à l'accueil" onBack={onBack} />
      <main className="flex flex-1 flex-col gap-6 min-h-0 overflow-y-auto px-4 pt-2 pb-safe">
        {places.length === 0 && <p className="px-2 text-muted">{linked ? (lists.size ? "Aucune conversation pour l'instant." : "Lecture…") : "La liste se lit sur le Mac, qui ne répond pas."}</p>}
        {places.map((p) => (
          <Section key={p.id} title={p.name}>
            {p.list.map((s) => {
              const state = when(s.id, s.updated_at);
              return (
                <button key={s.id} className="flex items-center gap-3 w-full min-h-11 px-2 rounded-md text-left" onClick={() => onOpen(s.id)}>
                  <span className="flex-1 min-w-0 font-medium truncate">{s.title}</span>
                  <span className={`text-xs whitespace-nowrap ${/^t'|^en cours/.test(state) ? "text-fg" : "text-faint"}`}>{state}</span>
                </button>
              );
            })}
          </Section>
        ))}
      </main>
    </>
  );
}
