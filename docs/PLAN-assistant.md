# L'Assistant : Willy avec un ordinateur à lui (plan)

Plan du 15 décembre 2026.

**État (15 décembre 2026)** : étapes 0 à 7 faites : le fork, la machine, le mode Assistant,
`willy-guest`, les outils de l'Assistant dans la machine, son écran, son réseau et son autonomie.
Les questions ouvertes sont tranchées (fin du plan), et les dossiers du Mac se donnent sur
demande. Reste ce qui a été remis à plus tard dans chaque étape.

**Intégré à Willy 0.6.0 (15 décembre 2026).** Le fork, mené à part pour essayer, est refondu dans
Willy : même nom, mêmes données (`dev.willy.app`), mêmes mises à jour, Windows compris. L'Assistant
n'apparaît que sur un Mac Apple Silicon sous macOS 14 ou plus (`vz::supported`) ; ailleurs, Willy
n'a que Code. Le dossier d'échange devient `~/Willy/Échange`. Les noms internes à la machine
(`/opt/willyagent`, services `willyagent-*`) restent, pour qu'une machine déjà installée démarre.
L'étape 0 ci-dessous décrit le fork tel qu'il était.

**L'idée.** Willy en deux parties, comme la bascule Chat / Code de l'app
Claude. **Code**, c'est Willy tel quel : l'agent travaille dans tes dossiers de projet. **Assistant**,
c'est un chat pour le quotidien, moins tourné vers le code, où l'agent a sa propre machine : une VM Linux avec un bureau,
lancée par l'app elle-même. Dedans, il fait ce qu'il veut sans rien demander : installer des
logiciels, naviguer, écrire, lancer des serveurs, cliquer dans des applications graphiques, laisser
des tâches tourner. Ton Mac, lui, n'est pas touché. Tu regardes son écran quand tu veux, tu reprends
la main d'un clic. D'office, elle ne voit de ton Mac qu'un dossier d'échange ; un autre dossier,
elle te le demande.

**Décisions (15 décembre).**

- **Machine** : VM Linux par Virtualization.framework, le framework d'Apple, appelé depuis le Rust de
  l'app. Rien à installer (règle « pas de dépendance manuelle »). Écartés : une VM macOS (image de
  15 Go, disque de 40 Go, plus que les 30 Go libres) et Docker (dépendance à installer, isolation plus
  faible, bureau graphique bricolé).
- **Fork** : dépôt séparé `WillyAgent`, avec Willy en remote `upstream`, refusionné régulièrement.
  App distincte, installable à côté de Willy.
- **Internet** : ouvert, chaque connexion journalisée, interrupteur pour couper le réseau.
- **Deux parties** : la partie agentique est un assistant de tous les jours, en mode chat, à part
  de la partie Code (précisé par l'utilisateur le 15 décembre, avec la barre de titre de l'app
  Claude pour exemple).

| # | Étape | Taille | Dépend de |
|---|-------|--------|-----------|
| 0 | Le fork : dépôt, nom, identifiant, données, mises à jour | S | — |
| 1 | La machine : créer, démarrer, arrêter une VM Debian avec bureau | L | 0 |
| 2 | Le mode Assistant : bascule Code / Assistant, conversations de l'assistant en chat | M | 0 |
| 3 | `willy-guest`, l'agent dans la machine : commandes, fichiers, écran, clavier, souris | L | 1 |
| 4 | Les outils de l'Assistant visent la machine, et les outils `computer_*` | M | 2, 3 |
| 5 | L'écran de la machine dans l'Assistant, prise en main, instantanés | M | 2, 3 |
| 6 | Réseau : journal des connexions, interrupteur | M | 1 |
| 7 | Autonomie : objectifs longs, réveils, mémoire, garde-fous | L | 4 |

Premier jalon utilisable : étapes 0 à 5. Dans l'Assistant, tu discutes avec l'agent, il travaille
dans sa machine et tu le regardes faire. La partie Code ne change pas.

## Ce qui ne change pas

La boucle d'agent reste sur le Mac, dans l'app : `agent/`, `llm/`, sous-agents, plan, contexte,
résumés, sessions, MCP, superviseur. Dans l'Assistant, seuls les outils s'exécutent dans la machine ;
dans Code, rien ne change. Conséquence utile :
la clé de llama.cpp et les secrets de l'app ne vont jamais dans la VM ; la machine ne voit pas le
serveur de modèles.

## Étape 0 : le fork (S), faite

- Dépôt `AndyD9/WillyAgentic` (privé) à partir de `main` (0.5.2), `upstream` → Willy. Refusion de `upstream/main`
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

## Étape 1 : la machine (L), faite

`src-tauri/src/machine.rs` et `machine/` pilotent Virtualization.framework par les crates
`objc2-virtualization` ; Réglages → Machine (`src/components/machine/`) la prépare, la démarre,
l'éteint et la supprime.

- **Image** : Debian 13 arm64 « generic » (noyau complet : la version « genericcloud » risquait de
  ne pas avoir le pilote d'écran virtio), version 20261209 figée avec sa somme SHA-512 dans le code.
  Archive `.tar.xz` de 300 Mo, décompressée sans outil externe en disque brut creux de 20 Go.
- **Premier démarrage** : cloud-init, avec une ISO faite par `hdiutil makehybrid`. Utilisateur
  `willy` (sudo sans mot de passe, pas de mot de passe), Xfce sur X11 avec ouverture de session
  automatique par lightdm, Chromium, la langue, le clavier et le fuseau du Mac.
- **Matériel** : 4 cœurs et 4 Go (réglables), NAT, écran virtio 1440×900, clavier et souris USB,
  prise vsock (pour `willy-guest`), console série dans `console.log`.
- **Dossiers partagés** (virtiofs) : `system/` (fichiers d'état et script de démarrage déposé par
  l'app à chaque démarrage, modifiable sans réinstaller) et `~/Willy/Échange` (au temps du fork `~/WillyAgent/Échange`), vu comme
  `~/Échange` dans la machine.
- **États suivis** : démarrage vu, installation finie, bureau prêt (la session Xfce de `willy` est
  ouverte). La machine s'éteint proprement avec l'app (10 s, puis de force).
- **Essai de bout en bout** (`machine::tests::real_machine…`, ignoré par défaut), passé le 15
  décembre : préparation et premier démarrage jusqu'au bureau en 4 min 36, 3,8 Go écrits ; ensuite
  le bureau est prêt en moins de 10 s.
- **Pas fait, reporté** : Rosetta pour les binaires x86 (l'enregistrement binfmt doit passer après
  le montage du partage), la mise en pause quand l'agent ne s'en sert pas (étape 4, quand les outils
  l'utiliseront), l'image gardée pour réinitialiser sans retélécharger. Le bureau n'a pas encore été
  vu à l'écran : c'est l'étape 5.

## Étape 2 : le mode Assistant (M), faite

- **La bascule** : deux boutons en haut de la barre latérale, après les boutons de la fenêtre de
  macOS : Assistant (bulle) et Code (`</>`). La partie choisie est gardée d'un lancement à l'autre,
  et chacune rouvre sa dernière session ; ouvrir une session par la palette amène dans sa partie.
- **Code** : l'app d'avant, sans changement.
- **Assistant** : une liste de conversations sans projet, un fil et la zone de saisie. Ce sont des
  sessions d'un projet caché (id `assistant`, dossier `assistant/` dans les données de l'app),
  absent de la liste des projets : pas de changement de schéma, et le stockage, le contexte, les
  résumés et les titres servent tels quels.
- **Côté agent** (`store.is_assistant`) : prompt d'assistant du quotidien (`prompt::assistant_text`),
  ni skills, ni `/init`, ni `/plan`, ni consigne du mode Yolo (ses outils : étape 4) ; la jauge de contexte
  compte ce prompt-là.
- **Côté interface** : pas de panneau latéral, de terminal, d'en-tête de projet, de mode
  d'autorisation, de « @ » ni de commandes ; le moteur reste le modèle local (pas d'agent CLI).
- **Pas encore** : l'état de la machine dans un coin de l'Assistant (avec l'étape 5, quand on la
  verra), et un prompt qui parle de sa machine (avec l'étape 4, quand il pourra s'en servir).

## Étape 3 : `willy-guest` (L), faite

`src-tauri/src/machine/guest.py` (dans la machine) et `guest.rs` (client dans l'app).

- **Python plutôt que Rust**, contrairement à ce qui était prévu : Python est déjà dans l'image
  Debian (cloud-init en dépend), donc pas de chaîne de compilation croisée vers Linux à installer
  ni de binaire à livrer. L'app réécrit le script dans le dossier partagé à chaque démarrage : la
  version de la machine suit toujours celle de l'app, sans vérification de version.
- **Lancement** : le script de démarrage (root) installe ce qui manque (xdotool, python3-pil,
  python3-pyatspi ; aussi dans cloud-init pour une machine neuve), écrit le service
  `willy-guest` (sous `willy`, sur l'écran `:0`) et le relance, avant d'attendre la session Xfce.
- **Protocole** : vsock port 7322, une connexion par demande, une ligne JSON envoyée, des lignes
  JSON reçues, la dernière avec `ok`. `exec` envoie sa sortie au fil de l'eau ; fermer la
  connexion tue la commande et sa descendance (groupe de processus). Côté Mac, `Vm::connect`
  passe par `VZVirtioSocketDevice` et rend un descripteur dupliqué.
- **Opérations** : `hello`, `exec` (délai possible), `read`, `write` (atomique), `list`,
  `screenshot` (PNG par Pillow, réduite à une largeur), `input` (cliquer, défiler,
  glisser, taper, touches ; par xdotool plutôt que XTest à la main, plus sûr pour l'Unicode), `look`
  (arbre AT-SPI des fenêtres affichées, éléments numérotés ; un geste peut viser un numéro).
- **Essai** sur la vraie machine passé le 15 décembre : terminal ouvert, vu dans l'arbre, commande
  tapée au clavier, capture lue.
- **Corrigé en passant** : la machine restait en anglais (cloud-init règle la langue avant
  d'installer de quoi la générer, et elle était écrite en dur). Elle suit maintenant la langue du
  Mac (`AppleLocale`), générée par le script de démarrage s'il le faut. Le panneau Xfce, créé au
  premier démarrage, garde ses libellés anglais.
- **Pas vérifié** : l'arbre d'accessibilité de Chromium (l'étape 4 passe de toute façon par son
  protocole DevTools pour le web), et l'installation des paquets par cloud-init sur une machine
  neuve (le script de démarrage les installe de toute façon s'ils manquent).

## Étape 4 : les outils de l'Assistant (M), faite

- **Où** : `src-tauri/src/machine/tools.rs`, plutôt qu'un exécuteur passé à `tools::execute` : le
  chemin des outils de Code ne change pas (fusions avec Willy plus simples). `agent::dispatch`
  envoie tout outil d'une conversation de l'Assistant à `run_in_machine`. Ce qui se partage avec
  Code est sorti en fonctions pures dans `tools` : lignes numérotées, remplacement tolérant,
  compte rendu d'une commande.
- **Outils** : `bash`, `read_file`, `write_file`, `edit_file`, `list_dir`, `find_files`, `grep`
  (mêmes arguments qu'en Code, chemins depuis `/home/willy`), et `computer_look`, `computer_click`,
  `computer_type`, `computer_key`, `computer_scroll`, `computer_drag`. Chaque geste rend l'écran
  d'après : l'arbre numéroté en texte (suffit à un modèle sans vision) et la capture, gardée pour le
  fil et montrée au modèle s'il lit les images. Pas de `server_*`, ni de `task` ou `todo_write`.
- **Le web** : Chromium dans la machine, ouvert par `bash` avec `--force-renderer-accessibility` :
  sa page entière est dans l'arbre (vérifié). Le passage par le protocole DevTools à travers vsock,
  prévu ici, n'a pas été nécessaire ; à reconsidérer si l'arbre ne suffit pas.
- **Machine à la demande** : `Machine::ready_guest` la démarre ou la sort de pause, attend le
  bureau (3 min, 30 au premier démarrage) et `willy-guest`, avec un avis dans le fil. Machine non
  préparée : l'outil le dit, l'utilisateur la prépare dans Réglages → Machine.
- **Autorisations** : aucune demande dans la machine. Le mode Manuel n'y est pas proposé.
- **Prompt** : il présente la machine, le dossier d'échange comme seul pont avec le Mac, bash
  avant l'écran, `computer_look` avant d'agir, et l'interdiction de taper mots de passe ou moyens
  de paiement.
- **Essai** avec Qwen4 35B-A3B (llama.cpp) et la vraie machine, le 15 décembre : machine allumée par
  l'outil, fichier écrit dans le dossier d'échange, terminal ouvert, titre de fenêtre lu dans
  `computer_look`.
- **En passant** : `willy-guest` donne aux programmes la langue de la machine, et les traductions
  de Chromium sont installées.

## Étape 5 : l'écran dans l'Assistant (M), faite

- **Regarder** : `machine/screen.rs`, une fenêtre AppKit avec `VZVirtualMachineView`, ouverte par
  « Voir l'écran ». La vue marche avec la file propre de la VM (pas besoin de la file principale :
  vérifié). Un calque vide posé dessus arrête souris et clavier tant que l'utilisateur regarde.
- **Reprendre la main** : « Prendre la main » efface le calque. L'agent attend avant toute action
  dans la machine (`Machine::await_control`, avec un avis dans le fil). « Rendre la main », avec
  un mot facultatif sur ce que l'utilisateur a fait, ou fermer la fenêtre, le relance ; son action
  suivante commence par ce mot.
- **État** : pas de panneau de droite dans l'Assistant ; la barre est dans l'en-tête de la
  conversation : état, RAM et disque vus de la machine (`stats` de willy-guest, toutes les 5 s),
  Internet, et les boutons. La coupure du réseau viendra à l'étape 6.
- **Instantanés** : `machine/snapshots.rs`, `clonefile` du disque et des variables EFI. Un par jour,
  pris au démarrage machine éteinte (état propre), sept gardés ; à la main machine allumée :
  `sync` dans la machine, pause, `fsync` du disque, copie, reprise. « Revenir… » éteint la machine
  puis remet les fichiers (clone à côté, puis renommage). L'instantané « avant chaque objectif »
  attend les objectifs (étape 7). Une machine allumée plus d'un jour d'affilée n'a pas son
  instantané du jour : à reprendre avec l'autonomie.
- **Vérifié** dans l'app (`pnpm tauri dev`) : écran en direct, fenêtre « tu regardes » / « tu as
  la main », l'agent qui attend puis repart à la fermeture de la fenêtre, instantané automatique
  au démarrage et instantané machine allumée.

## Étape 6 : réseau (M), faite

- **Journal** : `machine/network.rs`. Le proxy n'écoute pas sur le réseau du Mac : willy-guest
  ouvre `127.0.0.1:3128` dans la machine et relaie chaque connexion par vsock (port 7323) à l'app,
  qui lit la requête (`CONNECT` ou HTTP simple), note le domaine et ouvre la connexion. Le démarrage
  pose le proxy dans `/etc/environment` et la configuration d'apt ; Chromium le suit (vérifié).
  Les adresses propres au Mac (boucle locale, lien local) sont refusées : la machine ne les voit
  pas autrement. Journal en JSON Lines (`reseau.jsonl`, 5 Mo puis un ancien fichier), attribué à
  la dernière conversation de l'Assistant à avoir agi dans la machine. Page « Réseau » des
  réglages : par heure, domaine et conversation, sur l'heure, le jour ou la semaine.
- **Journal DNS : pas fait.** Il demanderait un serveur DNS dans la machine (port 53, donc root,
  alors que willy-guest tourne sous `willy`) ou une pile réseau à nous. Ce qui suit le proxy est
  déjà noté par domaine ; ce qui le contourne ne l'est pas. À reprendre avec la limite ci-dessous.
- **Limite connue** : l'agent est root dans sa machine et peut contourner le proxy. Une vraie
  contrainte demanderait une pile réseau à nous (le réseau de la VM passe alors par l'app, comme le
  font Lima et Podman) : à faire seulement si le journal ne suffit pas.
- **Interrupteur** : `Vm::set_network` débranche la carte réseau à chaud, et le proxy refuse tout
  (vsock ne passe pas par la carte). Gardé dans `machine.json` pour les démarrages suivants. Dans
  la barre de la machine et la page Réseau ; l'outil `request_internet` demande à l'utilisateur de
  rebrancher, par la carte d'autorisation habituelle. Rebranché, le proxy repart tout de suite ;
  en direct, la machine met jusqu'à une minute à retrouver son adresse.
- **Vérifié** sur la vraie machine (HTTPS, HTTP, adresse du Mac refusée, coupure et retour) et
  avec Qwen4 35B-A3B : Internet coupé, le modèle demande à le rebrancher en disant pourquoi, puis
  lit la page.

## Étape 7 : autonomie (L), faite

- **Objectifs** : `objectives.rs`. Un objectif est une conversation de l'Assistant (créée par
  « Nouvel objectif », son but en premier message), avec son état (actif, en pause, fini), son
  journal de bord (500 lignes gardées, les 12 dernières dans le prompt), son budget et son
  prochain réveil. Dans `assistant/objectifs.json`.
- **Réveils** : l'agent les programme (`schedule_wake` : dans N minutes, à une heure locale ou une
  date, répétés chaque heure, jour ou semaine ; un seul à la fois). L'app regarde toutes les 20 s.
  **Pas de `launchd`** : l'app doit tourner. Avec un réveil en attente, fermer la fenêtre la cache
  au lieu de quitter ; un réveil manqué app fermée part au lancement suivant, signalé en retard.
  Un petit processus résident ne vaut le coup que si ça gêne à l'usage. Le texte du réveil donne
  l'heure : sans elle, un réveil avancé faisait croire au modèle que son horloge retardait.
- **Mémoire** : `~/memoire`, un dossier partagé gardé sur le Mac (`machine/memoire`), monté par le
  script de démarrage (donc aussi sur une machine d'avant). L'app lit `MEMOIRE.md` (16 Ko au plus)
  sans démarrer la machine et le met dans le prompt de chaque conversation de l'Assistant, avec le
  nom des autres fichiers. Hors des instantanés (ils ne copient que le disque) ; effacée avec la
  machine.
- **Garde-fous** : budget par jour en minutes de travail seul (le tour d'un réveil est arrêté au
  bout, le réveil suivant reporté au lendemain) ; les tours que tu lances ne comptent pas, ni
  « Réveiller ». Pas de budget en tokens : le temps suffit avec un modèle local. Arrêt d'urgence
  (accueil et palette) : objectifs en pause, tours de l'Assistant arrêtés, machine en pause.
  « Depuis ta dernière visite » sur l'accueil, à partir du journal non lu.
- **Pendant un réveil**, personne ne regarde : la consigne lui dit de noter ses questions au
  journal. Une demande d'Internet (`request_internet`) attend ta réponse jusqu'à la fin du budget.
- **Ce qu'on ne peut pas garantir** : une fois en ligne, rien n'empêche techniquement la machine
  d'envoyer un message ou de publier quelque chose. Les consignes lui demandent de passer par toi
  pour tout ce qui sort en ton nom, le journal réseau le montre après coup, l'interrupteur l'arrête.
- **Vérifié** avec Qwen4 35B-A3B et la vraie machine : premier tour (travail, journal, réveil
  quotidien à 8 h, mémoire tenue), puis un réveil qui relance un tour seul, compté dans le budget.

## Questions tranchées (15 décembre 2026)

1. **RAM** : 4 Go par défaut, à côté de llama.cpp. Gardé.
2. **Images** : ton modèle les lit (le serveur charge `--mmproj`). Willy le voit tout seul
   (`/props` de llama.cpp, réglage « Auto ») et envoie les captures de `computer_*` au modèle.
   Vérifié avec Qwen4 35B-A3B.
3. **Une machine ou plusieurs** : une seule pour le moment, un dossier par objectif
   (`~/objectifs/…`).
4. **Tes dossiers** : le dossier d'échange d'office, les autres sur demande, comme dans Code.
   `machine/folders.rs` : l'agent demande un dossier (`request_folder` : chemin, raison, écriture
   ou non) sur la carte d'autorisation ; accepté, il apparaît dans `~/Mac/<nom>`, en lecture seule
   sauf accord pour écrire. Un seul appareil virtiofs (`mac`) avec un partage multiple, remplacé
   machine allumée (`VZVirtioFileSystemDevice.setShare`). Juste après, la machine répond
   « Opération non permise » ou « introuvable » un court instant : l'outil attend que le dossier
   réponde. Jamais le dossier personnel entier, `~/Library`, les dossiers cachés, les données de
   l'app, ni rien hors du dossier personnel ou de `/Volumes`, même avec ton accord. Vérifié sur la
   vraie machine (lecture, refus d'écrire, écriture, retrait) et avec Qwen4.
