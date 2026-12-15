/**
 * Nouveautés fusionnées mais pas encore publiées : une ligne par changement visible, ajoutée avec
 * le changement. `npm version` en fait l'entrée de la nouvelle version (scripts/sync-version.mjs)
 * et vide la liste. Le numéro de version ne change qu'à ce moment-là.
 */
export const UPCOMING: string[] = [
  "L'Assistant (Mac Apple Silicon, macOS 14 et plus) : en haut de la barre latérale, une bascule entre Code et un chat pour le quotidien. Son agent a son propre ordinateur, une machine Linux avec un bureau et Chromium, créée dans Réglages → Machine : il y installe, navigue et clique sans toucher à ton Mac. Tu regardes son écran en direct et tu peux y prendre la main.",
  "La machine ne voit de ton Mac que ~/Willy/Échange ; un autre dossier, Willy te le demande en disant pourquoi, en lecture seule sauf accord. Instantanés de son disque pour revenir en arrière, et Réglages → Réseau : le journal des domaines qu'elle demande, avec un interrupteur pour couper son Internet.",
  "Objectifs : « Nouvel objectif » confie à l'Assistant un travail qu'il mène seul sur la durée. Il se programme ses réveils, tient un journal de bord et s'arrête au budget du jour que tu fixes ; l'accueil montre ce qu'il a fait depuis ta dernière visite, avec un arrêt d'urgence.",
  "L'Assistant garde une mémoire d'une conversation à l'autre (~/memoire), que tu peux ouvrir dans le Finder.",
  "Canevas de design : l'agent dessine ses maquettes en HTML/CSS, un cadre par écran ou par variante, sur un canevas à côté du fil (bouton Design). Tu les déplaces, les zoomes, les cites dans ton message ou les ouvres dans ton navigateur. Tout est rangé dans design/ du projet.",
  "Retouche des maquettes à la Figma : double-clic sur un cadre, puis clique un élément de la page (ou un calque) pour changer son texte, sa taille, ses marges, ses couleurs, sa typo et son alignement. Willy enregistre la page ; ⌘Z annule.",
  "Serveurs : l'agent lance un serveur de développement qui reste allumé (server_start), et son adresse s'affiche au-dessus de la zone de saisie ; un clic l'ouvre dans ton navigateur, un autre l'arrête. Il s'arrête avec la session ou à la fermeture de Willy.",
  "Les liens des réponses s'ouvrent dans ton navigateur.",
  "« Rejouer » sous chacun de tes messages : la conversation reprend à ce message, renvoyé tel quel. Les actions d'un message (Rejouer, Modifier, Citer, Copier) sont des icônes toujours visibles sous celui-ci.",
];

/**
 * Nouveautés de chaque version, affichées au clic sur le numéro de version (barre latérale).
 * Court et concret : 1 à 4 lignes par version.
 */
export const CHANGELOG: { version: string; changes: string[] }[] = [
  {
    version: "0.5.2",
    changes: [
      "Navigateur intégré : l'agent ouvre une page, clique, remplit un formulaire et la regarde, en taille bureau ou téléphone, avec le Chrome, Edge ou Brave du poste. Rien à installer.",
      "Un modèle qui lit les images voit les captures, les images jointes à un message, et celles qu'il ouvre avec read_file. Réglages → Agent → « Finesse des images » règle leur coût en tokens.",
      "Un modèle qui ne les lit pas le sait, et ne va plus chercher une autre application sur le poste (Orca) pour y arriver.",
    ],
  },
  {
    version: "0.5.1",
    changes: [
      "Éditeur de fichier : ⌘K, le nom du fichier, Entrée. Pour changer une valeur dans un .env ou une configuration sans ouvrir un autre éditeur ni passer par le modèle.",
      "« Citer » sous chaque message le reprend en citation dans la zone de saisie ; sur un passage sélectionné, « Répondre » s'appelle aussi « Citer ».",
    ],
  },
  {
    version: "0.5.0",
    changes: [
      "Longs contextes : épingle un passage pour qu'il survive aux résumés, corrige un résumé, ou continue dans une session neuve qui part du résumé.",
      "Modifier n'importe quel message : la conversation reprend de là, avec au choix les fichiers remis dans leur état d'avant, ou une variante dans une nouvelle session.",
      "Instructions : WILLY.md par projet et pour tous tes projets, /init pour l'écrire, et envoi d'un fichier sans texte.",
      "⌘K cherche aussi dans le texte des conversations ; « Répondre » cite un passage sélectionné.",
    ],
  },
  {
    version: "0.4.0",
    changes: [
      "Skills : des instructions prêtes à l'emploi, que le modèle charge quand la tâche s'y prête ou que tu appelles avec /nom.",
      "Connecteurs : Figma, Notion, Playwright ou tout serveur MCP, ajoutés depuis les réglages. Connexion OAuth, secrets dans le trousseau du système.",
      "Les images renvoyées par les outils (captures d'écran, rendus) s'affichent dans le fil.",
      "Fil allégé : les étapes d'un tour fini se replient en une ligne, et la réflexion n'a plus de ligne à elle.",
    ],
  },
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
