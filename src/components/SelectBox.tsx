import type { ReactNode, SelectHTMLAttributes } from "react";
import { Chevron } from "./icons";

/**
 * Le menu déroulant de toute l'app. Sans `appearance-none`, WebKit (l'app sur Mac) dessine le sien et
 * ignore la marge intérieure : une icône posée à gauche passait sous le texte. La flèche est donc à nous.
 */
export function SelectBox({
  icon,
  compact,
  box = "",
  className = "",
  children,
  ...select
}: SelectHTMLAttributes<HTMLSelectElement> & {
  /** Icône posée devant la valeur. */
  icon?: ReactNode;
  /** Marges réduites, pour les barres et les colonnes étroites. */
  compact?: boolean;
  /** Classes de l'enveloppe : sa largeur et sa place dans la rangée. */
  box?: string;
}) {
  const padding = compact ? "pl-2 pr-6" : icon ? "pl-10 pr-8" : "pl-3 pr-8";
  return (
    <span className={`relative inline-flex items-center ${box}`}>
      {icon && <span className="absolute left-3 flex text-faint pointer-events-none">{icon}</span>}
      <select {...select} className={`appearance-none grow min-w-0 truncate ${padding} ${className}`}>
        {children}
      </select>
      <Chevron open className={`absolute text-faint pointer-events-none ${compact ? "right-1" : "right-3"}`} />
    </span>
  );
}
