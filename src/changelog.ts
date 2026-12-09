/**
 * Nouveautés de chaque version, affichées au clic sur le numéro de version (barre latérale).
 * Court et concret : 1 à 4 lignes par version. À compléter à chaque nouvelle version.
 */
export const CHANGELOG: { version: string; changes: string[] }[] = [
  {
    version: "0.3.0",
    changes: [
      "Nouvelle interface : noire, à angles droits, le jaune réservé aux actions principales. Les réglages sont une page pleine.",
      "Agents CLI : Claude Code et Gemini CLI dans le fil, avec changement de moteur en cours de conversation.",
      "Une demande, plusieurs moteurs : lancer en parallèle, comparer, garder le meilleur.",
      "Pilotage : un agent CLI peut piloter Willy par MCP. Temps de travail affiché par session.",
    ],
  },
  {
    version: "0.2.3",
    changes: [
      "willy run : Willy sans fenêtre, lancé avec un fichier d'instructions, rend un résumé à la fin.",
      "Mode Yolo : la session se gère seule, sans poser de question, et se termine par un résumé.",
      "Windows : le terminal intégré se ferme après exit, chemins de fichiers corrigés.",
      "Code réorganisé, vérifié sous macOS et Windows à chaque modification.",
    ],
  },
  {
    version: "0.2.2",
    changes: [
      "Contexte utile (64k par défaut, réglable) : Willy résume plus tôt, les longues sessions ne partent plus en boucle.",
      "Numéro de version et nouveautés dans la barre latérale.",
    ],
  },
  {
    version: "0.2.1",
    changes: ["Détecteur de boucle : une réponse qui se répète est coupée, et le modèle reprend la suite."],
  },
  {
    version: "0.2.0",
    changes: [
      "Mises à jour automatiques sur Windows et macOS.",
      "Mode d'autorisation propre à chaque session.",
      "Fil plus lisible, sessions faciles à renommer et à supprimer.",
    ],
  },
  {
    version: "0.1.0",
    changes: [
      "Première version : agent local avec outils de fichiers et shell, sous-agents, orchestrateur et serveurs MCP.",
      "Suivi du modèle, notifications, file d'attente et raccourcis clavier.",
      "Installateurs Windows et macOS.",
    ],
  },
];
