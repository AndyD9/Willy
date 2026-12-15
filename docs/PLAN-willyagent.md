# WillyAgent : Willy avec un ordinateur à lui (plan)

Plan du 15 décembre 2026.

**État (15 décembre 2026)** : étape 0 faite (dépôt, noms, données, ports, clé de mise à jour, CI et
release macOS seulement). Prochaine : l'étape 1, la machine.

**L'idée.** WillyAgent est un fork de Willy qui a sa propre machine : une VM Linux avec un bureau,
lancée par l'app elle-même. Dedans, il fait ce qu'il veut sans rien demander : installer des
logiciels, naviguer, écrire, lancer des serveurs, cliquer dans des applications graphiques, laisser
des tâches tourner. Ton Mac, lui, n'est pas touché. Tu regardes son écran quand tu veux, tu reprends
la main d'un clic, et le seul pont entre vous est un dossier d'échange.

**Décisions (15 décembre).**

- **Machine** : VM Linux par Virtualization.framework, le framework d'Apple, appelé depuis le Rust de
  l'app. Rien à installer (règle « pas de dépendance manuelle »). Écartés : une VM macOS (image de
  15 Go, disque de 40 Go, plus que les 30 Go libres) et Docker (dépendance à installer, isolation plus
  faible, bureau graphique bricolé).
- **Fork** : dépôt séparé `WillyAgent`, avec Willy en remote `upstream`, refusionné régulièrement.
  App distincte, installable à côté de Willy.
- **Internet** : ouvert, chaque connexion journalisée, interrupteur pour couper le réseau.

| # | Étape | Taille | Dépend de |
|---|-------|--------|-----------|
| 0 | Le fork : dépôt, nom, identifiant, données, mises à jour | S | — |
| 1 | La machine : créer, démarrer, arrêter une VM Debian avec bureau | L | 0 |
| 2 | `willy-guest`, l'agent dans la machine : commandes, fichiers, écran, clavier, souris | L | 1 |
| 3 | Les outils de l'agent visent la machine, et les outils `computer_*` | M | 2 |
| 4 | L'écran de la machine dans l'app, prise en main, instantanés | M | 1, 2 |
| 5 | Réseau : journal des connexions, interrupteur | M | 1 |
| 6 | Autonomie : objectifs longs, réveils, mémoire, garde-fous | L | 3 |

Premier jalon utilisable : étapes 0 à 4. L'agent travaille dans sa machine, tu le regardes faire.

## Ce qui ne change pas

La boucle d'agent reste sur le Mac, dans l'app : `agent/`, `llm/`, sous-agents, plan, contexte,
résumés, sessions, MCP, superviseur. Seuls les outils s'exécutent dans la machine. Conséquence utile :
la clé de llama.cpp et les secrets de l'app ne vont jamais dans la VM ; la machine ne voit pas le
serveur de modèles.

## Étape 0 : le fork (S), faite

- Dépôt `AndyD9/WillyAgent` créé à partir de `main` (0.5.2), `upstream` → Willy. Refusion de `upstream/main`
  à chaque release de Willy.
- Pour limiter les conflits : tout le code neuf dans ses propres modules (`src-tauri/src/machine/`,
  `src/components/machine/`), et dans le code commun des points d'accroche courts plutôt que des
  réécritures.
- Renommé pour coexister avec Willy : `productName` WillyAgent, identifiant `dev.willyagent.app`
  (donc son propre dossier de données et sa propre base), dossier `~/.willyagent`, service du
  trousseau `WillyAgent`, serveur MCP sur le port 47322 et nommé `willyagent` dans la commande
  `claude mcp add`, retour OAuth sur 47324, adresse et clé de signature des mises à jour
  (`~/.tauri/willyagent.key`).
- Gardés tels quels pour limiter les conflits de fusion : le nom de l'agent dans le fil (« Willy »),
  le nom du crate et du programme `willy`, les dossiers `.willy/skills` des projets.
- `changelog.ts` repart à zéro, une ligne dans `UPCOMING`, version 0.0.0 : la première release
  (`npm version minor`) sera la 0.1.0. `.gitattributes` garde notre changelog aux fusions.
- Reste pour l'étape 1 : l'entitlement `com.apple.security.virtualization` (la signature ad hoc
  suffit en local), et une icône à lui pour le distinguer de Willy dans le Dock.
- macOS seulement : Virtualization.framework n'existe pas ailleurs. CI et release ne construisent
  plus pour Windows (Hyper-V, plus tard peut-être).

## Étape 1 : la machine (L)

`src-tauri/src/machine/` pilote Virtualization.framework par les crates `objc2-virtualization`.

- **Image** : Debian 13 arm64 « genericcloud » au format `.raw` (Virtualization.framework ne lit pas le
  qcow2), téléchargée au premier lancement avec sa somme SHA-512 vérifiée, puis agrandie à 20 Go
  (fichier creux : la place n'est prise que si elle sert).
- **Premier démarrage** : cloud-init, avec une image de configuration faite par `hdiutil makehybrid`
  (fourni par macOS). Il installe Xfce sur X11 (plus simple que Wayland pour injecter clavier et souris
  et lire l'accessibilité), un utilisateur `willy` avec ouverture de session automatique, Chromium,
  les outils de base, et `willy-guest` (étape 2).
- **Matériel** : 4 cœurs, 4 Go de RAM au départ (réglable), réseau NAT, carte graphique virtio
  1440×900, clavier et souris virtio, socket vsock pour parler à `willy-guest`, Rosetta pour les
  binaires x86, et le dossier d'échange `~/WillyAgent/Échange` partagé en virtiofs.
- **Cycle de vie** : la machine démarre avec la première session qui en a besoin, se met en pause
  après un temps d'inactivité, s'arrête avec l'app. Son disque persiste : ce qu'il installe reste.
- **Place** : vérifier la place libre avant le téléchargement et l'afficher (image de 2 Go, environ
  8 Go après le premier démarrage).

## Étape 2 : `willy-guest` (L)

Petit programme Rust, compilé pour `aarch64-unknown-linux-musl`, livré dans l'app et posé dans la
machine par cloud-init. Il écoute sur vsock et répond à l'app :

- **Commandes** : lancer un shell, sortie en continu, arrêt de toute la descendance (même logique que
  `servers/process.rs`).
- **Fichiers** : lire, écrire, lister, chercher.
- **Écran** : capture PNG du bureau X11.
- **Entrées** : clavier et souris par XTest (pas besoin de `xdotool`).
- **Accessibilité** : arbre AT-SPI des fenêtres rendu en texte, éléments numérotés, comme ce que
  `browser/page.rs` fait pour une page web.
- Version annoncée à la connexion : l'app remplace `willy-guest` s'il est plus ancien qu'elle.

## Étape 3 : les outils de l'agent (M)

- **Où s'exécutent les outils** : `tools::execute` reçoit un exécuteur (`Hôte` ou `Machine`) au lieu
  d'un simple dossier racine. Dans WillyAgent, `bash`, `read_file`, `write_file`, `edit_file`,
  `grep`, `find_files`, `list_dir` et `server_*` visent la machine. Le dossier de travail par défaut
  est `/home/willy`.
- **Le navigateur** : Chromium tourne dans la machine ; `browser.rs` s'y connecte par le protocole
  DevTools, à travers vsock.
- **Nouveaux outils `computer_*`** : `computer_look` (arbre d'accessibilité en texte et capture),
  `computer_click` (par numéro d'élément ou par coordonnées), `computer_type`, `computer_key`,
  `computer_scroll`, `computer_drag`. Le texte d'abord : il suffit à un modèle sans vision. La capture
  est jointe quand le modèle lit les images (vérifier ce qu'en fait Qwen4 35B-A3B).
- **Autorisations** : dans la machine, tout est permis sans demander (Yolo par défaut, puisqu'elle
  est isolée). Le mode Manuel reste disponible.

## Étape 4 : l'écran dans l'app (M)

- **Regarder** : une fenêtre native avec `VZVirtualMachineView`, l'écran de la machine en direct, à la
  bonne cadence. Dans le fil, chaque `computer_look` garde sa capture comme aujourd'hui.
- **Reprendre la main** : la même fenêtre transmet ton clavier et ta souris. Tant que tu as la main,
  l'agent attend (sa prochaine action est mise en pause) ; « Rendre la main » le relance, avec un
  message disant ce que tu as fait.
- **État** : barre de la machine (allumée, en pause, RAM, disque, réseau) dans le panneau de droite.
- **Instantanés** : copie du disque par `clonefile` (APFS : instantanée, sans place prise au départ),
  machine en pause. Un instantané automatique par jour et avant chaque objectif, « Revenir à… » pour
  restaurer.

## Étape 5 : réseau (M)

- **Journal** : un proxy HTTP(S) dans l'app (requêtes `CONNECT` : on voit le domaine, pas le contenu),
  que la machine utilise par défaut, et un journal DNS. Page « Réseau » : domaines contactés, par
  session et par heure.
- **Limite connue** : l'agent est root dans sa machine et peut contourner le proxy. Une vraie
  contrainte demanderait une pile réseau à nous (le réseau de la VM passe alors par l'app, comme le
  font Lima et Podman) : à faire seulement si le journal ne suffit pas.
- **Interrupteur** : débrancher la carte réseau à chaud (la connexion de la carte se change machine
  allumée). Un clic dans la barre de la machine, et un outil pour qu'il te le demande.

## Étape 6 : autonomie (L)

- **Objectifs** : une liste d'objectifs longs (« surveille tel site et résume chaque lundi »,
  « monte un serveur de notes »), chacun avec sa session, son état et son journal de bord.
- **Réveils** : l'agent programme lui-même son prochain passage (dans une heure, chaque matin).
  L'app le relance à l'heure dite, même sans fenêtre ouverte (à voir : petit processus résident ou
  tâche `launchd`).
- **Mémoire** : un dossier `~/memoire` dans la machine, lu au début de chaque session, que l'agent
  tient à jour, comme `WILLY.md`.
- **Garde-fous** : budget par objectif (temps de travail, tokens), arrêt d'urgence global, et un
  résumé de ce qui a été fait depuis ta dernière visite.
- **Ce qu'on ne peut pas garantir** : une fois en ligne, rien n'empêche techniquement la machine
  d'envoyer un message ou de publier quelque chose. Les consignes lui demandent de passer par toi
  pour tout ce qui sort en ton nom, le journal réseau le montre après coup, l'interrupteur l'arrête.

## Questions encore ouvertes

1. Combien de RAM lui donner à côté de llama.cpp : 4 Go par défaut, à mesurer avec ton modèle chargé.
2. Le modèle lit-il les images ? Sinon `computer_*` reste en texte seul, ce qui marche pour la
   plupart des applications GTK, moins pour les jeux ou les vidéos.
3. Une seule machine pour toutes les sessions, ou une par objectif ? Proposé : une seule, avec un
   dossier de travail par objectif ; plusieurs machines plus tard si besoin.
4. Les outils de l'hôte (tes dossiers) restent-ils disponibles dans WillyAgent, en option et sur
   demande, ou WillyAgent ne voit-il ton Mac que par le dossier d'échange ? Proposé : dossier
   d'échange seulement.
