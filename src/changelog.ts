/**
 * Nouveautés fusionnées mais pas encore publiées : une ligne par changement visible, ajoutée avec
 * le changement. `npm version` en fait l'entrée de la nouvelle version (scripts/sync-version.mjs)
 * et vide la liste. Le numéro de version ne change qu'à ce moment-là.
 */
export const UPCOMING: string[] = [
  "WillyAgent : Willy 0.5.2 sous son propre nom, installable à côté de Willy, avec ses données, ses réglages et ses mises à jour à lui.",
  "Une icône à lui (point jaune) et son nom dans la barre latérale, pour ne pas le confondre avec Willy.",
  "L'Assistant : en haut de la barre latérale, une bascule entre l'Assistant, un chat pour le quotidien, et Code, Willy tel quel. L'Assistant travaille dans sa machine : commandes, fichiers, Chromium, écran, clavier et souris, sans jamais toucher à ton Mac. Son écran se regarde en direct, et tu peux y prendre la main : il attend que tu la rendes.",
  "La machine : Réglages → Machine crée un ordinateur Linux à WillyAgent (Debian 13, bureau Xfce, dans la langue du Mac), le démarre et l'éteint, avec un dossier d'échange ~/WillyAgent/Échange. L'Assistant l'allume lui-même quand il en a besoin. Instantanés de son disque, un par jour et à la main, pour y revenir. Réglages → Réseau : le journal des domaines qu'elle demande, et un interrupteur pour couper son Internet (Willy peut te demander de le rebrancher).",
  "Objectifs : « Nouvel objectif » confie à l'Assistant un travail qu'il mène seul sur la durée. Il se programme ses réveils (dans une heure, chaque matin…), tient un journal de bord et s'arrête au budget du jour que tu fixes. L'accueil montre ce qu'il a fait depuis ta dernière visite, avec un arrêt d'urgence. Il garde aussi une mémoire, ~/memoire, relue à chaque conversation.",
  "Dossiers du Mac : la machine ne voit d'office que le dossier d'échange. Quand Willy a besoin d'un autre dossier, il te le demande en disant pourquoi ; accepté, il apparaît dans ~/Mac, en lecture seule sauf accord pour écrire. Réglages → Machine en garde la liste.",
];

/**
 * Nouveautés de chaque version, affichées au clic sur le numéro de version (barre latérale).
 * Court et concret : 1 à 4 lignes par version. Celles de Willy, avant le fork, sont dans son dépôt.
 */
export const CHANGELOG: { version: string; changes: string[] }[] = [
];
