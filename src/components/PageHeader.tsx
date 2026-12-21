import type { ReactNode } from "react";
import { Kbd, MOD } from "./Kbd";
import { Search } from "./icons";

/**
 * En-tête d'une page posée sur le panneau (accueil, réglages) : le fil d'Ariane et le titre, la
 * recherche (qui ouvre la palette), puis les actions de la page. Contrôles de 40 px à 8 px des
 * bords : arrondi `md` pour le panneau `xl`. Sert aussi de zone de déplacement de la fenêtre.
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
    <header data-tauri-drag-region className="@container shrink-0 flex items-center gap-4 h-14 pl-6 pr-2 rule-b">
      {lead}
      <div data-tauri-drag-region className="flex-1 min-w-0 flex flex-col">
        {over && (
          <span data-tauri-drag-region className="text-xs text-faint truncate">
            {over}
          </span>
        )}
        <h1 data-tauri-drag-region className="text-xl font-semibold tracking-tight truncate">
          {title}
        </h1>
      </div>
      {onSearch && (
        <button
          onClick={onSearch}
          className="hidden @xl:flex w-full max-w-sm items-center gap-3 h-10 pl-4 pr-1 rounded-md border border-line-strong text-sm text-faint hover:border-faint"
        >
          <Search />
          <span className="flex-1 text-left truncate">Chercher sessions, dossiers, fichiers…</span>
          <Kbd className="bg-transparent">{MOD}K</Kbd>
        </button>
      )}
      {children}
    </header>
  );
}
