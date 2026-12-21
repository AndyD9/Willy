/**
 * Nouveautés fusionnées mais pas encore publiées : une ligne par changement visible, ajoutée avec
 * le changement. `npm version` en fait l'entrée de la nouvelle version (scripts/sync-version.mjs)
 * et vide la liste. Le numéro de version ne change qu'à ce moment-là.
 */
export const UPCOMING: string[] = [
  "App iPhone : revenue à l'écran, elle reçoit bien toute la session, même sur un réseau lent.",
  "Un message envoyé pendant qu'un bot travaille est lu dès son étape suivante, sans attendre la fin de sa réponse.",
  "« / » pour un skill et « @ » pour un connecteur marchent aussi au milieu d'une phrase, là où est le curseur.",
  "Un sous-agent de recherche peut se servir de tous les connecteurs MCP.",
  "Un plan exécuté étape par étape se termine par une vérification : chaque point demandé doit être prouvé par ce que les outils ont montré, sinon Willy reprend le travail ou te dit ce qui manque.",
  "Windows : un CLI installé pendant que Willy tourne (Claude Code, Codex…) apparaît sans relancer Willy.",
  "Relancer Willy alors qu'il tourne déjà réaffiche sa fenêtre au lieu d'en ouvrir une deuxième.",
];

/**
 * Nouveautés de chaque version, affichées au clic sur le numéro de version (barre latérale).
 * Pour l'utilisateur, pas pour l'équipe : 1 à 4 lignes par version, une phrase courte chacune,
 * ce qu'il peut faire de nouveau, sans détail technique ni nom de fichier.
 */
export const CHANGELOG: { version: string; changes: string[] }[] = [
  {
    version: "0.7.2",
    changes: [
      "N'importe quel bot peut devenir superviseur du salon : s'il n'y est pas, il est invité.",
    ],
  },
  {
    version: "0.7.1",
    changes: [
      "Willy arrive sur Linux, avec les mises à jour automatiques.",
      "Windows et Linux : le raccourci de zoom s'affiche correctement sur l'accueil.",
    ],
  },
  {
    version: "0.7.0",
    changes: [
      "Les bots : plusieurs IA dans une même conversation. Cite-les avec @, ils se relisent, et un seul modifie les fichiers.",
      "Un salon par projet : tes bots y discutent avec toi et proposent du travail. Un superviseur peut le lancer et le vérifier seul.",
      "Interface repensée : réglages plus clairs, fil plus calme, une seule barre latérale.",
      "Plus sûr : Willy demande avant de toucher aux fichiers sensibles, et « Arrêter » agit tout de suite.",
    ],
  },
  {
    version: "0.6.3",
    changes: [
      "Interface plus calme, et sessions groupées par jour.",
      "Sous chaque réponse, les fichiers modifiés et lus.",
      "Le panneau de la session ne s'ouvre plus que sur demande.",
    ],
  },
  {
    version: "0.6.2",
    changes: [
      "Nouveau design, avec un accueil pour lancer une session et un thème clair ou sombre.",
      "Une réponse longue commence par un résumé à copier.",
      "Démarrage plus rapide.",
    ],
  },
  {
    version: "0.6.1",
    changes: [
      "Pilote Willy depuis Claude Desktop, ChatGPT, VS Code et d'autres apps.",
      "Codex se lance aussi depuis l'app ChatGPT.",
    ],
  },
  {
    version: "0.6.0",
    changes: [
      "L'Assistant (Mac) : un chat pour le quotidien, avec son propre ordinateur pour naviguer et installer sans toucher au tien.",
      "Objectifs : l'Assistant avance seul sur un travail de longue haleine, et se souvient de vos échanges.",
      "Canevas de design : l'agent dessine des maquettes que tu retouches.",
      "Les serveurs lancés par l'agent s'ouvrent ou s'arrêtent d'un clic.",
    ],
  },
  {
    version: "0.5.2",
    changes: [
      "Navigateur intégré : l'agent ouvre une page, clique et remplit un formulaire.",
      "Les modèles qui le peuvent voient tes images et leurs captures.",
    ],
  },
  {
    version: "0.5.1",
    changes: [
      "⌘K ouvre un fichier pour le modifier vite, sans passer par le modèle.",
      "« Citer » reprend un message dans ta réponse.",
    ],
  },
  {
    version: "0.5.0",
    changes: [
      "Longues conversations : épingle ce qui compte, ou repars d'un résumé.",
      "Modifie n'importe quel message : la conversation reprend de là.",
      "Des instructions par projet ou pour tous, que /init écrit pour toi.",
      "⌘K cherche aussi dans tes conversations.",
    ],
  },
  {
    version: "0.4.0",
    changes: [
      "Skills : des savoir-faire que l'agent utilise au besoin, ou que tu appelles avec /nom.",
      "Connecteurs : Figma, Notion et d'autres, ajoutés depuis les réglages.",
      "Les images des outils s'affichent dans le fil, et le fil est plus léger.",
    ],
  },
  {
    version: "0.3.0",
    changes: [
      "Nouvelle interface, avec des réglages sur une page entière.",
      "Claude Code répond dans le fil, et l'agent se change en cours de conversation.",
      "Une demande, plusieurs agents en parallèle : garde le meilleur résultat.",
      "Un agent externe peut piloter Willy.",
    ],
  },
  {
    version: "0.2.3",
    changes: [
      "willy run : Willy sans fenêtre, à partir d'un fichier d'instructions.",
      "Mode Yolo : la session avance seule, sans te poser de question.",
      "Corrections pour Windows.",
    ],
  },
  {
    version: "0.2.2",
    changes: [
      "Les longues sessions sont résumées plus tôt et ne tournent plus en boucle.",
      "Les nouveautés s'affichent d'un clic sur le numéro de version.",
    ],
  },
  {
    version: "0.2.1",
    changes: [
      "Une réponse qui se répète est coupée, et le modèle reprend.",
    ],
  },
  {
    version: "0.2.0",
    changes: [
      "Mises à jour automatiques sur Windows et macOS.",
      "Un mode d'autorisation pour chaque session.",
      "Fil plus lisible, sessions faciles à renommer et à supprimer.",
    ],
  },
  {
    version: "0.1.0",
    changes: [
      "Première version : un agent local qui lit, écrit et lance des commandes.",
      "Notifications, file d'attente et raccourcis clavier.",
      "Installateurs Windows et macOS.",
    ],
  },
];
