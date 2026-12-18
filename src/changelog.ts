/**
 * Nouveautés fusionnées mais pas encore publiées : une ligne par changement visible, ajoutée avec
 * le changement. `npm version` en fait l'entrée de la nouvelle version (scripts/sync-version.mjs)
 * et vide la liste. Le numéro de version ne change qu'à ce moment-là.
 */
export const UPCOMING: string[] = [
  "Réglages refaits : les sections dans une colonne à gauche, une ligne par réglage, les explications derrière un ⓘ. Chaque changement s'applique tout de suite ; un serveur se teste avant d'être enregistré.",
  "Espacements repris dans toute l'interface : mêmes écarts et mêmes hauteurs de boutons partout, et plus de vide sous les réponses.",
  "Menus déroulants redessinés : sur l'accueil, l'icône du dossier ne passe plus sous son nom.",
  "Réglages → Système : garder le Mac éveillé tant que Willy est ouvert, et ouvrir Willy à la connexion.",
  "Des arrondis plus discrets et accordés entre eux dans toute l'interface : plus de bouton presque carré dans une carte ronde, ni de pastille en gélule.",
  "Fil bien plus calme : ce que fait l'agent entre deux phrases tient sur une ligne grise à déplier, sans cadres, points ni icônes. Les sous-agents aussi.",
  "Réponses plus lisibles : les titres se distinguent du texte, et une étape ratée dit pourquoi en une phrase au lieu de coller un rapport coupé.",
  "Une longue adresse dans un message ou une consigne ne sort plus de son cadre.",
  "Fenêtre étroite ou canevas ouvert : plus rien ne sort de l'écran, le titre garde sa place et la zone de saisie se réorganise.",
  "Le fil reste en bas quand une image finit de charger.",
  "Les réponses portent le nom, la couleur et le pictogramme de leur bot.",
  "Plusieurs bots dans une même session : cite-les avec @, ils répondent l'un après l'autre et peuvent se relire. Un seul a le clavier et modifie les fichiers, les autres lisent et conseillent.",
  "Quatre bots prêts à l'emploi, chacun avec son rôle : Zabrico, Léza, Pélikan et Zandoli.",
  "Un salon par projet : tes bots y lisent le code et en discutent avec toi, sans rien modifier. Ils te proposent des sessions, que tu lances, retouches ou ignores, et le résultat revient dans le salon. Chaque relecteur y relit une fois, sans allers-retours sans fin.",
  "Un superviseur dans le salon : le bot que tu nommes te demande ce qui n'est pas clair, puis lance les sessions, vérifie leur travail et te fait le bilan. Deux à la fois, chacune sur sa branche, et c'est toi qui fusionnes.",
  "Pélikan répond avec ton compte ChatGPT, par Codex : dans le fil, avec les mêmes cartes et les mêmes demandes d'accord que les autres, et un modèle que ton abonnement accepte.",
  "Réglages → Modèles : ajoute Venice, OpenRouter, Refuseless ou toute API au format OpenAI avec ta clé. Elle est vérifiée, puis rangée dans le trousseau ; celles qui étaient dans les réglages y sont déplacées.",
  "Fiche d'un bot : le contexte et le prix de son modèle, et s'il sait lire tes fichiers. Les tokens payés à l'usage s'affichent dans chaque session, bot par bot.",
  "« Arrêter » agit tout de suite, même si le serveur du modèle n'a pas encore commencé à répondre.",
  "Un message envoyé juste entre deux bots ne fait plus répondre deux fois le même.",
  "⌘+ et ⌘− changent la taille de toute l'interface, ⌘0 la remet à la normale.",
  "Les boutons de la fenêtre sont alignés sur le logo.",
  "Tableaux dans les réponses : les mots ne sont plus coupés en colonne étroite, et un tableau trop large défile.",
  "Une seule barre à gauche : chaque dossier se déplie sur son salon et ses sessions, et celles lancées du salon se rangent sous lui. Un bouton « ← Salon » y ramène.",
  "Barre latérale : trois points verts montrent où une session travaille, jaunes quand elle attend ta réponse, dossier par dossier, même barre repliée.",
  "Réglages → Bots : crée les tiens et donne à chacun l'IA que tu veux, un modèle de n'importe quel serveur (chez toi ou en ligne), Claude Code ou Codex sur ton abonnement. Nom, visage et rôle se changent aussi, et tu choisis qui mène tes nouvelles sessions.",
  "Barre latérale : les menus d'un dossier (nouvelle session, retirer) s'affichent de nouveau en entier.",
  "Gemini CLI n'est plus proposé : Google en a coupé l'accès aux abonnements personnels. Les conversations qu'il a menées restent.",
  "Une session qui travaille sans que tu l'aies ouverte se voit dans la liste, et te prévient quand elle attend ton accord. Les notifications disent si un tour est terminé, a échoué ou s'est arrêté.",
  "Même en mode Auto, Willy demande avant de modifier un fichier qui peut lancer des commandes : réglages de git, serveurs MCP du projet, crochets.",
  "Demandes d'autorisation : les caractères invisibles se voient, et une modification hors du projet est signalée.",
  "Arrêt d'urgence : un message en attente ne relance plus un tour juste après.",
  "Dans le fil, chaque outil a un nom lisible : écran de la machine, canevas, objectifs et réveils compris.",
  "Ce que tu écris dans une session t'y attend quand tu passes à une autre.",
  "Une demande d'accord ne s'accepte plus par accident : une touche déjà enfoncée, ou tapée à l'instant où elle arrive, ne compte pas.",
  "Un tour que tu arrêtes le dit sans alarme, et se relance d'un clic. Une commande arrêtée s'arrête avec tout ce qu'elle avait lancé.",
  "Willy s'ouvre sur tes projets même si le serveur du modèle est éteint, et la fenêtre ne se fige plus pendant un retour en arrière ou une recherche.",
  "Un PDF abîmé dans tes documents ne ferme plus Willy.",
  "Retirer un dossier arrête ce qui y travaillait. Ce qui échoue le dit, au lieu de ne rien faire.",
  "Menus et fenêtres se parcourent au clavier : flèches, Tab et Échap.",
];

/**
 * Nouveautés de chaque version, affichées au clic sur le numéro de version (barre latérale).
 * Court et concret : 1 à 4 lignes par version.
 */
export const CHANGELOG: { version: string; changes: string[] }[] = [
  {
    version: "0.6.3",
    changes: [
      "Interface plus calme : un panneau blanc sur un cadre gris, la barre latérale à plat avec la jauge de contexte, la liste des sessions groupées par jour, et la zone de saisie en carte.",
      "Sous chaque réponse, les fichiers modifiés pendant le tour (lignes ajoutées et retirées) et les fichiers lus en cartes ; le « En bref » ouvre la réponse.",
      "Le panneau de la session (environnement, plan, résultats) ne s'ouvre plus que sur demande, depuis le menu « ⋯ » de l'en-tête.",
    ],
  },
  {
    version: "0.6.2",
    changes: [
      "Nouveau design : un Accueil pour lancer une session, la liste des sessions à côté du fil, des réglages par onglets, et un thème clair, sombre ou celui du système (Réglages → Apparence).",
      "Une réponse longue s'ouvre sur son « En bref », mis en avant avec un bouton Copier, et la liste des fichiers lus suit les étapes ; le lanceur de l'accueil choisit aussi le mode d'autorisation.",
      "Démarrage plus léger : terminaux, réglages, canevas et dialogues se chargent à leur première ouverture.",
    ],
  },
  {
    version: "0.6.1",
    changes: [
      "Pilotage depuis n'importe quelle app MCP (Claude Desktop, ChatGPT, Gemini CLI, VS Code…) : Réglages → Pilotage donne l'entrée de chacune, et « willy mcp » relaie sans jeton dans leur config.",
      "Codex se lance aussi depuis l'app ChatGPT, et une installation npm incomplète est reconnue.",
    ],
  },
  {
    version: "0.6.0",
    changes: [
      "L'Assistant (Mac Apple Silicon, macOS 14 et plus) : une bascule en haut de la barre latérale ouvre un chat pour le quotidien, dont l'agent a son propre ordinateur, une machine Linux avec bureau et Chromium (Réglages → Machine). Il y installe, navigue et clique sans toucher à ton Mac ; tu regardes son écran et peux y prendre la main. Elle ne voit que ~/Willy/Échange et les dossiers que tu lui donnes à sa demande.",
      "Objectifs : l'Assistant mène seul un travail sur la durée, avec ses réveils, un journal, un budget du jour et un arrêt d'urgence ; il garde une mémoire d'une conversation à l'autre.",
      "Canevas de design (bouton Design) : l'agent dessine ses maquettes en HTML/CSS, que tu déplaces, cites ou retouches à la Figma (double-clic sur un cadre).",
      "Serveurs de développement lancés par l'agent, ouverts ou arrêtés d'un clic au-dessus de la saisie ; « Rejouer » sous chacun de tes messages ; liens ouverts dans ton navigateur.",
    ],
  },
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
