/**
 * Nouveautés fusionnées mais pas encore publiées : une ligne par changement visible, ajoutée avec
 * le changement. `npm version` en fait l'entrée de la nouvelle version (scripts/sync-version.mjs)
 * et vide la liste. Le numéro de version ne change qu'à ce moment-là.
 */
export const UPCOMING: string[] = [
  "WillyAgent : Willy 0.5.2 sous son propre nom, installable à côté de Willy, avec ses données, ses réglages et ses mises à jour à lui.",
  "Une icône à lui (point jaune) et son nom dans la barre latérale, pour ne pas le confondre avec Willy.",
  "L'Assistant : en haut de la barre latérale, une bascule entre l'Assistant, un chat pour le quotidien, et Code, Willy tel quel. L'Assistant répond pour l'instant sans outils.",
  "La machine : Réglages → Machine crée un ordinateur Linux à WillyAgent (Debian 13, bureau Xfce), le démarre et l'éteint, avec un dossier d'échange ~/WillyAgent/Échange. L'agent ne s'en sert pas encore.",
];

/**
 * Nouveautés de chaque version, affichées au clic sur le numéro de version (barre latérale).
 * Court et concret : 1 à 4 lignes par version. Celles de Willy, avant le fork, sont dans son dépôt.
 */
export const CHANGELOG: { version: string; changes: string[] }[] = [
];
