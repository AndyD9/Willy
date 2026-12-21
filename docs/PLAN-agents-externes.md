# Willy : agents externes (spec)

Spec du 8 décembre 2026, mise de côté le jour même au profit de `PLAN-superviseur.md`, **reprise le
9 décembre 2026** : on veut aussi pouvoir choisir, conversation par conversation, entre le modèle
local (la boucle de Willy) et un agent CLI (Claude Code, Codex, Gemini CLI…) qui fait le travail
lui-même, **sur l'abonnement de l'utilisateur, jamais par l'API**. Les deux plans se complètent :
dans `PLAN-superviseur.md` le CLI dirige le modèle local, ici il travaille à sa place. Ce qui a
changé le 9 décembre est dans « Le choix dans une conversation » ci-dessous ; le reste est la spec
du 8, ajustée là où ce choix la modifie.

## État (9 décembre 2026)

| # | Étape | État |
|---|-------|------|
| 1 | Le CLI dans un terminal, dans le dossier de la session | Fait |
| 2 | L'agent dans le fil de Willy | Fait pour Claude Code (essayé pour de vrai) et pour Gemini CLI (faux agent seulement). Codex : fait depuis, par `codex app-server` (voir `PLAN-bots.md`, étape 3). Pas fait : OpenCode |
| 3 | Une demande, plusieurs moteurs, garder le meilleur | Fait pour les moteurs qui conversent dans le fil. Essayé par les tests seulement |
| 4 | Pistes | « CLI sur le modèle local » écartée. « Étape de plan confiée à un agent externe » pas commencée |
| 5 | Changer de moteur en cours de conversation | Fait dans les deux sens. Essayé avec le vrai Claude Code et un vrai modèle local |

Chaque étape a sa section plus bas : d'abord le texte de la spec, gardé tel qu'il a été écrit, puis
« État » (ce qui est fait, les écarts, ce qui a été essayé). Là où les deux se contredisent, c'est
l'état qui dit ce que fait le code.

**Rien n'a encore été vu dans la fenêtre de Willy** : tout est vérifié par les tests et par des
essais en ligne de commande.

Reste à faire, par ordre :

1. Essayer le tout dans la fenêtre de Willy.
2. Un vrai tour avec Gemini CLI, quand l'utilisateur aura un compte (étape 2).
3. `agent_started` par agent plutôt que par session : dû depuis que deux agents conversent dans
   le fil (étape 5, « À faire ensuite »).
4. Codex dans le fil (celui de l'app ChatGPT fait l'affaire) ; OpenCode par ACP (étape 2).
5. La piste restante de l'étape 4.
6. Les petits restes notés dans chaque état : proposer par défaut le dernier moteur choisi,
   proposer le modèle local quand l'abonnement atteint sa limite, le menu des modèles de Gemini,
   les signaux des CLI pour le statut et les notifications.

---

Objectif : une session Willy peut être menée par un agent en ligne de commande (Claude Code, Codex,
Gemini CLI, OpenCode…) au lieu de la boucle de Willy, comme dans Orca. On garde ce que Willy fait
déjà : projets, une session isolée par worktree, relecture du diff, autorisations, plan, terminal.

Ce n'est **pas** un remplacement de la boucle de Willy : elle reste l'agent par défaut, celle qui
tire le meilleur d'un modèle local.

| # | Étape | Taille | Dépend de |
|---|-------|--------|-----------|
| 1 | Mode terminal : le CLI dans un terminal, dans le worktree de la session | M | — |
| 2 | Mode intégré : l'agent s'affiche dans le fil de Willy (sortie JSON du CLI, ou ACP) | L | 1 (modèle de données, préréglages) |
| 3 | Une demande, plusieurs agents : comparer et garder le meilleur | M | 1 (2 en profite) |
| 4 | Pistes : CLI sur le modèle local, étape de plan confiée à un agent externe | S à M | 1, 2 |
| 5 | Changer de moteur en cours de conversation | M | 1, 2 |

L'étape 1 partage son code avec l'étape 2 de `PLAN-superviseur.md` (préréglages, détection dans le
PATH, shell de connexion, terminal lié à la session, tampon rejoué) : il est écrit une fois, par la
première des deux qui est faite.

## Le choix dans une conversation (9 décembre 2026)

### Le moteur, propriété de la session

- Chaque conversation a un **moteur** : `Local` (la boucle de Willy et le modèle de llama.cpp, comme
  aujourd'hui, par défaut) ou un agent CLI détecté. Il est stocké dans `sessions.agent` (`NULL` =
  local), voir « Modèle de données ».
- Le sélecteur du pied du champ de saisie (`ComposerFooter.tsx`) devient un **sélecteur de moteur** :
  les modèles locaux d'un côté (« Local · qwen4… »), les agents CLI détectés de l'autre
  (« Claude Code », « Codex », « Gemini CLI »), dans le style d'Orca. Aujourd'hui ce sélecteur change
  le modèle de toute l'app (`settings.roles.main.model`) : le choix du moteur, lui, est **par
  session**. Le modèle local reste réglé pour toute l'app ; le rendre par session est hors de cette
  spec.
- Sur une nouvelle conversation, le moteur se choisit avant le premier message ; ⌘K propose aussi
  « Nouvelle conversation avec Claude Code », etc. Le dernier moteur choisi est proposé par défaut.
- Dans la barre latérale, une conversation porte la marque de son moteur (même marque que pour un
  superviseur, sans l'œil de la supervision).

### Abonnement, jamais l'API

- Willy lance le CLI tel que l'utilisateur l'utilise dans son terminal, avec la connexion qu'il y a
  faite (`claude` connecté à l'abonnement Claude, `codex` à ChatGPT, `gemini` au compte Google).
  Willy ne demande, ne lit, ne stocke aucune clé de ces services.
- **Willy retire de l'environnement du CLI** `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`,
  `OPENAI_API_KEY`, `GEMINI_API_KEY` et `GOOGLE_API_KEY` : si l'une est définie dans le shell de
  l'utilisateur, le CLI s'en servirait et facturerait à l'usage au lieu de l'abonnement. Une case
  par agent, décochée par défaut, permet de les garder.
- Si le CLI n'est pas connecté, le premier tour le dit : message « Connecte-toi d'abord » et bouton
  qui ouvre le terminal de la session avec la commande de connexion du CLI (`claude /login`, etc.).
- Chaque route du mode intégré (étape 2) est vérifiée sur ce point avant d'être activée : elle doit
  passer par la connexion du CLI, pas par une clé.

### Deux affichages

- **Terminal** (étape 1, comme Orca) : le CLI tel quel, toute son interface. Le plus sûr pour
  l'abonnement, rien à traduire. C'est par là qu'on commence.
- **Intégré** (étape 2) : l'agent dans le fil de Willy, avec les mêmes cartes d'outils, le même plan
  et les mêmes demandes d'autorisation qu'en local. Changer de moteur dans la même conversation
  (étape 5) n'est vraiment confortable que dans ce mode.

### Avec la supervision

Une conversation au moteur local peut être supervisée par un CLI (`PLAN-superviseur.md`). Une
conversation au moteur CLI n'a pas de superviseur : c'est déjà le CLI qui travaille.

## Ce qui existe déjà et qu'on réutilise

- `worktree.rs` : un worktree par session sur une branche `willy/…`, `changes` et `diff`.
- `terminal.rs` : un PTY par onglet (xterm.js côté interface), testé sous macOS et Windows.
- `ChangesDialog.tsx` : fichiers modifiés et diff d'une session.
- `AgentEvent` (`types.rs`) et le fil : texte, appels d'outils, résultats, plan, demandes
  d'autorisation avec diff (`respond_permission` : `allow`, `always`, `deny`).
- `tauri-plugin-notification` est déjà une dépendance.

Il n'existe **pas** encore de fusion d'une branche de session dans le projet : l'étape 3 l'ajoute.

---

## Modèle de données

Réécrit le 9 décembre 2026 d'après le code (la spec du 8 prévoyait un champ `kind`, une colonne
`agent_session` et une table `agent_sessions`, qui n'existent pas).

### Sessions

Trois colonnes de plus dans `sessions`, ajoutées par la boucle de migration de `store.rs` :

| Colonne | Contenu |
|---------|---------|
| `agent` | id de l'agent CLI qui mène la session ; `NULL` = la boucle de Willy et le modèle local |
| `agent_started` | posé dès qu'un CLI a été lancé pour la session (Claude Code dans le fil, ou le terminal d'un agent) : la fois suivante, on reprend sa conversation. **Par session, pas par agent** : voir l'étape 5, « À faire ensuite » |
| `batch` | id du lot quand la session vient d'une demande lancée sur plusieurs moteurs (étape 3) |

- Chaque message enregistré porte son auteur : champ `agent` du message (JSON), absent pour le
  modèle local. Il sert à dire qui a répondu et où le moteur a changé.
- L'id de conversation côté agent : Claude Code reçoit l'id de la session Willy comme le sien, il
  n'y a donc rien à garder. Celui de Gemini (ACP `sessionId`) est dans la table `kv`, clé
  `agent_session:<session>:<agent>`, supprimée avec la session.
- Le protocole du fil est une propriété de l'agent (`chat`), pas de la session. Un agent qui en a
  un s'affiche dans le fil, son terminal reste à un clic (décision 9).

### Réglages : la liste des agents

Section **Agents** des réglages, enregistrée dans `Settings` (`types.rs`) :

```rust
pub struct ExternalAgent {
    pub id: String,               // "claude", "codex", "gemini", "opencode", ou un id libre
    pub name: String,             // affiché
    pub command: String,          // programme lancé, tel qu'on le tape dans un terminal
    pub args: Vec<String>,        // nouvelle conversation ; {session} = id de la session Willy
    pub resume_args: Vec<String>, // reprendre la conversation de la session
    pub keep_api_keys: bool,      // laisser au CLI les clés d'API de l'environnement (décoché par défaut)
    pub chat: String,             // protocole du fil : "claude", "acp", ou vide = terminal seulement
    pub chat_args: Vec<String>,   // arguments qui lancent le CLI dans ce protocole (`--acp`)
}
```

Préréglages (`agents.rs`) :

| Agent | Terminal | Reprise (terminal) | Dans le fil |
|-------|----------|--------------------|-------------|
| Claude Code | `claude --session-id <id>` | `claude --resume <id>` | sa sortie JSON (`chat: "claude"`) |
| Codex | `codex` | `codex resume --last` | non |
| Gemini CLI | `gemini` | `gemini --resume latest` | ACP (`gemini --acp`) |
| OpenCode | `opencode` | `opencode --continue` | non |

`chat` et `chat_args` viennent toujours du préréglage, pas des réglages enregistrés. Les menus ne
proposent que les agents dont le programme est trouvé dans le PATH (sous Windows, aussi `.cmd` et
`.exe`) ; les réglages affichent les autres comme introuvables. Codex fait deux exceptions : un
Codex npm sans son programme natif (installation interrompue, « spawn … ENOENT ») ne compte pas, et
à défaut celui qu'embarque l'app ChatGPT (`ChatGPT.app/Contents/Resources/codex-cli/bin/codex`,
dans `/Applications` ou `~/Applications`) est lancé par son chemin. Les reprises de Codex, de Gemini
CLI et d'OpenCode n'ont pas été vérifiées sur la machine de développement.

La connexion aux services (compte Claude, ChatGPT, Google) reste celle du CLI. Willy ne lit, ne
stocke et ne transmet aucune clé de ces services. Les clés des serveurs de Willy (llama.cpp) ne sont
jamais passées dans l'environnement d'un agent externe.

---

## Étape 1 : mode terminal

L'équivalent d'Orca : le CLI tourne dans un vrai terminal, dans le dossier de la session.
L'utilisateur garde toute l'interface du CLI (commandes `/`, choix du modèle, etc.).

### Cœur (Rust)

- `Terminals::open` prend la commande à lancer : `Option<Program>` (programme, arguments,
  environnement), `None` = le shell de l'utilisateur comme aujourd'hui. Sous macOS et Linux, le CLI
  est lancé via le shell de connexion (`$SHELL -lc …`) pour retrouver le PATH de l'utilisateur
  (nvm, Homebrew) : une app lancée du Dock n'a pas le PATH du terminal.
- `term_open` reçoit `agent: bool`. Avec `true`, il lit `sessions.agent`, trouve l'agent dans les
  réglages et lance sa commande (ou `resume_args` si la session a déjà tourné).
- Le terminal de l'agent est **lié à la session**, pas à l'onglet affiché : il continue quand on
  change de session, et il est fermé par `delete_session`. `Terminals` garde pour cela une table
  session → id de terminal.
- `create_session` reçoit `agent: Option<String>`. Une session d'agent externe est **isolée par
  défaut** quand le projet est un dépôt git (décision 1).
- La sortie de chaque terminal d'agent garde un petit tampon (les derniers ~200 Ko) : en revenant
  sur la session, xterm.js le rejoue au lieu de montrer un écran vide.

### Statut

Chaque session d'agent a un statut, envoyé à l'interface par un événement `agent-status` :

| Statut | Quand |
|--------|-------|
| `working` | de la sortie dans les 3 dernières secondes |
| `waiting` | plus de sortie depuis 3 s après en avoir eu, ou caractère BEL reçu |
| `exited` | le processus s'est terminé |

C'est une heuristique, suffisante pour la barre latérale. Les CLI qui savent prévenir (hooks de
Claude Code, `notify` de Codex) seront branchés à l'étape 3.

### Interface

- **Nouvelle session** : un menu propose Willy et les agents détectés. ⌘K : « Nouvelle session avec
  Claude Code », etc.
- **Vue de la session** : pour un agent terminal, le terminal prend la place du fil et du champ de
  saisie. L'en-tête garde le titre, la branche et le bouton des modifications.
- **Barre latérale** : le nom de l'agent et une pastille de statut (`waiting` est mis en avant :
  c'est là qu'on doit intervenir).
- **Après un redémarrage de l'app** : le processus a disparu. La vue affiche « Relancer Claude Code »,
  qui utilise `resume_args`.
- Titre de la session : le premier prompt n'est pas visible par Willy en mode terminal. Le titre est
  « Claude Code · willy/1a2b3c4d », modifiable à la main.

### Tests

- `terminal.rs` : lancer un programme donné (un script qui affiche un marqueur) au lieu du shell,
  macOS et Windows (la CI Windows existe).
- Statut : un faux agent qui écrit, se tait, sonne puis sort ; vérifier la suite des statuts.
- Préréglages : détection dans un PATH de test contenant des faux `claude` et `codex.cmd`.

**Fini quand :** depuis l'app, on crée une session isolée « Claude Code » sur Willy, on lui fait
modifier un fichier, la pastille passe à `waiting` quand il attend, on relit le diff dans la fenêtre
des modifications, et la session se relance après un redémarrage de l'app.

### État (9 décembre 2026) : fait

Dans `agents.rs`, `commands/agents.rs`, `AgentTerminal.tsx`, avec ces écarts par rapport au texte
ci-dessus :

- Claude Code reçoit l'id de la session Willy (`--session-id`, reprise par `--resume <id>`) au lieu
  de `--continue` : deux sessions dans le même dossier ne se mélangent pas. Les autres CLI
  reprennent la dernière conversation du dossier.
- Le shell qui lance le CLI est de connexion **et interactif** (`-l -i -c`) : nvm et Homebrew posent
  souvent le PATH dans le fichier des shells interactifs. Les clés d'API sont retirées dans ce shell,
  après ses fichiers de démarrage, qui ont pu les exporter.
- Le terminal de l'agent s'ouvre par `agent_open` et se retrouve par `agent_attach`, plutôt que par
  un `term_open(agent: true)`.
- Statut : une sortie qui suit une frappe de moins de 200 ms est son écho et ne compte pas comme du
  travail ; un BEL qui termine une séquence OSC (titre de fenêtre) n'est pas une sonnerie.
- Quand le CLI ne tourne pas, deux boutons : « Relancer » (reprise) et « Nouvelle conversation ».
- Choisir un agent dans le menu d'une session déjà créée garde son dossier (isolée ou non) ; la
  décision 1 s'applique aux sessions créées « Avec Claude Code ».
- Pas encore fait : proposer par défaut le dernier moteur choisi. Pas vérifié sur cette machine :
  les reprises de Codex (installation cassée ici), de Gemini CLI et d'OpenCode, et le shell fish.

---

## Étape 2 : mode intégré

### Deux routes (9 décembre 2026)

- **Sortie JSON du CLI** : le CLI tourne sans fenêtre et écrit ses événements en JSON, une ligne par
  événement. Willy les traduit en `AgentEvent`, comme le tableau de `mapping.rs` ci-dessous.
  - Claude Code : `claude -p --input-format stream-json --output-format stream-json --verbose`,
    reprise par `--resume <id>`. Les demandes d'autorisation passent par
    `--permission-prompt-tool stdio` : le CLI les écrit sur sa sortie et lit la réponse sur son
    entrée (prévu d'abord par un outil `willy_approve` du serveur MCP ; voir l'état en tête).
  - Codex : `codex exec --json`, reprise par `codex exec resume` (à vérifier).
  - Gemini CLI : `gemini -p --output-format stream-json`. Non retenu : Gemini passe par ACP.
  - Pas de Node, pas d'adaptateur tiers, et `claude -p` passe par la connexion du CLI.
- **ACP** (spec du 8, ci-dessous) : un protocole commun à tous les agents, natif pour Gemini. Pour
  Claude Code et Codex il faudrait des adaptateurs npm : non retenu, ils passent par leur sortie
  JSON.

Décidé (décision 7) : la sortie JSON pour Claude Code d'abord (premier CLI de `PLAN-superviseur.md`, et le
serveur MCP existe déjà), ACP pour Gemini. Les deux routes produisent les mêmes `AgentEvent` :
l'interface ne fait pas la différence.

### Route ACP

Spec du 8 décembre, gardée telle quelle. Ce qui a été fait pour Gemini s'en écarte sur deux points
importants : un seul fichier (`agents/acp.rs`) au lieu d'un module `acp/`, et **ni `fs/*` ni
`terminal/*`**, donc pas d'écritures bornées au dossier par Willy. Voir « État » plus bas.

Willy devient client de l'[Agent Client Protocol](https://agentclientprotocol.com) : JSON-RPC sur
l'entrée et la sortie standard de l'agent. L'agent s'affiche alors dans le fil de Willy, avec les
mêmes cartes d'outils, le même panneau de plan et les mêmes demandes d'autorisation que la boucle
de Willy.

#### Cœur (Rust)

Nouveau module `src-tauri/src/acp/` :

- `client.rs` : lance l'agent, `initialize` (capacités du client : lecture et écriture de fichiers,
  terminal), `session/new` (ou `session/load` si l'agent annonce `loadSession` et que
  `agent_session` est connu), `session/prompt`, `session/cancel`. Un processus par session, gardé
  dans `SessionState` et arrêté par `delete_session`.
  Crate : `agent-client-protocol` (SDK Rust officiel). Comme pour MCP, si elle se révèle trop
  lourde ou instable, un client JSON-RPC écrit à la main (on a déjà celui de `mcp/client.rs`).
- `mapping.rs` : les notifications `session/update` deviennent des `AgentEvent` :

  | ACP | Willy |
  |-----|-------|
  | `agent_message_chunk` | `TextDelta` |
  | `agent_thought_chunk` | `ReasoningDelta` |
  | `tool_call` | `ToolCall` (nom = `kind` + titre, arguments = entrée brute) |
  | `tool_call_update` (`completed`, `failed`) | `ToolResult`, avec le contenu (texte ou diff) |
  | `plan` | `Plan` (`pending`, `in_progress`, `completed` : mêmes statuts) |
  | fin de `session/prompt` | `AssistantEnd` puis `TurnEnd` |
  | erreur JSON-RPC | `Error` |

  Les messages sont enregistrés dans `messages` comme ceux de Willy : la session se rouvre et se
  relit comme les autres.
- `permissions.rs` : `session/request_permission` passe par le même chemin que la boucle de Willy
  (`state.pending`, `respond_permission`). Le mode de la session répond seul quand il le peut, d'après
  le `kind` de l'appel :

  | `kind` ACP | Manuel | Auto | Complet / Yolo |
  |------------|--------|------|----------------|
  | `read`, `search`, `think`, `fetch` | autorisé | autorisé | autorisé |
  | `edit`, `delete`, `move` | demande | autorisé | autorisé |
  | `execute`, `other` | demande | demande | autorisé |

  Réponse de l'utilisateur : `allow` → option `allow_once`, `always` → `allow_always`, `deny` →
  `reject_once`. Si l'agent ne propose pas l'option voulue, on prend la plus proche dans le même sens.
- `fs.rs` : `fs/read_text_file` et `fs/write_text_file` sont faits par Willy, **limités au dossier de
  la session** (refus hors de `session_root`). L'écriture passe par le même code que l'outil
  d'écriture de Willy, pour que le diff s'affiche pareil.
- `terminal/*` (commandes lancées par l'agent) : exécutées comme l'outil `bash` de Willy, dans le
  dossier de la session, avec sortie récupérée.

#### Interface

- Même fil, même champ de saisie. Les pièces jointes sont envoyées en `resource_link`.
- Le bouton Arrêter envoie `session/cancel`.
- Si l'agent expose des modes (`session/set_mode`) ou des modèles, un menu dans le pied du champ de
  saisie. Sinon rien.
- Ce qui n'a pas de sens pour un agent externe est masqué : occupation du contexte, cache de prompt,
  vitesse de génération, résumé, retour arrière (sauf si l'agent le permet), orchestrateur.
- Un agent qui demande une connexion (`authenticate`) : message « Connecte-toi d'abord dans le
  terminal » et un bouton qui ouvre le terminal de la session avec la commande de connexion du CLI.

#### Dépendance à Node

Sans objet aujourd'hui : aucun agent ne passe par un adaptateur npm (Claude Code par sa sortie
JSON, Gemini en ACP natif). Le texte d'origine, au cas où Codex passerait un jour par `codex-acp` :
les adaptateurs de Claude Code et Codex sont des paquets npm, il faut Node (`npx`). Willy le
détecte et, s'il manque, l'agent reste disponible en mode terminal seulement, avec une explication.

#### Tests

- Un faux agent ACP (`mock_acp.rs`, sur le modèle de `mock_llm.rs`) : il répond à `initialize`,
  envoie du texte, un appel d'outil avec diff, un plan, une demande d'autorisation, puis termine.
  Tests : suite d'`AgentEvent` attendue, réponse automatique selon le mode, refus d'une écriture hors
  du dossier, annulation en cours de tour.
- Test `--ignored` contre le vrai `gemini --acp` (natif, sans Node).

**Fini quand :** une session « Gemini (intégré) » sur Willy affiche ses lectures, ses modifications
avec diff et son plan dans le fil ; en mode Manuel, une modification attend Entrée / Échap ; la
session se rouvre après un redémarrage avec son historique.

### État (9 décembre 2026)

#### Claude Code, par sa sortie JSON : fait

Dans `agents/chat.rs`. Essayé avec le vrai Claude Code 2.1.202 sur un abonnement (trois messages
courts) : une réponse avec réflexion au fil de l'eau, une écriture de fichier avec demande d'autorisation acceptée dans Willy, une reprise
par `--resume`, et le refus « Not logged in » d'un CLI non connecté. Pas encore vue dans la fenêtre
de Willy, et pas essayés pour de vrai : un refus d'autorisation, l'arrêt en cours de tour, un
sous-agent. Ce qui est fait, et les écarts :

- C'est l'affichage **par défaut** d'une session menée par Claude Code (décision 9) : le fil, le
  champ de saisie, les cartes d'outils et les demandes d'autorisation de Willy. Le terminal de
  l'étape 1 devient la seconde vue : bouton « Terminal » sous le champ de saisie, « Revenir au
  chat » dans le terminal. Les deux partagent la même conversation (`--session-id` puis `--resume`
  sur l'id de la session Willy). Ce qui s'est dit dans le terminal n'apparaît pas dans le fil.
- Un processus par tour : `claude -p --input-format stream-json --output-format stream-json
  --verbose --include-partial-messages`, lancé par le même shell de connexion que le terminal, clés
  d'API retirées.
- Autorisations : `--permission-prompt-tool stdio` au lieu d'un outil `willy_approve` sur le serveur
  MCP. Le CLI écrit sa demande sur sa sortie (`control_request`, `can_use_tool`) et Willy répond sur
  son entrée : rien à configurer, pas de serveur à joindre. Le mode de la session choisit celui du CLI : Manuel → `default`, Auto →
  `acceptEdits`, Complet et Yolo → `bypassPermissions`.
- Les outils de Claude Code sont renommés dans le vocabulaire de Willy (`Read` → `read_file`,
  `Edit` → `edit_file`, `Bash` → `bash`, `TodoWrite` → le plan…) pour reprendre ses cartes ; les
  autres s'affichent tels quels. `AskUserQuestion` est désactivé : il pose ses questions en texte.
- Arrêter le tour envoie `interrupt`, puis tue le CLI s'il ne conclut pas en 3 s.
- Si Willy et le CLI ne sont pas d'accord sur l'existence de la conversation, Willy réessaie une
  fois dans l'autre sens (`--session-id` ↔ `--resume`).
- Pas dans une session menée par un agent : `/compact`, `/plan`, modifier ou relancer le dernier
  message, le superviseur. La jauge de contexte n'est pas alimentée.
- Le CLI charge la configuration de l'utilisateur, serveurs MCP compris. Si Willy y est déclaré
  comme serveur (`PLAN-superviseur.md`), ses outils `willy_*` sont retirés à l'agent que Willy
  lance (`--disallowedTools AskUserQuestion,mcp__willy`) : il ne pilote pas Willy depuis Willy.
  La règle vise le serveur nommé `willy`, le nom que donne la commande affichée dans les
  réglages ; lue dans le binaire du CLI, pas essayée avec un serveur déclaré.
- Dans ces sessions, le fil, les demandes d'autorisation, les bandeaux, le champ de saisie et les
  notifications nomment l'agent (« Claude Code ») au lieu de Willy, avec sa pastille (`speaker.tsx`).
- Le CLI donne aussi, non exploités : les tokens de chaque appel (`usage`, de quoi alimenter la
  jauge), le coût du tour (`total_cost_usd`) et l'état des limites de l'abonnement
  (`rate_limit_event`).

#### Gemini CLI, par ACP : fait, jamais essayé pour de vrai

Dans `agents/acp.rs`, sur la route ACP décrite plus haut, avec ces choix et ces écarts :

- Poignée de main relevée sur le vrai Gemini CLI 0.33.1, sans lui envoyer de message :
  `initialize` (version 1, `loadSession`), `session/new` (id, modes `default` / `autoEdit` /
  `yolo` / `plan`, modèles), erreurs de `session/load` et `session/set_mode`. Il est natif
  (`gemini --acp`) : pas de Node à détecter, pas d'adaptateur.
- Il met environ 9 s à répondre à `initialize` : **un processus par session, gardé ouvert**
  d'un tour à l'autre (`AppState.acp`), fermé avec la session ou quand on change de moteur.
  Après un redémarrage de Willy, `session/load` recharge sa conversation (ce qu'il rejoue est
  ignoré) ; s'il l'a perdue,
  `session/new` et le compte rendu de toute la conversation (`relay::whole`). L'id de sa
  conversation est gardé par session et par agent (`kv`, clé `agent_session:…`).
- Écart : écrit à la main (JSON-RPC, une ligne par message) plutôt qu'avec la crate
  `agent-client-protocol`. Et **Willy n'annonce aucune capacité de client** (ni `fs/*` ni
  `terminal/*`) : l'agent lit, écrit et lance ses commandes lui-même dans le dossier de la
  session, et demande l'accord par `session/request_permission`. Les écritures ne passent donc
  pas par le code de Willy et ne sont pas bornées au dossier par Willy.
- Modes : Manuel → `default`, Auto → `autoEdit`, Complet et Yolo → `yolo` (`session/set_mode`,
  si l'agent propose ce mode). Réponse à une demande : `allow_once` ou `reject_once`, à défaut
  l'option la plus proche dans le même sens ; « toujours » est retenu par Willy, pas par l'agent.
- Outils nommés d'après leur genre ACP (`read` → `read_file`, `edit` avec diff → `edit_file`
  ou `write_file`, `execute` → `bash`, `search` → `grep`…), chemins relatifs au dossier.
- Arrêt : `session/cancel`, puis le processus est tué s'il ne conclut pas en 5 s. Un outil
  resté sans résultat en reçoit un (« interrompu »), pour que l'historique reste lisible par
  un autre moteur.
- Essayé avec un faux agent ACP en shell : un tour complet, le processus réutilisé, le
  rechargement, la conversation perdue, une autorisation acceptée puis refusée, l'arrêt, un
  agent qui meurt.
- **Jamais essayé avec le vrai Gemini au-delà de la poignée de main** : l'utilisateur n'a pas de
  compte Gemini. `session/new` réussit sans compte, ce qui ne prouve donc pas la connexion ; le
  premier vrai message échouera sans doute sur une erreur de connexion. Willy la reconnaît par
  mots-clés dans le message d'erreur (`login_hint`), ce qui n'a pas été vu avec le vrai CLI. La
  forme réelle de ses appels d'outils et de ses demandes d'autorisation reste aussi à vérifier.
  Test prêt, à lancer une fois connecté : `cargo test real_gemini -- --ignored --nocapture` (un
  message, sur `gemini-2.5-flash`).
- Pas fait : le menu des modèles de l'agent, les pièces jointes en `resource_link` (elles
  partent en chemins dans le texte), retirer à Gemini les outils `willy_*` si Willy est
  déclaré chez lui comme serveur MCP, le terminal de Gemini qui partage la conversation du fil
  (non vérifié).

#### Codex et OpenCode : pas faits à cette étape

Codex l'a été ensuite, par `codex app-server` et non `codex exec` : voir `PLAN-bots.md`, étape 3.

- Codex : par `codex exec --json`. Son installation est cassée sur la machine de développement
  (binaire manquant dans le paquet npm) : rien n'a pu être vérifié, à reprendre une fois réinstallé.
- OpenCode : par ACP (`opencode acp`, à vérifier), sur le client déjà écrit pour Gemini.
- En attendant, ces deux agents n'ont que leur terminal (étape 1).

---

## Étape 3 : une demande, plusieurs agents

- **Lancer sur…** : depuis le champ de saisie d'une nouvelle session, choisir plusieurs agents
  (Willy compris). Une session isolée par agent, regroupées par une colonne `sessions.batch`.
  En mode intégré, le prompt part tout seul ; en mode terminal, il est écrit dans le terminal une
  fois le CLI prêt (à valider : certains CLI acceptent le prompt en argument, ce qui est plus sûr).
- **Comparer** : une vue liste les sessions du lot avec statut, fichiers modifiés, lignes
  ajoutées / retirées, et ouvre le diff de chacune.
- **Garder celle-ci** : fusionne la branche de la session dans la branche courante du projet
  (`git merge --no-ff`, arrêt propre et message clair en cas de conflit), puis propose de supprimer
  les autres worktrees (les branches restent, comme aujourd'hui).
- **Notifications** : notification système quand un agent passe à `waiting` ou se termine alors que
  la fenêtre n'a pas le focus. Branchement des signaux fiables quand le CLI en a (hooks
  `Notification` et `Stop` de Claude Code, `notify` de Codex), à préférer à l'heuristique.

**Fini quand :** une même demande lancée sur Willy, Claude Code et Codex donne trois sessions, la
vue de comparaison les montre côte à côte, et « Garder celle-ci » fusionne la branche choisie.

**État (9 décembre 2026) : fait pour les moteurs qui conversent dans le fil** (le modèle local,
Claude Code et Gemini CLI), dans `batch.rs`, `useCompare.ts`, `EnginesDialog.tsx`, `CompareDialog.tsx`.

- **Lancer** : dans une session encore vide d'un projet git, le bouton « Comparer » sous la zone de
  saisie ouvre le choix des moteurs. La demande suivante part chez chacun (`launch_batch`) : une
  session isolée par moteur, même `sessions.batch`. La session vide d'où elle est partie disparaît,
  la première du lot s'ouvre. Un lot refusé (moteur inconnu, pas de dépôt git, agent en terminal
  seul) ne crée rien.
- **Comparer** : le bouton « Comparer N moteurs » de l'en-tête d'une session du lot ouvre la vue :
  par moteur, son état (au travail, attend ton accord, a terminé), les fichiers et lignes modifiés,
  le temps de travail, sa branche ; « Ouvrir », « Diff », « Garder ».
- **Garder** (`keep_session`) : après confirmation, le travail en cours de la session est commité
  sur sa branche (`git add -A`, message = titre de la session), puis la branche est fusionnée dans
  la branche courante du projet (`git merge --no-ff`). En cas de conflit la fusion est annulée
  (`git merge --abort`) et le message donne la commande pour la faire à la main. Willy propose
  ensuite de supprimer les autres sessions du lot (leurs branches restent).
- **Notifications** : celles des tours existaient déjà (fin de tour, demande d'accord) et valent
  pour chaque session du lot. Les hooks des CLI ne sont pas branchés.
- Écarts : les agents qui n'ont que leur terminal (Codex, OpenCode) ne peuvent pas
  faire partie d'un lot, puisque Willy ne sait pas leur envoyer la demande tout seul : le « fini
  quand » avec Codex attend son mode intégré (étape 2). Les sessions d'un lot ne sont pas
  regroupées dans la barre latérale.
- Essayé par les tests : un lot modèle local (serveur simulé) + faux CLI, chacun dans son
  worktree ; la fusion, le conflit, les refus. Pas essayé : un lot avec le vrai Claude Code, un
  lot avec Gemini CLI (même avec le faux agent ACP), ni la fenêtre de Willy (choix des moteurs,
  vue de comparaison).

---

## Étape 4 : pistes

- **Les CLI sur le modèle local.** Codex et OpenCode savent viser un serveur compatible OpenAI :
  un préréglage « Codex sur llama.cpp » passerait le serveur de Willy en configuration. Pour Claude
  Code (`ANTHROPIC_BASE_URL`), il faut d'abord vérifier que llama.cpp sert l'API Anthropic avec les
  appels d'outils. Attention : la clé de llama-server devrait alors être passée à l'agent ; à faire
  seulement sur demande explicite dans le préréglage.
  **Écartée le 9 décembre 2026** : un moteur « Claude Code (modèle local) » a été écrit puis
  retiré à la demande de l'utilisateur, avant d'être fini. Ce qui a été relevé au passage :
  llama.cpp (build 12359) et Ollama 0.40 répondent sur `/v1/messages` à une demande de texte, et
  Claude Code 2.1.202 lancé avec `ANTHROPIC_BASE_URL` et `ANTHROPIC_AUTH_TOKEN` répond par Ollama.
  Les appels d'outils par cette voie n'ont pas été vérifiés.
- **Étape de plan confiée à un agent externe** : l'orchestrateur (`orchestrator.rs`) pourrait
  exécuter une étape avec un agent ACP au lieu d'un sous-agent local. Utile pour une étape que le
  modèle local rate. **Pas commencée.**

---

## Étape 5 : changer de moteur en cours de conversation

Ajoutée le 9 décembre 2026. Exemple : le modèle local bloque sur un bug, on passe la même conversation
à Claude Code, puis on revient au local pour la suite.

- Le sélecteur de moteur reste actif dans une conversation commencée. Changer de moteur ne touche
  pas aux fichiers : la session garde son dossier ou son worktree, le nouveau moteur repart de là.
- **Ce que reçoit le nouveau moteur** : un CLI ne connaît pas l'historique de Willy, et le modèle
  local ne connaît pas celui du CLI. Le premier message au nouveau moteur contient donc un résumé de
  la conversation (`compact::summarize`, fait par le modèle local), les fichiers modifiés depuis le
  début de la session, et la demande en cours.
- **Retour vers le local** : en mode intégré, Willy a les messages du CLI et les résume comme les
  siens. En mode terminal, il ne les voit pas : il ne transmet que les fichiers modifiés et le dernier
  message de l'utilisateur, et le dit.
- Dans le fil, un séparateur marque chaque changement : « Suite avec Claude Code », « Retour au
  modèle local ». Chaque message garde la marque du moteur qui l'a écrit.
- Pas de changement pendant un tour : on arrête d'abord le tour en cours.
- Chaque moteur garde sa propre conversation (`agent_session` par moteur) : revenir à Claude Code
  reprend sa conversation (`--resume`) avec, en plus, le résumé de ce qui s'est passé entre-temps.

**État (9 décembre 2026) : les deux sens sont faits** pour un agent qui converse dans le fil :
Claude Code, et Gemini CLI par le même chemin (essayé pour lui avec le faux agent ACP seulement).
D'abord le sens agent CLI → modèle local :

- Le sélecteur de moteur reste actif entre deux tours. Choisir un modèle local dans une
  conversation menée par Claude Code la rend au modèle local (`set_session_agent(id, null)`).
- Écart avec le texte ci-dessus : **pas de résumé dans ce sens**. Willy a déjà enregistré les
  réponses et les appels d'outils du CLI dans son propre format ; le modèle local reçoit donc
  l'historique tel quel (`Store::history` regroupe les morceaux d'une réponse du CLI en un seul
  message), et le résumé automatique de Willy s'en charge s'il est trop long. Son premier message
  après la bascule porte une consigne, non enregistrée : la conversation était menée par un autre
  agent, n'utiliser que ses propres outils (`agent::handoff_note`).
- Chaque message enregistré porte son auteur (`Message.agent`, absent pour le modèle local). Le fil
  commence un nouveau groupe de réponses, avec le nom et la pastille de l'auteur, quand le moteur
  change. Pas de séparateur « Suite avec… » : l'en-tête du groupe suffit.
- Un agent qui n'a que son terminal ne peut prendre que ce qu'il connaît : une conversation vide,
  ou une conversation dont il a échangé le dernier message. Sinon Willy refuse et dit pourquoi.
- Le dernier échange avec un agent CLI ne se modifie pas et ne se relance pas, même une fois le
  modèle local revenu : le CLI garde sa propre conversation.
- Essayé avec un faux CLI puis un serveur de modèle simulé (forme de l'historique envoyé), et avec
  un vrai modèle local, llama3.2 sur Ollama, qui reprend la conversation et répond juste. Pas
  essayé sur llama.cpp avec le modèle de tous les jours, ni dans la fenêtre de Willy.

Puis le sens **modèle local → agent CLI** (`agents/relay.rs`) :

- Le CLI garde sa propre conversation et ne voit pas celle de Willy. Quand il prend ou reprend une
  conversation qui a avancé sans lui, son prochain message commence par un compte rendu de ce
  qu'il a manqué : les demandes de l'utilisateur, les réponses, une ligne par appel d'outil
  (échecs signalés), les fichiers écrits ou modifiés, et le résumé de Willy s'il y en a un.
  « Manqué » = tout ce qui suit le dernier message échangé avec lui.
- Écart avec le texte ci-dessus : **le compte rendu est fabriqué sans modèle**, à partir des
  messages enregistrés, au lieu d'un résumé fait par le modèle local. Il est immédiat, et la
  bascule marche même quand le serveur local est arrêté (souvent la raison de basculer). Il est
  borné à 24 000 caractères : au-delà, le début est omis. L'agent a le dossier pour le détail.
- Le compte rendu n'est ni enregistré ni affiché ; une note dans le fil dit qu'il est parti, et
  sur combien de messages. Au tour suivant l'agent sait tout : plus de compte rendu.
- Avant la bascule, Willy demande confirmation quand la conversation a avancé sans l'agent : c'est
  le moment où son contenu sort de la machine.
- Essayé avec un faux CLI (le message qu'il reçoit, ce qui est enregistré, le tour suivant), puis
  avec le vrai Claude Code (un message, modèle haiku) : sans lire aucun fichier, il a donné le mot
  choisi par le modèle local et le fichier où il était noté, donc d'après le seul compte rendu.
  Essai à relancer avec `cargo test real_claude_code_takes_over -- --ignored --nocapture`. Pas
  essayé : une reprise après un vrai `--resume`, un long compte rendu coupé, la fenêtre de Willy.
- À faire ensuite : proposer « continuer en local » quand le CLI signale la limite de
  l'abonnement (`rate_limit_event`) ; la consigne de reprise pour `/plan` ; quitter un agent qui
  n'a que son terminal.
- **Dû maintenant** que deux agents conversent dans le fil : `agent_started` par agent plutôt que
  par session. Aujourd'hui, si le terminal d'un autre agent a déjà été ouvert dans la session,
  Claude Code tente de reprendre une conversation qu'il n'a pas (Willy réessaie alors dans
  l'autre sens, une fois), et son compte rendu commence par « depuis ton dernier message » au
  lieu de « tu prends une conversation commencée sans toi ». Gemini n'est pas touché : il a son
  propre id de conversation par agent.

**Fini quand :** dans une même conversation sur Willy, le modèle local écrit un premier jet, Claude
Code (mode intégré) le corrige en voyant le résumé et les fichiers, le modèle local termine, et le
fil montre les trois parties avec leur moteur.

---

## Sécurité

- Un agent externe tourne avec les droits de l'utilisateur, comme ses CLI dans un terminal.
  L'isolation par worktree protège le dépôt principal, pas le reste de la machine.
- **Dans le fil non plus, Willy ne confine pas l'agent.** La spec prévoyait que les lectures,
  écritures et commandes passent par Willy et restent dans le dossier de la session : ce n'est pas
  ce qui a été fait. Claude Code et Gemini CLI agissent eux-mêmes ; Willy ne fait que répondre à
  leurs demandes d'accord, selon le mode de la session. Ce n'est pas un bac à sable.
- Passer une conversation à un agent CLI envoie hors de la machine le compte rendu de ce qui s'y
  est dit : Willy demande confirmation avant. Les secrets que la conversation contiendrait ne sont
  pas filtrés.
- Aucune clé de Willy dans l'environnement d'un agent. L'exception envisagée à l'étape 4 a été
  écartée avec elle.

## Risques

- **ACP change vite** : le client est écrit à la main sur la version 1 du protocole et refuse les
  autres ; faux agent dans les tests ; test réel `--ignored`, jamais lancé faute de compte.
- **Windows** : lancer des `.cmd` depuis un PTY, chemins avec `\`. La CI Windows le verra, mais il
  faut des tests qui le couvrent (ceux des faux agents sont réservés à Unix).
- **Statut heuristique en mode terminal** : un CLI qui affiche une animation pendant qu'il attend
  restera `working`. Les signaux des CLI (hooks) devaient le corriger à l'étape 3 : pas branchés.
- **Coût** : les agents cloud consomment le compte de l'utilisateur ; lancer un lot de 3 agents
  coûte 3 fois plus. À dire dans l'interface du lot.

## Décisions (8 décembre 2026)

1. Une session d'agent externe est **isolée par défaut** quand le projet est un dépôt git.
2. ~~Mode intégré : on commence par **Gemini** (ACP natif, sans Node), puis Claude Code, puis Codex.~~ Remplacée par la décision 7.
3. ~~**Node** est une dépendance optionnelle, seulement pour les adaptateurs ACP de Claude Code et
   Codex. Sans Node, ces agents restent disponibles en mode terminal.~~ Sans objet depuis la
   décision 7 : aucun agent ne passe par un adaptateur npm.
4. ~~**Un seul mode par agent** (terminal ou intégré), pas de bascule dans la session. Pour avoir les
   deux, on déclare deux agents (par exemple « Claude Code » et « Claude Code (intégré) »).~~
   Remplacée par la décision 9.

## Décisions (9 décembre 2026)

5. Le moteur se choisit **par conversation**, dans le pied du champ de saisie ; local par défaut.
6. **Jamais l'API** : les variables de clé des services sont retirées de l'environnement du CLI,
   sauf case cochée pour cet agent.
7. Ordre : **mode terminal** d'abord (étape 1), puis mode intégré **Claude Code par sa sortie JSON**,
   ce qui remplace la décision 2 (Gemini par ACP d'abord), puis Gemini par ACP.
8. **On peut changer de moteur dans une conversation** (étape 5) : ce n'est pas la même chose que la
   décision 4, qui porte sur le mode d'affichage d'un agent, et qui reste.
9. **Le chat d'abord** : ce qui était demandé, c'est Claude dans le fil de Willy sur l'abonnement,
   comme le « Chat UI » d'Orca, pas son terminal. Un agent avec lequel Willy sait converser
   s'affiche dans le fil ; son terminal reste à un clic, sur la même conversation. Cela remplace la
   décision 4 (deux agents déclarés pour avoir les deux affichages).
10. **Pas de CLI branché sur le modèle local** (piste de l'étape 4) : écrit puis retiré le jour même.
