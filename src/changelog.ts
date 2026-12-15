/**
 * Nouveautés fusionnées mais pas encore publiées : une ligne par changement visible, ajoutée avec
 * le changement. `npm version` en fait l'entrée de la nouvelle version (scripts/sync-version.mjs)
 * et vide la liste. Le numéro de version ne change qu'à ce moment-là.
 */
export const UPCOMING: string[] = [
  "WillyAgent : Willy 0.5.2 sous son propre nom, installable à côté de Willy, avec ses données, ses réglages et ses mises à jour à lui.",
];

/**
 * Nouveautés de chaque version, affichées au clic sur le numéro de version (barre latérale).
 * Court et concret : 1 à 4 lignes par version. Celles de Willy, avant le fork, sont dans son dépôt.
 */
export const CHANGELOG: { version: string; changes: string[] }[] = [
];
