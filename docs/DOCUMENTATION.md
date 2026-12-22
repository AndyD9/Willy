# Willy — documentation complète

Le [README](../README.md) présente Willy en quelques lignes. Ici, tout le détail : installation depuis
les sources, serveurs de modèles, mode script, pilotage par MCP, l'Assistant et sa machine, agents CLI,
architecture, fonctions et tests.

## Lancer

```bash
pnpm install
pnpm tauri dev
```

Le mode développement a sa propre base (`willy-dev.db`, copiée de celle de l'app au premier
lancement) : les essais ne touchent pas aux vraies sessions.

Pour regarder l'interface sans Tauri, serveur de développement lancé :
`http://localhost:1420/docs/captures.html` l'affiche dans un navigateur, avec un backend simulé et des
données de démo (dont les maquettes du canevas, `docs/demo-design/`, que Vite sert avec le script de
retouche comme le ferait Willy). Une commande de plus dans l'interface s'ajoute aussi à ce backend :
`src/captures.test.ts` compare les deux listes. La scène `#reprise` montre une fenêtre ouverte en plein tour. La scène `#connecteurs` montre la question posée avant de lancer ceux d'un projet. `sh scripts/captures.sh` s'en sert pour refaire les captures du README (il faut
Chrome). L'app sur Mac tourne dans WebKit, qui ne dessine pas tout comme Chrome (les menus déroulants, par
exemple) : `swift scripts/webkit-shot.swift '<url>#<scène>' sortie.png` photographie la page dans ce moteur.

Pour une app installable (`Willy.app` et `.dmg`, Apple Silicon, signature ad hoc) :

```bash
TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/willy.key)" pnpm tauri build
open src-tauri/target/release/bundle/dmg
```

La clé signe les paquets de mise à jour : sans elle, le build s'arrête à la fin.

L'app n'est pas notarisée : au premier lancement, macOS la bloque. Clic droit sur Willy.app →
**Ouvrir**, ou Réglages Système → Confidentialité et sécurité → **Ouvrir quand même**.

**Signer l'app** (macOS), pour supprimer cet avertissement : il faut un compte Apple Developer (99 $/an) et
un certificat « Developer ID Application ». `release.yml` signe et notarise dès que ces six secrets GitHub
existent, tous ensemble : `APPLE_CERTIFICATE` (le `.p12` en base64), `APPLE_CERTIFICATE_PASSWORD`,
`APPLE_SIGNING_IDENTITY` (« Developer ID Application: … »), `APPLE_ID`, `APPLE_PASSWORD` (un mot de passe
d'application) et `APPLE_TEAM_ID`. Jamais essayé, faute de compte : vérifier la première app signée, machine de l'Assistant
comprise, avant de publier, puis retirer les consignes « clic droit → Ouvrir » (ici, README, texte de la release).

Pour Windows et macOS, le plus simple est la dernière [release](https://github.com/AndyD9/Willy/releases/latest) :
`Willy_*_x64-setup.exe` ou `Willy_*_aarch64.dmg`. L'installateur Windows n'est pas signé : SmartScreen
demande « Informations complémentaires » → **Exécuter quand même**. Pour un build d'essai Windows sans
publier : onglet **Actions** → « Build Windows » → **Run workflow**, puis l'artefact « Willy-windows ».
Sous Windows, l'outil `bash` passe par le bash de Git for Windows s'il est installé, sinon par
PowerShell. Un programme installé pendant que Willy tourne (Claude Code, Codex, Node, Git…) est
trouvé sans relancer Willy : il relit le PATH du système avant chaque lancement. L'app installée ne
tourne qu'en un exemplaire : la relancer réaffiche sa fenêtre.

Sous Linux (x86_64) : `Willy_*_amd64.deb` pour Debian et Ubuntu, ou `Willy_*_amd64.AppImage` pour les
autres distributions. L'AppImage demande FUSE 2 (`sudo apt install libfuse2t64` sur Ubuntu 24.04,
`libfuse2` avant). Les paquets sont construits sur Ubuntu 22.04 et s'installent sur les distributions
plus récentes. Les secrets vont dans le trousseau du bureau (GNOME Keyring ou KWallet, par Secret
Service) ; sans trousseau, dans `secrets.json`, lisible par toi seul. L'Assistant et « Garder éveillé »
n'existent que sur Mac. Pour construire Willy soi-même, il faut d'abord les bibliothèques de Tauri :

```bash
sudo apt install libwebkit2gtk-4.1-dev libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev libdbus-1-dev
```

### Mises à jour

Willy vérifie au démarrage, puis toutes les 6 heures, s'il existe une release plus récente. Si oui, une
carte en bas de la barre latérale propose **Installer et redémarrer** (sous Windows, l'installateur
tourne sans questions ; sous Linux, le `.deb` demande ton mot de passe, l'AppImage se remplace seule). Vérification à la main : ⌘K → « Rechercher des mises à jour ».

Publier une version (Windows, macOS et Linux sont construits sur GitHub, en brouillon jusqu'à ce que
les trois soient prêts) :

```bash
npm version patch
git push --follow-tags
```

`npm version` change la version de `package.json` (que reprend l'app), fait des nouveautés en
attente (`UPCOMING`, dans `src/changelog.ts`) l'entrée de cette version, reporte le numéro dans
`src-tauri/Cargo.toml`, commite et crée le tag `v…`. Il s'arrête s'il n'y a rien en attente.

Le numéro ne change qu'à ce moment-là, jamais dans une PR : chaque changement visible ajoute
seulement sa ligne à `UPCOMING`. Le choix du numéro suit un semver lent : `patch` par défaut
(corrections et petits ajouts), `minor` pour une version qui apporte une capacité marquante, `major`
quand une mise à jour casse quelque chose pour qui l'installe (données, réglages).
Une fois pour toutes, la clé privée doit être dans les secrets du dépôt :
`gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/willy.key`. Garde une copie de cette clé : sans
elle, les Willy installés ne pourront plus accepter de mise à jour.

Il faut un serveur de modèles, à régler dans **Réglages** → **Modèles** : llama.cpp, Ollama, LM Studio ou
vLLM chez toi, ou un fournisseur en ligne avec ta clé (voir plus bas).

Avec llama.cpp, lance `llama-server` avec `--jinja` (indispensable pour les appels d'outils). Dans les
réglages, choisis « llama.cpp », mets l'URL (`http://localhost:8080/v1`) et la clé si tu utilises
`--api-key`. Willy lit sur `/props` la taille du contexte (`-c`) et le nombre de slots (`--parallel`),
qui fixe combien de sous-agents tournent en même temps.

Ces valeurs sont relues avant chaque tour, pas seulement dans les réglages : si tu relances le serveur
avec un autre contexte ou un autre `--parallel`, Willy suit. Il fait de même avec le contexte du modèle
chargé dans LM Studio (`/api/v0/models`), la limite annoncée par vLLM (`max_model_len`) et, pour Ollama,
le contexte maximal de chaque modèle (`/api/show`), qui plafonne celui que Willy demande pour lui, sans
toucher au réglage du serveur. Un serveur qui
n'annonce rien garde les valeurs des réglages. Si deux rôles utilisent deux modèles sur le même serveur, chacun
travaille avec le contexte de son modèle.

### Un fournisseur en ligne, avec ta clé

Réglages → **Modèles** → « Ajouter un serveur » propose **Venice**, **OpenRouter** et **Refuseless** ; « Autre »
convient à toute API au format OpenAI. Tu crées le compte et la clé chez le fournisseur, qui te facture à
l'usage : ces conversations sortent de chez toi.

- **La clé** va dans le trousseau du système (sans trousseau : `~/.willy/secrets.json`), jamais dans les réglages ni
  dans l'interface une fois enregistrée. Elle ne part qu'à l'adresse pour laquelle tu l'as saisie : changer
  l'adresse du serveur la fait oublier. Les clés des versions précédentes, écrites en clair dans la base, y sont
  déplacées au premier lancement.
- **La vérification** : chez ces trois fournisseurs, « Tester et enregistrer » dit tout de suite si la clé est
  refusée, sans rien dépenser.
- **Le modèle** : sur la fiche d'un bot, Willy montre le contexte et le prix que le fournisseur annonce, et si le modèle
  sait se servir d'outils. Quand le fournisseur ne le dit pas, « Vérifier » lui pose une courte question. Un modèle qui
  ne sait pas discute seulement : il ne lit ni ne modifie aucun fichier, et Willy le dit là où on choisit le bot.
- **Les tokens** : ce que chaque bot a lu et écrit dans la session chez un fournisseur en ligne est sous le contexte, en bas
  de la barre latérale, et en détail dans le panneau de la session. Les vecteurs de la recherche par le sens n'y
  sont pas : l'index sert à tout le projet.
- **Serveur occupé** : s'il demande d'attendre 30 s au plus, Willy attend et réessaie, deux fois.

## Lancer Willy depuis un script

Willy peut travailler sans fenêtre, comme un script : un autre programme (Claude Code, un
orchestrateur, une tâche planifiée) écrit un fichier d'instructions, lance Willy, et récupère
un résumé quand c'est fini. Le modèle et le serveur sont ceux des réglages de l'app.

```bash
willy run tache.md --dir ~/code/mon-projet --mode auto --json
```

- **Avancement** sur la sortie d'erreur, **résultat** sur la sortie standard : le résumé de
  l'agent, ou avec `--json` un objet `{status, summary, files_changed, plan, session_id}`.
  `--out resultat.json` l'écrit aussi dans un fichier.
- **Personne ne peut répondre** : l'agent ne pose pas de question et fait des choix raisonnables.
  Ce que le mode n'autorise pas est refusé, et l'agent le signale dans son résumé.
  `--mode read` (lecture seule), `auto` (modifie les fichiers, pas de shell, par défaut) ou
  `full` (tout, shell compris).
- **Connecteurs du projet** : seulement si tu les as déjà autorisés dans l'app ; sinon la commande le dit et fait sans.
- **Codes de sortie** : 0 terminé, 1 erreur, 2 mauvais arguments, 3 plan resté inachevé.
- La session est enregistrée comme les autres : on peut la rouvrir dans l'app pour voir le détail.
- `willy run -` lit les instructions sur l'entrée standard ; `willy run --help` liste les options.

Dans l'app, le mode **Yolo** (sélecteur sous la zone de saisie, en violet) fait la même chose dans
une session : aucune question, tout est autorisé, plan et sous-agents enchaînés, vérifications, puis
un résumé. Joins ton fichier d'instructions avec `@`. Yolo reste propre à la session : les nouvelles
sessions gardent le mode par défaut.

Le programme `willy` est dans l'app : `/Applications/Willy.app/Contents/MacOS/willy` sur macOS,
l'exécutable du dossier d'installation sur Windows (avec `--out` si la sortie ne s'affiche pas).

## Piloter Willy depuis Claude, ChatGPT ou une autre app MCP

Toute app qui parle MCP (Claude Code, Claude Desktop, l'app ChatGPT, Codex, Gemini CLI, OpenCode,
VS Code, Cursor, LM Studio…) peut faire travailler le modèle local de Willy et le superviser : elle
lance une session, regarde ce que fait le modèle, le recadre en cours de route, répond aux demandes
d'autorisation (avec la raison d'un refus, transmise au modèle) et relit le diff. Le gros du travail
se fait en local ; l'app passe par son propre compte, sans clé d'API.

Réglages → **Pilotage** : activer le serveur MCP de Willy (sur 127.0.0.1 seulement, avec un jeton),
choisir l'app et copier l'entrée affichée. L'app lance `willy mcp`, une passerelle stdio qui relit
port et jeton dans les réglages de Willy : rien de secret dans sa config. Par exemple :

```bash
claude mcp add --scope user willy -- "/Applications/Willy.app/Contents/MacOS/willy" mcp
```

Pour l'app ChatGPT sur Mac (et Codex), dans `~/.codex/config.toml`, puis relancer ChatGPT :

```toml
[mcp_servers.willy]
command = "/Applications/Willy.app/Contents/MacOS/willy"
args = ["mcp"]
```

Une app qui ne lance pas de programme se branche en HTTP : `http://127.0.0.1:<port>/mcp`, en-tête
`Authorization: Bearer <jeton>` (choix « HTTP » dans les réglages).

Ensuite, dans l'app : « fais corriger tel bug par Willy et vérifie ». Les outils `willy_*` lancent et
suivent une session (`willy_start`, `willy_wait`), la recadrent (`willy_send`), répondent aux demandes
(`willy_permission`) et montrent le diff (`willy_changes`). Pas de fusion ni de suppression : elles
restent à toi. La session s'affiche en direct dans l'app, les messages du superviseur marqués comme
tels ; tu peux y écrire aussi, et **Reprendre la main** lui retire l'accès. L'app doit rester ouverte.
Conception et suite : [docs/PLAN-superviseur.md](PLAN-superviseur.md).

## Willy depuis un téléphone

En préparation ([plan](PLAN-mobile.md)) : l'app du téléphone existe (`mobile/`), mais n'a tourné que dans
une fenêtre, sur un Mac. La section Réglages → **Téléphone** ne se montre donc que dans une version de
développement, et une version publiée n'écoute rien.

- **Ajouter** : le Mac affiche un QR code valable deux minutes et une seule fois, puis demande de
  confirmer le téléphone qui l'a lu. Sans téléphone ajouté, rien n'écoute.
- **Liaison** : chiffrée d'une clé à l'autre (iroh), en direct si possible, sinon par un relais public
  qui ne peut pas la lire. Aucun port à ouvrir, aucun compte. La clé du Mac est dans le trousseau.
- **Droits** : une liste fermée (`remote/src/protocol.rs`). Lire projets, sessions et modifications ;
  écrire, créer une session ou un objectif, arrêter ; répondre oui ou non à une demande, jamais
  « toujours ». Ni terminal, ni réglages, ni connecteurs, ni secrets, ni suppression, ni mode.
- **Retirer** un téléphone coupe sa liaison aussitôt.

- **Hors liaison**, l'app montre le dernier état connu et son heure. Un message écrit attend le retour du
  Mac et ne part qu'une fois ; un accord ne se donne qu'en direct.
- **Face ID** avant d'autoriser quoi que ce soit, sauf la modification d'un fichier ordinaire du projet :
  c'est le Mac qui le dit. Une longue demande se lit jusqu'en bas avant de pouvoir être autorisée.

L'app dans une fenêtre, sur le Mac, à relier avec « Copier le lien » (pas de Face ID ni d'appareil photo) :

```bash
pnpm mobile:tauri dev
```

Ses écrans seuls, avec un Mac simulé : `pnpm mobile:dev`, puis `http://localhost:1450/apercu.html` (le
fragment choisit la scène : `#calme`, `#coupe`, `#seul`, `#nombre`, `#refuse`). Et la liaison seule, en ligne de commande :

```bash
cd src-tauri && cargo run -p willy-remote --example phone -- /tmp/faux-telephone 'willy://telephone/…'
```

## L'Assistant

**Assistant**, dans la barre latérale, ouvre l'Assistant ; une session d'un dossier ouvre Code. La partie
choisie et la dernière conversation ouverte de chacune sont gardées. Les conversations de l'Assistant
sont des sessions d'un projet caché (`assistant`, dans les données de l'app) : même boucle d'agent,
mêmes modèles locaux, même historique et mêmes résumés que Code, mais un prompt d'assistant du
quotidien, et des outils qui agissent dans **sa machine**, jamais sur ton Mac : `bash`, les outils
de fichiers (mêmes noms qu'en Code, chemins depuis `/home/willy`) et `computer_look`,
`computer_click`, `computer_type`, `computer_key`, `computer_scroll`, `computer_drag` (arbre
d'accessibilité numéroté et capture d'écran, rendus après chaque geste). Le web passe par Chromium,
dans la machine. Le premier outil allume la machine si elle est éteinte (ou la sort de pause) et
attend son bureau ; elle doit avoir été préparée une fois dans Réglages → Machine. Rien n'y demande
d'autorisation : elle est séparée de ton Mac, dont elle ne voit que le dossier d'échange et les
dossiers que tu lui as donnés. Ni
commandes, ni skills, ni agent CLI, ni panneau latéral, terminal ou mode d'autorisation autour du fil.

Essai avec un vrai modèle (un serveur compatible OpenAI, réglé par `WILLY_TEST_*`) et la vraie machine :

```bash
cd src-tauri && WILLY_TEST_PROVIDER=openai WILLY_TEST_URL=http://127.0.0.1:8091 cargo test --lib real_model_uses_its_computer -- --ignored --nocapture
```

## La machine

Réglages → **Machine**. « Préparer la machine » télécharge l'image officielle de Debian 13 pour
arm64 (300 Mo, version figée et vérifiée par sa somme SHA-512) et en fait le disque de la
machine. « Démarrer » la lance avec Virtualization.framework, le framework d'Apple : rien à
installer. Au premier démarrage, elle installe le bureau Xfce et Chromium (environ 1,5 Go depuis
les dépôts Debian, quelques minutes) ; ensuite son bureau est prêt en une dizaine de secondes.

- **Où** : `~/Library/Application Support/dev.willy.app/machine/` (disque creux de 20 Go au plus,
  environ 4 Go réellement écrits après l'installation). « Supprimer la machine » efface tout.
- **Dedans** : l'utilisateur `willy`, sans mot de passe, administrateur (`sudo`), session ouverte
  automatiquement ; la langue, le clavier et le fuseau du Mac. Internet par le NAT de macOS.
- **Dossier d'échange** : `~/Willy/Échange` sur le Mac, `~/Échange` dans la machine. C'est le
  seul dossier de ton Mac qu'elle voit d'office.
- **Dossiers du Mac**, sur demande : l'agent en demande un avec `request_folder` (chemin, raison,
  écriture ou non), tu réponds sur la carte d'autorisation, et il apparaît dans `~/Mac/<nom>`,
  machine allumée. Lecture seule sauf accord pour écrire. Réglages → Machine → Dossiers partagés :
  la liste, les droits, en donner un toi-même, en retirer. Jamais ton dossier personnel entier,
  `~/Library`, les dossiers cachés, ni rien hors de ton dossier personnel ou de `/Volumes`
  (`machine/folders.rs`). Gardés dans `machine.json`.
- **Ressources** : 4 cœurs et 4 Go de mémoire par défaut, modifiables machine éteinte.
- **willy-guest** : l'agent dans la machine, par lequel l'app la pilote. Un script Python
  (`src-tauri/src/machine/guest.py`, Python est déjà dans Debian) que l'app y dépose à chaque
  démarrage ; il écoute sur vsock (port 7322) et sait lancer des commandes (sortie au fil de
  l'eau), lire, écrire et lister des fichiers, faire une capture de l'écran, lire l'arbre
  d'accessibilité des fenêtres (éléments numérotés) et jouer clavier et souris avec xdotool.
  Les outils de l'Assistant passent par lui ; ses paquets (xdotool, Pillow, AT-SPI, et les traductions
  de Chromium) s'installent d'eux-mêmes au démarrage s'il en manque.
- **L'écran** : dans une conversation de l'Assistant, la barre de l'en-tête donne l'état de la
  machine, sa mémoire et son disque. « Voir l'écran » ouvre une fenêtre avec l'écran en direct
  (`VZVirtualMachineView`) : tu regardes, ta souris et ton clavier n'y passent pas. « Prendre la
  main » te les donne ; l'agent attend alors avant sa prochaine action. « Rendre la main » (ou
  fermer la fenêtre) le relance, avec ce que tu as écrit pour lui sur ce que tu as fait.
- **Instantanés** : copies du disque par `clonefile` (APFS : instantanées, sans place au départ).
  Une par jour se prend au démarrage, machine encore éteinte ; les sept dernières sont gardées.
  Réglages → Machine en prend une à la main (machine allumée : écritures vidées, pause le temps
  de la copie) et y revient (la machine est éteinte d'abord).
- **Réseau** : tout ce qui, dans la machine, suit le proxy de son environnement (curl, apt,
  Chromium, pip…) passe par `127.0.0.1:3128`, que willy-guest relaie par vsock à l'app. L'app note
  le domaine demandé (des requêtes HTTPS, le domaine seulement, pas le contenu) et ouvre la
  connexion elle-même ; elle refuse les adresses propres au Mac (`127.0.0.1`…). Réglages →
  **Réseau** : le journal par heure, domaine et conversation (`reseau.jsonl`, dans le dossier de la
  machine), et l'interrupteur. Couper Internet débranche la carte réseau de la machine (à chaud) et
  ferme le proxy ; l'agent peut alors demander à le rebrancher (`request_internet`, avec sa
  raison). Limite : l'agent est administrateur de sa machine et peut se passer du proxy tant
  qu'Internet est branché.
- **Mémoire** : `~/memoire` dans la machine, gardé sur le Mac (`machine/memoire`, monté à chaque
  démarrage). L'app donne `MEMOIRE.md` au modèle au début de chaque conversation de l'Assistant,
  sans démarrer la machine, avec le nom des autres fichiers. L'accueil de l'Assistant l'ouvre dans
  le Finder (« Sa mémoire »).
- **Objectifs** (« Nouvel objectif ») : une conversation que l'Assistant mène seul. Il a trois
  outils de plus : `schedule_wake` (dans N minutes, à « HH:MM » ou à une date, répété chaque heure,
  jour ou semaine), `objective_log` (journal de bord) et `objective_done`. L'app le relance à
  l'heure dite tant qu'elle tourne : avec un réveil en attente, fermer la fenêtre la cache (le
  Dock, ou relancer Willy, la rouvre), ⌘Q la quitte, et un réveil manqué part au lancement suivant, signalé en
  retard. Budget de travail seul par jour (60 min par défaut) : le tour est arrêté au bout, et le
  réveil suivant attend le lendemain. En tête de la conversation : état, prochain réveil, budget,
  « Réveiller », « Pause » et le journal ; sur l'accueil, ce qui a été fait depuis ta dernière
  visite, et l'arrêt d'urgence (objectifs en pause, tours arrêtés, machine en pause). Gardés dans
  `assistant/objectifs.json`.
- Elle s'éteint proprement avec l'app. Sa console (`console.log`, dans son dossier) aide si elle
  ne démarre pas.

En développement, `cargo run`, `pnpm tauri dev` et `cargo test` signent le programme avec
l'entitlement de virtualisation (`src-tauri/.cargo/config.toml`, `scripts/run-signed.sh`) ; l'app
construite le reçoit de `src-tauri/Willy.entitlements`. Essai de bout en bout, qui télécharge
l'image, démarre la vraie machine et passe par chaque opération de willy-guest (sa capture d'écran
est écrite dans le dossier temporaire ; `WILLY_MACHINE_PROBE='une commande'` y lance en plus une
commande et affiche sa sortie, pour examiner la machine) :

```bash
cd src-tauri && cargo test --lib machine::tests::real_machine -- --ignored --nocapture
```

## Choisir qui répond : les bots

Un **bot** est une voix avec un nom, une couleur, un pictogramme et un rôle, reliée à l'IA que tu lui
choisis. Aucun nom n'est lié à une IA, et plusieurs bots peuvent partager la même :

| IA du bot | Passe par | Ce qu'il lit |
|---|---|---|
| un modèle d'un serveur chez toi (llama.cpp, Ollama…) | la boucle de Willy | reste chez toi |
| un modèle d'un serveur en ligne au format OpenAI (Venice, OpenRouter…), avec ta clé | la boucle de Willy | part chez ce fournisseur |
| un agent CLI : Claude Code ou Codex (ChatGPT) | ton abonnement | part chez son fournisseur |

Willy en fournit quatre pour commencer, chacun avec son rôle : **Zabrico** (tâches courantes) et
**Zandoli** (avis franc, idées) sur le modèle de l'agent principal, **Léza** (écrit le code) sur Claude
Code, **Pélikan** (relit) sur Codex, donc sur ton compte ChatGPT. Réglages → **Bots** change leur IA, en
ajoute, en retire et choisit le **bot par défaut**.
Pour un fournisseur en ligne, ajoute d'abord son serveur dans Réglages → **Modèles** (voir « Un fournisseur en ligne, avec ta clé »). « Chez toi » se
lit dans l'adresse du serveur : ta machine, ton réseau local ou un réseau privé (Tailscale).

Une nouvelle session est menée par le bot par défaut. La barre sous la zone de saisie montre les bots de la
conversation ; un clic ouvre leur menu : inviter (ceux dont l'IA est là), retirer, donner
le clavier, choisir le modèle de l'agent principal, et, tant que la session est vide, la confier à un agent CLI qui
n'a que son terminal (OpenCode) ; le **+** d'un projet et ⌘K proposent « Avec Léza », etc., sur
une copie isolée quand le projet est un dépôt git. Chaque réponse garde le nom de son bot. Dans
l'Assistant, c'est toujours Willy qui répond, avec le modèle de l'agent principal, quelle que soit l'IA
des bots. Sur Mac, Codex est aussi pris dans l'app ChatGPT, qui
l'embarque, quand il n'est pas dans le PATH ou que son installation npm est incomplète.

Un agent CLI passe par le compte auquel tu t'es connecté dans son CLI (abonnement), jamais par l'API :
Willy ne demande aucune clé, et retire de son environnement `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`,
`GEMINI_API_KEY`… (réglable par agent dans Réglages → **Agents CLI**, où l'on peut aussi en ajouter
un à la main). Il faut donc s'être connecté une fois dans le CLI lui-même (`claude`, puis `/login` ;
`codex login`).

Willy ne confine pas Claude Code : il lit, écrit et lance ses commandes lui-même, avec tes droits,
comme dans ton terminal. Willy répond à ses demandes d'accord selon le mode de la session, mais ne
le borne pas au dossier de la session.

**Un bot sur Claude Code répond dans le fil de Willy** : même zone de saisie, mêmes cartes d'outils et de diff,
mêmes demandes d'autorisation, et le mode d'autorisation de la session s'applique. En dessous, c'est
toujours ton CLI qui travaille, lancé sans fenêtre. Le bouton **Terminal** sous la zone de saisie
continue la même conversation dans le terminal de Claude Code ; **Revenir au chat** la reprend dans
le fil (ce qui s'est dit dans le terminal n'y apparaît pas, mais Claude Code s'en souvient). Pas de
`/compact`, de `/plan`, de `/init`, d'épingles ni de modification d'un message tant qu'il mène.

**Un bot sur Codex répond aussi dans le fil**, par `codex app-server`, avec le même bouton **Terminal**.
- **Modèle** : celui réglé dans Codex si ton compte le propose, sinon celui que ton compte recommande (Willy
  le dit au début de la conversation). Les abonnements ChatGPT n'ont pas tous les mêmes ; Réglages →
  **Bots** en impose un autre.
- **Accords** : en Manuel, il demande avant chaque modification et chaque commande ; en Auto, il modifie seul
  les fichiers ordinaires du projet, mais demande pour une commande, une suppression ou un fichier
  sensible. Ses commandes tournent dans son bac à sable, limité au dossier de la session et sans
  réseau : en sortir se demande à part. En Complet et en Yolo, il n'a plus de bac à sable et ne demande rien.
- **Sans le clavier** : bac à sable en lecture seule, sans ses connecteurs ni ses extensions. Quand tu lui donnes
  le clavier, sa conversation est rouverte avec.
- La commande est marquée expérimentale par OpenAI. Essayée pour de vrai avec la version 0.177.

**Plusieurs bots dans une session** : cite-les avec `@` (`@Léza corrige ce bug, @Zabrico relis`,
`@tous`). Ils répondent l'un après l'autre, dans l'ordre où tu les cites, et chacun lit ce que les
autres ont dit. Sans `@`, c'est le bot qui a le clavier qui répond. Choisir dans le menu `@` un bot
absent l'invite.

- **Le clavier** : un seul bot modifie les fichiers à la fois. Les autres lisent et conseillent ;
  l'écriture et les commandes leur sont retirées, pas seulement déconseillées.
- **Un bot peut en appeler un autre**, présent dans la session, en le citant dans sa réponse. Au plus
  6 réponses entre bots après chacun de tes messages (Réglages → **Bots**, 0 pour l'interdire).
  Un message envoyé pendant ce temps passe devant les bots qui attendent ; arrêter coupe toute la file.
- **Réglages → Bots** : le nom, le visage, l'IA, le modèle et le rôle de chacun. Le rôle est ajouté
  à ses consignes. Un bot qui change d'agent CLI repart avec une conversation neuve. Un bot retiré ne
  répond plus ; ses réponses passées gardent son nom.
- **Le modèle d'un bot dans une session** : dans le menu des bots, sous la zone de saisie, chaque bot
  présent a un menu de modèles. Le choix vaut pour cette session seulement (et sa suite), dès le
  prochain tour ; ses réglages gardent le leur. Claude Code propose opus, sonnet et haiku ; Codex, les
  modèles de ton compte (Willy le lance pour les lui demander) ; un bot à modèle, ceux de tous tes
  serveurs. Passer un bot d'un modèle chez toi à un modèle en ligne dans une conversation commencée
  demande ton accord. Un bot qui change d'agent CLI dans les réglages perd le modèle choisi pour l'ancien.
- Un message ne se modifie ni ne se relance si un bot en CLI présent a répondu depuis : il garde sa
  propre conversation, que Willy ne peut pas raccourcir.

**Changer le clavier de main** : entre deux tours, donne-le à un bot à modèle et il reprend la
conversation où l'autre l'a laissée, avec tout ce qui a été lu et fait.

Dans l'autre sens, un bot sur un agent CLI peut rejoindre une conversation commencée ou continuée sans
lui. L'agent garde sa propre conversation et ne voit pas celle de Willy : avec ton prochain message, Willy lui
envoie donc un compte rendu de ce qu'il a manqué (tes demandes, les réponses, les outils appelés, les
fichiers modifiés), et de même à chaque fois que d'autres ont parlé entre-temps.

Inviter un bot en ligne, par un agent CLI ou par un serveur, dans une conversation déjà commencée
l'envoie hors de chez toi : Willy te demande de confirmer avant.

**Le salon d'un projet** : la ligne « Salon » sous son dossier, dans la barre latérale (ou le menu « ⋯ »
du dossier, ou ⌘K). Tu y discutes du projet avec tes bots : ils lisent le code, et personne ne modifie
de fichier ni ne lance de commande.

- **Une session proposée** : quand il y a un travail à faire, un bot le propose sur une carte, avec la
  demande, qui écrit et qui relit. Rien ne part sans toi : **Lancer**, **Modifier** ou **Ignorer**. La
  session lancée est une session ordinaire, sur sa propre branche si le projet est sous git. Ses bots
  n'ont pas lu le salon : ils n'ont que la demande.
- **Une seule relecture** : dans une session lancée du salon, chaque relecteur relit une fois, en ne
  signalant que ce qui bloque. Celui qui écrit corrige, puis la session s'arrête : il ne peut pas le
  rappeler pour faire approuver sa correction. Pour une autre relecture, écris-la dans la session, ou
  laisse le superviseur la demander.
- **Des nouvelles** arrivent dans le salon quand elle a fini : comment, combien de fichiers modifiés, et
  un clic pour l'ouvrir. Les bots du salon reçoivent aussi ce que chacun y a répondu.
- **Y revenir** : les sessions lancées du salon se rangent sous lui dans la barre latérale, et leur
  en-tête porte un bouton **← Salon**.
- Au plus 5 propositions sans réponse à la fois. « Repartir de zéro », dans le menu « ⋯ » du salon,
  efface la conversation et les propositions ; les sessions lancées restent.
- Les bots à modèle ont l'outil directement. Claude Code et Codex le reçoivent par un serveur MCP que
  Willy ouvre sur ta machine, avec un jeton par bot et par salon, passé par leur environnement.
- Sur le téléphone, le salon se lit et tu peux y écrire ; une session proposée se lance depuis le Mac.
- Essayé de bout en bout avec Qwen4 sur llama.cpp, puis avec les vrais Claude Code et Codex : chacun
  propose une session, l'un corrige, l'autre relit, et le salon en connaît le résultat.

**Le superviseur d'un salon** : un bot que tu nommes dans la liste des bots du salon, sous la zone de
saisie. Tout bot prêt peut l'être, même absent du salon : il y est invité en même temps. Seul un bot
dont le modèle ne sait pas appeler d'outils ne peut pas, il reste grisé dans la liste. Au lieu de proposer des sessions, il les lance, vérifie ce qu'elles ont donné, les renvoie au
travail si quelque chose manque, et te fait le bilan. Son nom porte une étoile.

- **Il demande quand c'est flou** : pour chaque session qu'il veut lancer, il doit dire ce que tu n'as pas
  décidé et que tu remarquerais dans le résultat. S'il reste une question, rien ne part avant ta réponse ;
  si ta demande est précise, ou si tu lui dis de choisir, il lance aussitôt.
- **Ses limites** : 2 sessions à la fois, et 5 lancements ou relances après chacun de tes messages
  (Réglages → Bots). Au-delà, il propose la session et t'attend. Ses sessions travaillent toujours sur
  leur propre branche, jamais en mode Complet ni Yolo, et il ne fusionne rien.
  Sans git, ou dans un sous-dossier d'un dépôt, il ne peut que proposer, et la carte dit pourquoi elle
  t'attend.
- **Les demandes d'accord** de ses sessions t'attendent. Une case lui permet d'y répondre pour les
  commandes ; une commande `git` qui fusionne ou publie une branche, `gh`, une commande qui nomme le vrai
  dossier du projet (la session a sa copie), un fichier hors du projet, une
  page du web ou un connecteur restent à toi. Willy reconnaît ces commandes à leur texte : un script qui
  publierait de lui-même passerait, donc ne coche la case que si tu fais confiance au bot.
- **Ce qu'il voit** : le salon, et les sessions lancées depuis ce salon. Pas tes autres sessions.
- **L'arrêter** : « Reprendre la main » dans une session le coupe de celle-ci ; choisir « Personne »
  dans le salon le coupe de toutes. Il ne relance pas une session que tu viens d'arrêter.
- Essayé de bout en bout avec Qwen4 : lancement, deux accords donnés, diff relu, bilan. Pas encore avec
  Claude Code ni Codex dans ce rôle.

**Qui partage quoi** :

| | Ce que chacun en connaît |
|---|---|
| Bots d'une même session ou d'un même salon | Tes messages, les réponses de tous, une ligne par outil et les fichiers modifiés. Pas les réflexions ni la sortie complète des outils |
| Bot sur Claude Code ou Codex | En plus, sa propre mémoire de cette conversation, qu'il garde chez lui |
| Deux sessions différentes | Rien, même avec le même bot, sauf les fichiers du projet et la fiche du bot |
| Session lancée du salon | Seulement la demande. Le salon reçoit en retour le résultat et la dernière réponse de chacun |

**Comparer plusieurs bots** : dans une session encore vide d'un projet git, « Comparer » (sous la
zone de saisie) envoie ta prochaine demande en même temps aux bots que tu choisis, chacun dans sa
session isolée, sur sa propre branche. « Comparer N bots », en haut de la session, montre ensuite ce
que chacun a modifié et en combien de temps. « Garder » commite le travail de la session choisie,
fusionne sa branche dans la branche courante du projet (en cas de conflit, rien ne change) et propose
de supprimer les autres.

**Gemini CLI** n'est plus proposé : Google en a coupé l'accès aux abonnements personnels, et
l'interdit par une app tierce. Une conversation qu'il a déjà menée garde son bot.

Plusieurs bots dans une session ont été essayés avec le vrai Claude Code et Qwen4 sur llama.cpp, sans
la fenêtre de Willy. Changer de bot, comparer et garder n'ont été vérifiés que par les tests.

**OpenCode** et les agents ajoutés à la main tournent dans leur terminal, à la
place du fil. La barre latérale montre s'ils travaillent ou s'ils attendent ta réponse ; après un
redémarrage, **Relancer** reprend leur conversation. Ils ne prennent qu'une conversation vide, ou
une conversation qu'ils menaient déjà, et ne font pas partie d'une comparaison.

Dans les deux cas, le diff se relit dans la fenêtre des modifications. Conception et suite :
[docs/PLAN-agents-externes.md](PLAN-agents-externes.md).

## Architecture

```
src/                     Interface React + Tailwind
  App.tsx                Relie les hooks (état et gestes) aux composants ; pas de logique à lui
  openSession.ts         Ce qu'on déduit de la session ouverte : moteur, mode, comparaison possible, terminal
  paletteActions.tsx     Actions de la palette (⌘K) selon ce qui est ouvert
  resize.ts              Panneaux à bord glissant : tailles en rem, sur la grille de 4 px
  backend.ts             Le seul lien avec le cœur : appeler une commande, suivre ses événements
  sessionViews.ts        Fils affichés par session : lecture auprès du cœur, puis événements, sans trou ni doublon
  appHelpers.ts          Modes d'autorisation, notifications, moteurs et lots, petits formats
  visible.ts             Montre les caractères invisibles d'une demande d'accord ou d'un diff
  patch.ts               Changement d'un réglage, calculé d'après les réglages du moment
  time.ts, diff.ts       Dates et durées en clair ; lecture d'un diff (repris par l'app du téléphone)
  appId.ts               Identité de l'app côté interface (nom, ~/.willy, port et nom MCP), copie d'app_id.rs
  changelog.ts           Nouveautés par version (clic sur la version, barre latérale)
  blocks.ts              Messages et événements → blocs affichables, regroupés par auteur
  bots.ts, mentions.ts   Les bots vus de l'interface ; les @ d'un texte et les choix du menu @
  speaker.tsx            Nom, icône et pastille de celui qui répond (un bot ou un agent CLI)
  theme.ts               Thème clair, sombre ou celui du système (choix gardé, appliqué avant le rendu)
  lazy.tsx               Composants chargés à la première utilisation (terminaux, réglages, canevas, dialogues)
  hooks/                 useNavigation (accueil, sessions, réglages, parties), usePanels (panneaux, fenêtres),
                         useComposer et useSending (saisie, envoi, modification), useEngine (bots, modèle, mode), useDismiss et useMenuKeys (fermer un menu, le parcourir au clavier),
                         useFiles, useSessionContext (épingles, instructions, suite), useSkills, useUpdates,
                         useSessions, useRoom (sessions proposées), useSessionViews, useAgentEvents, useAgents, useCompare (lots),
                         useChanges, useServer, useShortcuts, useZoom, useDevServers (serveurs lancés), useCanvas,
                         usePref (liste et panneau affichés, selon la largeur par défaut)
  components/room/       Le salon : RoomHeader, Proposals (carte, nouvelles), ProposalDialog (retoucher avant de lancer)
  components/session/    Écran de la session ouverte : SessionPane (en-tête, terminal de l'agent), Thread (fil),
                         SessionInput (bandeaux, saisie) ; props.ts en donne les entrées
  components/machine/    Réglages → Machine et Réseau (MachineSection, NetworkSection), barre de la machine
                         (MachineBar) et ses commandes (machineApi.ts)
  components/objectives/ Objectifs de l'Assistant : barre, création, « depuis ta dernière visite » (objectivesApi.ts)
  components/            Sidebar (Accueil, Assistant, sessions sans dossier, dossiers et leurs sessions, outils, jauge de contexte : ContextCard),
                         Home (accueil), SessionList (les sessions, dépliées sous leur dossier ou leur salon), PageHeader (accueil, réglages), Transcript, Composer (@bot, @connecteur, @fichier, /compact, /init, /nom-du-skill, insérés au curseur : composerMenu.ts), SessionHeader, SessionBanners,
                         ComposerFooter (bots, mode), MembersBar (bots de la session et leur menu), MentionMenu (menu @ : bots, connecteurs, fichiers), RoundLine (qui répond, qui suit), ConnectorsQuestion (accord pour les connecteurs du projet), ModeSelect, transcript/ActionLines (actions réunies en une ligne, sous-agent), transcript/TurnSummary (« En bref », fichiers modifiés), PlanPanel, ChangesDialog (diff), DocsDialog (index),
                         TerminalPanel (xterm.js), AgentTerminal (terminal d'un agent CLI), BotsDialog et
                         CompareDialog (une demande chez plusieurs bots), SettingsPage (réglages : sections à gauche,
                         lignes au centre, appliquées tout de suite ; settings/fields.tsx en donne les briques : Group, Row, Toggle, Choice…), Welcome (accueil de l'Assistant, session vide), UpdateCard,
                         ChangelogDialog, ServersBar (serveurs lancés, au-dessus de la saisie),
                         AppDialogs (toutes les fenêtres), NoSession (aucune session ouverte)
  components/canvas/     Canevas de design : CanvasPanel (plan, cadres, zoom), geometry.ts (vue, ajustement),
                         Inspector (cadre, calques, propriétés), useRetouch et retouch.ts (retouche d'un cadre)
mobile/                  L'app du téléphone
  src/                   Ses écrans : phone.ts (le seul lien avec Rust) · state.ts et known.ts (ce qu'on sait du Mac, messages
                         en attente) · words.ts (ce que l'app dit) ; le fil, les types et les couleurs viennent de src/
  apercu.html            Les écrans dans un navigateur, avec un Mac simulé
  src-tauri/src/         line.rs (liaison tenue ouverte, refaite quand elle tombe) · shelf.rs (clé, Mac, dernier
                         état connu) · face.rs (Face ID)
remote/                  Liaison entre le Mac et un téléphone : messages, appairage, côté téléphone
src-tauri/src/           Cœur en Rust
  app_id.rs              Identité de l'app : identifiant, nom, ~/.willy, trousseau, ports par défaut, nom MCP.
                         Un fork la change ici, dans src/appId.ts et tauri.conf.json (un test les compare)
  agent/                 mod.rs (tours, /plan, run_script) · step_loop.rs (boucle d'agent, anti-boucle)
                         · dispatch.rs (outils, sous-agents `task`, autorisations) · context.rs (budget de
                         contexte, résumés) · prompt.rs (prompt système, celui de l'Assistant compris)
  headless.rs            `willy run` : Willy sans fenêtre, lancé par un script ou un orchestrateur
  orchestrator.rs        Exécution d'un plan étape par étape, un sous-agent neuf par étape (/plan)
  assess.rs              Vérification sur preuves à la fin d'un plan : exigences, examinateur, contrôle des citations
  agents.rs              Agents CLI qui mènent une session : préréglages, commande lancée, ce que partagent leurs
                         routes dans le fil
  agents/programs.rs     Où sont leurs programmes : PATH du terminal de l'utilisateur, CLI embarqué par une app
  agents/runs.rs         Ceux qui tournent dans un terminal : statut (travaille, attend), sortie rejouée
  agents/chat.rs         Claude Code dans le fil : son CLI sans fenêtre, ses demandes d'autorisation ;
                         chat/translate.rs : ses événements JSON traduits en événements de Willy
  bots.rs                Les bots : préréglages, IA de chacun, réglages d'un tour. Qui est dans une session, et ce
                         que chacun en sait de son côté : store/members.rs
  rounds.rs              Qui répond après un message : les bots cités, leur file, le plafond entre bots
  room.rs                Le salon d'un projet : `propose_session`, lancer la session, en donner des nouvelles ;
                         room/overseer.rs (le superviseur), room/desk.rs (les outils pour les bots en CLI), store/proposals.rs (ce qui est gardé)
  mcp_http.rs            Serveur MCP en HTTP, partagé par room/desk.rs et supervise/
  agents/acp.rs          Un CLI dans le fil par un protocole commun : client de l'Agent Client Protocol (JSON-RPC sur l'entrée et
                         la sortie du CLI), un processus gardé ouvert par bot et par session
  agents/codex.rs        Codex dans le fil : `codex app-server`, un tour, le modèle que le compte accepte ;
                         codex/translate.rs (ses éléments traduits), codex/approvals.rs (ses demandes d'accord)
  agents/rpc.rs          Processus gardé ouvert et JSON-RPC, partagés par acp.rs et codex.rs ; agents/reply.rs : leur
                         réponse dans le fil
  agents/relay.rs        Compte rendu de ce qu'un bot en CLI a manqué quand il reprend une conversation
  batch.rs               Une demande chez plusieurs bots : une session isolée par bot, puis « Garder »
                         (commit du travail en cours, fusion de la branche dans le projet)
  runner.rs              Lancer un tour ou créer une session, d'où que vienne la demande ; message en attente
                         pendant un tour
  feed.rs                Ce qui se passe, diffusé à tous les clients : événements numérotés, reprise après une
                         coupure ; feed/live.rs (ce qu'un tour a de visible sans être encore en base)
  awake.rs               « Garder ce Mac éveillé » (caffeinate)
  objectives.rs          Objectifs de l'Assistant : réveils, budget du jour, journal de bord, arrêt d'urgence
  remote/                Liaison avec un téléphone, côté Mac : mod.rs (téléphones connus, ajout, allumage)
                         · link.rs (une liaison) · commands.rs (commandes permises) · watch.rs (ce qu'il
                         voit passer) · recent.rs (son accueil). Les messages et le côté téléphone sont dans remote/, à la racine
  supervise/             Serveur MCP pour une app superviseure : server.rs (jeton, appels) · bridge.rs
                         (`willy mcp`, passerelle stdio) · tools.rs (outils willy_*) · journal.rs
                         (événements condensés de chaque session)
  mcp/                   Client MCP : config.rs (lecture et écriture de la configuration), client.rs (stdio
                         et HTTP), manager.rs (serveurs lancés), auth.rs (connexion OAuth des serveurs distants)
  secrets.rs             Secrets hors des fichiers : trousseau du système, sinon ~/.willy/secrets.json
  skills.rs              Skills : lecture des dossiers SKILL.md, liste du prompt, outil `skill`, création, import
  mentions.rs            « /skill » et « @connecteur » cités n'importe où dans un message
  llm/                   Client en streaming : ollama.rs (API native) · openai.rs (API compatible OpenAI)
                         · server.rs (ce que le serveur dit de lui et de ses modèles) · catalog.rs (les listes des
                         fournisseurs en ligne, chacune dans son format) · extras.rs (options propres à chaque
                         serveur, et celles qu'il refuse) · stream.rs · inline.rs
  tools/                 mod.rs (définitions, exécution) · guard.rs (fichiers à ne pas écrire sans demander) · fs.rs (read_file, list_dir, find_files, grep,
                         write_file, edit_file) · shell.rs (bash) · loose.rs (remplacement tolérant) · args.rs
  compact.rs             Résumé automatique du contexte (à 75 % du contexte utile) et /compact
  index/                 Index des documents : extract.rs (texte, PDF, DOCX, extraits) · embed.rs · sources.rs
                         · sync.rs (mise à jour) · search.rs (SQLite FTS5 + embeddings, fusion RRF)
  worktree.rs            Sessions isolées (git worktree + branche willy/…), modifications, diff, fusion
  terminal.rs            Terminal intégré (PTY) : le shell, ou le CLI d'un agent
  store.rs               SQLite : ouverture de la base, migrations, réglages
                         store/projects.rs (projets, et celui, caché, de l'Assistant) · store/sessions.rs (sessions,
                         mode, titre, plan) · store/messages.rs (historique, retour en arrière, recherche)
                         · store/keys.rs (clés des serveurs, dans le trousseau) · store/spent.rs (tokens par bot)
                         · store/loose.rs (sessions sans dossier : un projet caché et son dossier dans ~/Willy/Sessions)
  types.rs               Types partagés avec l'interface : types/settings.rs (réglages, serveurs, rôles) · message.rs
                         · session.rs (projet, session, plan) · event.rs (événements d'un tour)
  images.rs              Images des outils, gardées par session pour le fil et pour un modèle qui les lit
                         (réduites avant l'envoi, coût estimé d'après la taille)
  browser.rs             Navigateur intégré : pilote sans fenêtre le Chrome du poste (protocole DevTools) ;
                         browser/specs.rs (navigateur trouvé, outils browser_*, adresses) · page.rs (scripts
                         joués dans la page, texte rendu au modèle)
  machine.rs             La machine de l'Assistant : état, dossiers donnés, qui a la main ; machine/prepare.rs
                         (préparation, suppression) · power.rs (démarrage, arrêt, pause, instantané)
                         · paths.rs (ses fichiers sur le Mac) · vz.rs (Virtualization.framework) · image.rs (Debian, somme, disque creux) · seed.rs
                         (cloud-init du premier démarrage, script de démarrage) · config.rs (machine.json)
                         · guest.rs (client vsock de willy-guest) et guest.py (willy-guest lui-même)
                         · tools.rs (outils de l'Assistant, qui agissent dans la machine)
                         · screen.rs (fenêtre de l'écran en direct) et snapshots.rs (instantanés)
                         · network.rs (proxy journalisé de la machine, joint par vsock)
                         · folders.rs (dossiers du Mac donnés sur demande)
  canvas.rs              Canevas de design (outils canvas_*) : cadres HTML/CSS dans design/<canevas>/ du projet ;
                         canvas/server.rs (serveur local des cadres, derrière un jeton) · inspect.js (script
                         de retouche glissé dans la page sur demande)
  servers.rs             Serveurs lancés par l'agent (outils server_*) : sortie gardée, adresse trouvée, arrêt
                         avec la session ou l'app ; servers/process.rs (arrêt de toute la descendance, serveurs
                         laissés par un Willy tué)
  commands/              Commandes Tauri par domaine : settings, projects, sessions, turns, agents, supervise,
                         mcp, skills, index, terminal, servers, canvas, machine, objectives, system
  clock.rs               Horodatages (millisecondes UTC) et date du jour du prompt
  json_file.rs           Petits fichiers JSON de Willy : écrits d'un coup ; illisible, une copie est gardée (`.illisible`)
  testing.rs             Ce que les tests partagent
  lib.rs                 Lancement de l'app, liste des commandes enregistrées
  mock_llm.rs            Faux serveur OpenAI pour tester la boucle d'agent sans modèle
```

Tailles de l'interface (règles en tête de `src/index.css`, gardées par `src/spacing.test.ts`) :

- Tout est en `rem`, sur la grille de 4 px, dans une échelle courte.
- Un bloc s'adapte à **sa** place, pas à la fenêtre : `@container` sur lui, `@sm:`, `@md:`, `@xl:` sur
  son contenu. Seuls les réglages suivent la fenêtre (`lg:`), car ils en ouvrent d'autres par-dessus.
- La valeur par défaut d'un composant partagé va dans la couche `components` (comme `.icon`). Écrite en
  utilitaire dans son code, elle pourrait l'emporter au hasard sur celle qu'on lui demande.

Comment une fenêtre suit un tour :

- Chaque événement du cœur porte un numéro. `get_session_data` rend les messages enregistrés, ce qui
  ne l'est pas encore (réponse en cours, demandes d'accord, erreur du dernier tour) sous forme
  d'événements à rejouer, et le dernier numéro compris. Le client y ajoute les numéros suivants.
- Un message est enregistré **puis** annoncé, d'un seul geste (`Ctx::record`) : une session lue à cet
  instant ne l'a ni deux fois, ni pas du tout. Tout nouvel enregistrement passe par là.
- Un client affiche son message sans attendre, avec un `sent_id` de son choix. Le cœur l'annonce à
  tous avec ce même `sent_id` : celui qui l'a écrit le reconnaît, les autres l'ajoutent.

Points propres aux modèles locaux :

- Appels d'outils écrits dans le texte (`<tool_call>` ou JSON brut) récupérés automatiquement.
- Avec Ollama, la taille du contexte (`num_ctx`) est imposée à chaque appel ; avec llama.cpp, elle est lue sur le serveur.
- L'historique envoyé reste identique d'un appel à l'autre tant que le contexte n'est pas presque plein,
  pour que llama.cpp réutilise son cache au lieu de tout recalculer.
- `parallel_tool_calls` est activé : le modèle peut lancer plusieurs sous-agents d'un coup.
- Un appel d'outil répété à l'identique est bloqué quand il a rendu deux fois de suite le même résultat ; après trois blocages, les outils sont retirés et
  le modèle doit conclure.
- `grep` ignore la casse quand le motif est tout en minuscules.
- Les sous-agents tournent en parallèle dans la limite des slots du serveur, et peuvent utiliser un modèle plus petit.
- Instructions lues à chaque tour : celles de tous tes projets (`~/.willy/WILLY.md`), puis celles du
  projet (`WILLY.md`, `AGENTS.md` ou `CLAUDE.md` à la racine du dossier, le premier trouvé). Chaque
  fichier est coupé au-delà de 6 000 caractères.

### Espacements

Grille de 4 px, en rem, avec une échelle courte : écarts de 4, 8, 12, 16, 24 ou 32 px ; contrôles de 24, 32
ou 40 px ; ligne de réglage de 56 px. Un trait de 1 px ne prend jamais de place : `frame`, `rule-*`, `rules`
et `sep` (`src/index.css`) remplacent `border` et `divide` sur tout ce qui s'ajuste à son contenu.
`src/spacing.test.ts` refuse les classes hors échelle. Un menu déroulant passe par `SelectBox` : WebKit
ignore les marges d'un `<select>` nu.

## Fonctions

- **Instructions** : le panneau latéral ouvre le fichier d'instructions du projet et celui de tous
  tes projets (`~/.willy/WILLY.md`), ou les crée, et prévient quand l'un d'eux est trop long pour
  partir en entier ; au survol, ce que chacun coûte en tokens à chaque tour. `/init` fait explorer le projet au modèle, puis écrire ou compléter le fichier du
  projet.
- **Pièces jointes seules** : un message peut partir sans texte ; le modèle dit ce que sont les
  fichiers et demande quoi en faire.
- **Modifier un fichier sans quitter Willy** : ⌘K, quelques lettres du nom, Entrée, et le fichier
  s'ouvre dans un éditeur de texte simple (pas de coloration) ; ⌘S enregistre. Les fichiers que git
  ignore sont trouvés aussi (`.env`), pas ceux des dossiers ignorés (`node_modules`). Rien ne passe
  par le modèle. Si le fichier a changé sur le disque entre-temps (l'agent, un autre éditeur), Willy
  le dit et laisse choisir entre recharger et écraser. Fichiers texte du dossier de la session, 2 Mo
  au plus.
- **Citer et épingler** : l'icône « Citer », sous une réponse (au survol) ou sous un de tes messages, le reprend
  en citation dans la zone de saisie (les 1 200 premiers caractères). Sélectionner un passage du fil
  fait apparaître « Citer », pour ce passage seulement, et « Épingler », qui le garde mot pour mot dans chaque résumé du contexte
  (12 passages au plus par session, 600 caractères chacun ; la liste est dans le panneau latéral,
  avec ce qu'elle occupe). Si la session a déjà un résumé, une épingle ajoutée ou retirée y est
  reportée tout de suite.
- **Continuer dans une nouvelle session** (panneau latéral, section Contexte) : résume la session et
  en ouvre une neuve qui part de ce résumé, du plan, des passages épinglés et de la liste des fichiers
  déjà modifiés, pour un contexte propre au lieu de résumés empilés. La suite garde un lien vers sa
  session d'origine et ses fichiers dans « Résultats ». Pas pour une session isolée, qui garde sa
  branche.
- **Corriger un résumé** : déplie « Contexte résumé » dans le fil, puis « Corriger le résumé ». Le
  modèle lit ta version à la place ; le plan, les fichiers et les passages épinglés restent ajoutés
  par Willy.

- **Sessions isolées** : sur un dépôt git, « + » propose une session isolée, qui travaille dans un
  worktree séparé (dans les données de l'app) sur sa branche `willy/…`. Supprimer la session supprime le
  worktree mais garde la branche. Retirer le projet n'efface que les worktrees sans rien à perdre : tout
  y est commité sur une branche, aucune opération git n'est en cours, et les seuls fichiers ignorés sont dans
  `node_modules`, `target`, `dist`, `.venv` ou `__pycache__`. Willy garde les autres et dit où ils sont.
- **Sessions sans dossier** : « Sans dossier », en tête de Dossiers dans la barre latérale (son « + »,
  ou un clic tant qu'elle est vide), « Sans dossier » dans le lanceur de l'accueil, ou ⌘K. Willy crée
  à la session son propre dossier, `~/Willy/Sessions/AAAA-MM-JJ 14h05` : les bots y écrivent, avec
  tous leurs outils. Sans git ni projet, elle n'a ni session isolée, ni comparaison, ni salon. ⌘N en
  commence une quand aucun dossier n'est ouvert, ou depuis une session sans dossier. « Ranger dans
  Dossiers » (au survol de sa ligne, ou menu « ⋯ » de l'en-tête) en fait un dossier comme les autres,
  sous le titre de la session, avec son salon : le dossier ne bouge pas, et Claude Code ou Codex y
  reprennent leur conversation. Supprimer la session supprime son dossier s'il est vide ; ce que les
  bots y ont écrit reste.
- **Modifications** : le bouton en haut à droite montre les fichiers changés et le diff, par rapport au
  point de départ de la session (ou au dernier commit).
- **Documents** : index plein texte des fichiers texte, PDF et DOCX du projet et des sources ajoutées,
  interrogé par l'agent avec `search_docs`. Un PDF est lu par un autre processus (`willy pdf-text`), deux
  minutes et 1 Go de mémoire au plus : un fichier abîmé ou piégé ne ferme pas l'app. Avec un modèle pour « Recherche par le sens » (Réglages → Modèles), cherche aussi par le sens.
- **Résumé du contexte** : automatique à 75 % du contexte utile (64k par défaut, réglable : les modèles locaux bouclent au-delà), ou avec `/compact`. Le journal complet reste affiché.
- **Terminal** : un shell par session, dans son dossier de travail (Ctrl+`).
- **Suivi** : pendant un tour, Willy affiche ce que fait le modèle (lecture du prompt avec son
  avancement sur llama.cpp, réflexion, rédaction, outil) et depuis combien de temps. Quand la fenêtre
  n'est pas au premier plan, une notification prévient d'une demande d'autorisation ou de la fin d'un
  tour (terminé, échoué ou arrêté), et le Dock affiche le nombre de sessions qui t'attendent. Une
  session qui travaille sans que tu l'aies ouverte (objectif, superviseur) compte aussi.
- **Laisser Willy travailler seul** : Réglages → **Système**. « Garder ce Mac éveillé » l'empêche de
  s'endormir tant que Willy est ouvert (l'écran peut s'éteindre ; un portable fermé s'endort quand
  même). « Ouvrir Willy à la connexion » le relance après un redémarrage, une fois ta session ouverte.
- **Fichiers qui lancent des commandes** : même en mode Auto, ou après « Toujours », Willy demande avant
  d'écrire dans `.git`, `.mcp.json`, `.claude`, `.willy`, `.husky`, ou hors du projet en suivant un lien.
- **Autorisations au clavier** : depuis la zone de saisie vide, Entrée autorise, ⌘Entrée autorise pour
  toute la session, Échap refuse. La première demi-seconde ne compte pas : une touche destinée à autre
  chose n'accorde rien. La demande est rappelée au-dessus de la zone de saisie.
- **Brouillons** : ce que tu écris dans une session t'y attend si tu passes à une autre, jusqu'à la
  fermeture de Willy.
- **Pendant un tour** : Entrée met le message en attente. Un bot qui passe par la boucle de Willy le lit avant son
  étape suivante et en tient compte dans le tour en cours. Il part à la fin du tour s'il cite un autre bot, dans un
  salon, si le bot est en train de conclure, ou si le bot passe par un agent CLI. Échap interrompt.
- **Rejouer, modifier, réessayer, copier** : sous chacun de tes messages, quatre icônes : « Rejouer »,
  « Modifier », « Citer » et « Copier » (leur nom est dans l'infobulle). « Rejouer » reprend la
  conversation à ce message et le renvoie tel quel, avec ses pièces jointes, sans passer par la zone
  de saisie. « Modifier » le remet dans la zone de saisie, et ↑ dans la zone de saisie vide reprend le
  dernier ; à l'envoi, la conversation reprend de là. « Réessayer » renvoie le message après une
  erreur. Dans tous les cas la suite de la conversation est retirée du fil : Willy demande
  confirmation si le message n'est pas le dernier, et « Rejouer » aussi dès que des fichiers peuvent
  être remis en état. « Rejouer » et « Modifier » ne sont proposés ni pendant un tour, ni sur les
  messages du superviseur, ni dans un fil où un agent CLI a répondu. Les fichiers restent tels quels,
  sauf si tu coches « Remettre aussi les fichiers dans leur état d'avant » en rejouant ou en modifiant
  un message : Willy garde l'état
  de chaque fichier avant que l'agent y écrive (`write_file`, `edit_file`) et, dans un dépôt git,
  celui de tout le dossier avant la première commande `bash` du tour (sans toucher à ton index ni à
  ton historique). « Voir ce qui change » montre le diff avant de cocher : tes propres retouches
  depuis y figurent, et seraient écrasées. Limites : hors d'un dépôt git, `bash` n'est pas couvert ;
  les fichiers ignorés par git ne le sont que pour `write_file` et `edit_file` ; les sessions d'un
  agent CLI ne le sont pas ; au-delà de 200 Mo de copies par session, les tours les plus anciens
  sont oubliés ; un `git gc` peut jeter l'état d'avant d'une commande vieille de plus de deux
  semaines. « Reprendre dans une nouvelle session », dans la même bannière, garde au contraire la
  conversation entière et ouvre une variante qui repart du message modifié ; en rejouant, c'est le
  bouton « Dans une nouvelle session », et le message y part aussitôt.
- **Raccourcis** : ⌘K cherche une session par son titre ou par le texte de ses messages (dès trois
  lettres, sans casse ni accents), un fichier à modifier ou une action, ⌘N ouvre une session, ⌘, les réglages.
  ⌘+ et ⌘− grossissent ou réduisent toute l'interface (80 à 150 %), ⌘0 revient à la taille normale ; le choix est gardé.
- **Serveur** : s'il ne répond plus, Willy réessaie toutes les 15 s (bouton « Réessayer » pour forcer).
- **Fil lisible** : le texte au premier plan. Tout ce que l'agent fait entre deux phrases tient sur une
  ligne grise, « 2 fichiers lus, 3 commandes », qui se déplie : chaque action, puis son détail. Un
  sous-agent a sa ligne, repliée ; au clic, sa consigne, ses actions et son rapport. Une fois le tour
  fini, ses étapes se replient toutes en une ligne au-dessus de la réponse. La réflexion du modèle se lit
  dans ce détail, ou par une icône au survol d'une réponse. Seule une demande d'autorisation se détache
  en carte ; elle est rappelée au-dessus de la saisie quand on ne la voit plus. Un clic sur un chemin ouvre son diff s'il a changé, sinon l'ouvre dans l'éditeur, ou l'affiche dans le Finder si ce n'est pas un fichier texte du projet (de même
  pour les fichiers de « Résultats »). « Revenir en bas » apparaît quand on remonte le fil. Sous les
  étapes repliées, une réponse longue s'ouvre sur « En bref : » et sa conclusion, marquée en tête
  avec un bouton pour la copier ; sous la réponse, les fichiers modifiés pendant le tour (lignes
  ajoutées et retirées, un clic ouvre le diff).
- **Temps de travail** : au survol d'une session de la liste, sur l'Accueil et dans le panneau de la
  session (Environnement ; menu « ⋯ » de l'en-tête),
  le temps passé par l'agent à travailler : durée des tours, sans l'attente des autorisations, ajoutée
  à la fin de chaque tour.
- **Sessions** : dépliées sous leur dossier (ou sous « Sans dossier »), les plus récentes d'abord ; double-clic (ou ⌘K, « Renommer ») pour renommer. Le menu « ⋯ »
  d'un dossier l'affiche dans le Finder ou le retire de Willy, après confirmation.
- **Mode d'autorisation par session** : le sélecteur sous la zone de saisie ne change que la session
  ouverte, et devient le mode des prochaines sessions.
- **Un modèle par rôle** : agent principal, sous-agents, résumés, titres et recherche par le sens (embeddings), chacun avec
  son modèle, pris sur n'importe lequel des serveurs, et ses options (réflexion, température, longueur maximale). Avec plusieurs slots,
  l'agent principal peut garder le sien pour que son cache ne soit pas écrasé par les sous-agents.
- **Plan** : `/plan <tâche>` fait écrire un plan au modèle (outils en lecture seule), puis Willy exécute
  chaque étape avec un sous-agent au contexte neuf, en parallèle pour les étapes indépendantes. Une
  étape qui échoue est retentée une fois, puis Willy s'arrête, dit pourquoi en une phrase et demande
  quoi faire ; le rapport complet reste dans le sous-agent. Les plans de 4 étapes ou plus
  sont pris en charge de la même façon (réglage « Découper les grosses tâches »).
  À la fin, le résultat est **vérifié sur preuves** : avant le plan, le modèle liste les exigences de
  la demande ; une fois le travail conclu, un examinateur au contexte neuf et sans outils dit pour
  chacune si une sortie d'outil (commande, lecture, écriture, de l'agent ou d'un sous-agent) la
  montre, en la citant. Le rapport d'un sous-agent ne compte pas. Willy contrôle que chaque exigence a
  son verdict et que chaque preuve citée existe, et redemande sinon (deux fois au plus). S'il manque
  des preuves, l'agent est renvoyé au travail une fois ; ce qui reste sans preuve est dit dans le fil.
  Ce que tu écris pendant ce temps s'ajoute à la demande, donc à ce qui est vérifié.
  L'examinateur prend le modèle principal, sur le dernier slot quand les slots sont épinglés, pour ne
  pas écraser le cache de l'agent principal (`assess.rs`).
- **Skills** : un skill est un dossier d'instructions pour un type de tâche (relire une PR, écrire une
  note de version), au format des skills de Claude : un `SKILL.md` qui commence par `name` et
  `description`, et à côté les fichiers dont il parle. Le modèle ne reçoit que le nom et la description
  de chacun, et charge les instructions avec l'outil `skill` quand la tâche s'y prête ; `/nom-du-skill`,
  en tête d'un message ou au milieu d'une phrase, les lui donne d'office (`mentions.rs`). Willy les lit dans `~/.willy/skills` (tous les projets),
  et dans `.willy/skills` et `.claude/skills` du projet. Réglages → **Skills** pour en créer, en importer
  ou en supprimer.
- **Navigateur intégré** : les outils `browser_open`, `browser_click`, `browser_type` et `browser_look`
  pilotent sans fenêtre le Chrome, Edge, Brave ou Chromium déjà installé (rien d'autre à installer, ni
  Node ni connecteur ; `WILLY_BROWSER` donne le chemin d'un autre). L'agent ouvre une adresse, le
  serveur de développement du projet ou un fichier HTML, clique, remplit un formulaire, change la
  taille de la page (390 px de large : rendu d'un téléphone) et reçoit à chaque fois la page en texte
  (éléments cliquables numérotés, texte visible) et sa capture, affichée dans le fil. Le navigateur a
  son propre profil, vide, par session : aucun de tes cookies. Une page de ton poste (`localhost`, un
  fichier) s'ouvre sans demander ; toute autre adresse demande l'autorisation, comme une commande. Il
  se ferme avec la session, à la fermeture de Willy, ou après dix minutes sans usage ; si Willy est
  tué sans pouvoir le fermer, il l'est au lancement suivant. Les sous-agents
  de recherche ne l'ont pas.
- **Serveurs** : `server_start` lance un serveur de développement (`npm run dev`, `python -m http.server`…)
  ou toute commande qui ne s'arrête pas d'elle-même, dans le dossier de la session ; `bash`, lui, attend la
  fin d'une commande puis l'arrête. Willy garde sa sortie et attend qu'il serve une adresse de ce poste
  (lue dans sa sortie, ou le port que le modèle donne). Ses serveurs s'affichent au-dessus de la zone de
  saisie : un clic sur l'adresse l'ouvre dans ton navigateur, et tu peux l'arrêter. Le modèle relit leur
  sortie avec `server_logs` et les arrête avec `server_stop`. Lancer un serveur demande l'autorisation,
  comme une commande. Un serveur s'arrête, avec tout ce qu'il a lancé, à la suppression de sa session et à
  la fermeture de Willy ; si Willy est tué, il l'est au lancement suivant. Les liens des réponses
  s'ouvrent aussi dans ton navigateur.
- **Canevas de design** : pour une maquette, l'agent dessine des cadres en HTML/CSS (un écran, un composant,
  une variante) avec `canvas_frame`, sur un canevas qui s'ouvre à côté du fil (bouton **Design** de la barre du
  haut). Tout est dans le projet : `design/<canevas>/canvas.json` (place et taille des cadres), un fichier
  `<cadre>.html` par cadre, et `styles.css`, le style commun (couleurs, typo, composants). L'agent peut aussi
  modifier un cadre avec `edit_file`, le regarder tel qu'il s'affiche avec `canvas_look` (navigateur intégré)
  et le retirer avec `canvas_remove`. Sur le canevas, on le fait glisser (molette, ou glisser le fond) et on
  zoome (Ctrl ou ⌘ + molette, ou en pinçant le pavé) ; un clic choisit un cadre, qu'on déplace ou redimensionne,
  qu'on cite dans son message ou qu'on ouvre dans son navigateur ; l'œil permet d'interagir avec sa page.
  **Retouche à la Figma** : un double clic (ou « Retoucher » dans le panneau de droite) ouvre les calques de la
  page et les propriétés de l'élément qu'on y clique : texte, taille, disposition (flex, écart, alignements),
  marges, fond, opacité, bordure, couleur et typo. Chaque retouche s'applique dans la page puis s'enregistre
  dans `<cadre>.html` en style en ligne ; ⌘Z (Ctrl+Z) annule, Échap termine. L'agent travaille sur les mêmes
  fichiers : il relit un cadre avant de le changer. Une maquette qui a ses propres scripts ne se retouche pas
  (l'enregistrer figerait ce qu'ils construisent). Les cadres sont servis par un petit serveur de Willy, sur `127.0.0.1` derrière un jeton tiré au
  lancement ; ils s'affichent dans une iframe isolée de l'app. Un cadre modifié hors de Willy se recharge aussi.
- **Images** : un modèle qui lit les images (llama.cpp lancé avec `--mmproj`, modèle « vision » d'Ollama,
  « vlm » de LM Studio) reçoit les captures du navigateur et des connecteurs, les images que tu joins
  à un message (affichées sous ce message dans le fil), et `read_file` lui ouvre un PNG, un JPEG, un
  GIF ou un WebP : il regarde lui-même un
  rendu. Willy suit ce que le serveur annonce ; Réglages → **Modèles** → options d'un rôle → « Images
  des outils » force oui ou non pour un rôle (un serveur qui n'annonce rien : vLLM et autres). Une image
  est réduite avant l'envoi : Réglages → **Agent** → « Finesse envoyée au modèle » choisit son côté long
  (1024, 1568 ou 2576 px, soit environ 800, 2 000 ou 4 000 tokens pour une capture d'écran). Son coût
  est estimé d'après sa taille, puis recalé sur ce que le serveur compte. Le modèle ne garde sous les
  yeux que les images des 5 à 8 derniers messages qui en portent, et les plus anciennes partent
  d'abord quand le contexte se remplit. Un modèle qui ne lit pas les images le sait par son prompt
  système : il travaille sur le texte des pages, et ne lance pas une autre application du poste pour
  y arriver.
- **Connecteurs (MCP)** : Réglages → **Connecteurs** ajoute d'un clic Figma, Notion, Linear, Sentry,
  Context7 ou Playwright, ou n'importe quel serveur MCP par son adresse ou sa commande, pour tous les
  projets ou pour un seul. Un service distant qui demande une connexion ouvre le navigateur (OAuth) ;
  le jeton va dans le trousseau du système (dans `~/.willy/secrets.json` s'il n'y en a pas, et en
  développement) et se renouvelle seul. Un jeton d'accès ou un secret de client saisi dans les réglages
  y va aussi : le fichier de configuration n'en garde qu'une référence (`${secret:…}`). Sur un poste
  qui n'a pas ce secret (un `.mcp.json` partagé par git), le connecteur le signale et le fait ressaisir ;
  un secret écrit en clair à la main (en-tête, variable d'environnement d'un serveur local, secret de
  client) est signalé, avec un bouton pour le mettre dans le trousseau. Pour un service qui n'enregistre pas ses clients tout seul, crée
  une application OAuth chez lui avec l'adresse de retour `http://127.0.0.1:47323/callback`, et donne
  son identifiant au connecteur (formulaire « Autre serveur MCP », ou clé `oauth` : `clientId`,
  `clientSecret`, `callbackPort`). La configuration
  est au format de Claude Code (`mcpServers`), dans `~/.willy/mcp.json` ou le `.mcp.json` du projet, en
  stdio ou en HTTP ; `${VAR}` et `${VAR:-défaut}` y sont remplacés. Les connecteurs du `.mcp.json` d'un projet
  lancent des programmes sur le poste, et un dépôt cloné peut en apporter : Willy demande une fois par projet, au-dessus de
  la zone de saisie, en montrant ce qui serait lancé. Sans réponse ou après un refus, ils ne tournent pas. Un oui vaut
  aussi pour ce que le fichier contiendra plus tard ; la réponse se change dans Réglages → Connecteurs et s'oublie quand on retire
  le projet. Un premier connecteur ajouté au projet depuis les réglages vaut accord. Les outils d'un connecteur demandent
  une autorisation, sauf ceux marqués en lecture seule ; au-delà de 10 outils, le modèle les trouve avec
  `tool_search`. `@nom-du-connecteur` dans un message, à n'importe quelle place, dit au modèle d'utiliser
  ses outils pour cette partie de la demande. État, journaux et relance au même endroit. Une image renvoyée par un outil (capture
  Playwright, rendu Figma), ou par un agent CLI, s'affiche dans le fil sous l'outil.
  Réglages → **Agent** → « Afficher les images dans le fil » pour s'en passer.

## Tests

```bash
cd src-tauri
cargo fmt --all                           # mise en forme, vérifiée par la CI (rustfmt.toml)
cargo test --workspace                    # sans modèle ni compte (faux serveurs, faux CLI, faux agent ACP)
cargo test -- --ignored --nocapture --skip real_claude --skip real_bots --skip real_gemini   # Ollama + llama3.2 par défaut
WILLY_TEST_PROVIDER=openai WILLY_TEST_URL=http://127.0.0.1:8091/v1 WILLY_TEST_MODEL=mon-alias \
  cargo test -- --ignored --nocapture --test-threads 1 --skip real_claude --skip real_bots --skip real_gemini   # contre un llama-server
```

`WILLY_TEST_API_KEY` donne la clé d'un serveur qui en demande une. `real_catalogs_…` lit sur internet les listes
publiques de Venice et d'OpenRouter, sans clé ni dépense. `real_model_reads_a_screenshot`
demande un modèle qui lit les images (llama-server lancé avec `--mmproj`) ; `real_browser_…` et
`real_model_uses_the_browser` demandent Chrome, Edge, Brave ou Chromium sur le poste.
Sur un Mac Apple Silicon, ils lancent aussi ceux de la machine (`machine::tests::real_machine`,
`real_model_uses_its_computer`, `real_model_asks_for_internet`, `real_model_pursues_an_objective`,
`real_model_asks_for_a_folder`) : la première fois, ils préparent la machine (environ 2 Go
téléchargés) ; `--skip real_machine --skip real_model_uses_its --skip real_model_asks_for
--skip real_model_pursues` les écarte.

Sans les `--skip`, `--ignored` lance aussi les essais avec les vrais CLI (`real_claude_code_…`,
`real_gemini_…`, `real_bots_…`) : ils envoient quelques messages courts sur ton abonnement. Pour en
lancer un exprès : `cargo test real_claude_code_answers -- --ignored --nocapture`. `real_bots` fait
travailler deux bots ensemble, l'un sur Claude Code, l'autre sur le modèle de `WILLY_TEST_*`. `real_room` mène le
salon de bout en bout avec ce seul modèle, sans abonnement ; `real_overseer` en fait son superviseur, et `real_overseer_asks` lui
soumet une idée encore floue. `real_bots_use_the_room` mène le salon avec Claude Code et Codex (sept messages courts environ). `real_bots_take_the_model_of_their_session`
change le modèle de Claude Code et de Codex dans une session, entre deux tours, et le vérifie dans leurs propres journaux (quatre
messages très courts).
