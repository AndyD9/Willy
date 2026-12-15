import type { ReactNode } from "react";
import { Kbd, MOD } from "./Kbd";
import { Search } from "./icons";

/**
 * En-tête de la feuille principale : le fil d'Ariane et le titre de la page, la recherche (qui
 * ouvre la palette), puis les actions de la page. Sert aussi de zone de déplacement de la fenêtre.
 */
export function PageHeader({
  lead,
  over,
  title,
  onSearch,
  children,
}: {
  /** Avant le titre (bouton qui montre ou cache la liste). */
  lead?: ReactNode;
  /** Petite ligne au-dessus du titre (dossier, section…). */
  over?: string;
  title: string;
  /** Absent : pas de champ de recherche (réglages). */
  onSearch?: () => void;
  children?: ReactNode;
}) {
  return (
    <header data-tauri-drag-region className="shrink-0 flex items-center gap-4 h-16 px-2">
      {lead}
      <div data-tauri-drag-region className="flex-1 min-w-0 flex flex-col">
        <span data-tauri-drag-region className="h-4 text-xs text-faint truncate">
          {over}
        </span>
        <h1 data-tauri-drag-region className="text-xl font-semibold tracking-tight truncate">
          {title}
        </h1>
      </div>
      {onSearch && (
        <button
          onClick={onSearch}
          className="hidden md:flex w-full max-w-sm items-center gap-3 h-10 pl-4 pr-1 rounded-md border border-line-strong text-sm text-faint hover:border-faint"
        >
          <Search />
          <span className="flex-1 text-left truncate">Chercher sessions, dossiers, fichiers…</span>
          <Kbd className="h-8 px-2">{MOD}K</Kbd>
        </button>
      )}
      {children}
    </header>
  );
}
