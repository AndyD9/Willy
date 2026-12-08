# Willy : agents externes (spec)

Spec du 8 décembre 2026, **mise de côté** : le besoin réel est l'inverse, un agent CLI qui pilote le modèle local de Willy (voir `PLAN-superviseur.md`). Le lancement des CLI dans un terminal (étape 1 ci-dessous) y est repris pour lancer le superviseur ; le mode intégré par ACP est abandonné.

Objectif : une session Willy peut être menée par un agent en ligne de commande (Claude Code, Codex,
Gemini CLI, OpenCode…) au lieu de la boucle de Willy, comme dans Orca. On garde ce que Willy fait
déjà : projets, une session isolée par worktree, relecture du diff, autorisations, plan, terminal.

Ce n'est **pas** un remplacement de la boucle de Willy : elle reste l'agent par défaut, celle qui
tire le meilleur d'un modèle local.

| # | Étape | Taille | Dépend de |
|---|-------|--------|-----------|
| 1 | Mode terminal : le CLI dans un terminal, dans le worktree de la session | M | — |
| 2 | Mode intégré : Willy client ACP, l'agent s'affiche dans le fil de Willy | L | 1 (modèle de données, préréglages) |
| 3 | Une demande, plusieurs agents : comparer et garder le meilleur | M | 1 (2 en profite) |
| 4 | Pistes : CLI sur le modèle local, étape de plan confiée à un agent externe | S à M | 1, 2 |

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

### Sessions

Deux colonnes de plus dans `sessions`, ajoutées par la boucle de migration de `store.rs` :

| Colonne | Contenu |
|---------|---------|
| `agent` | id de l'agent externe ; `NULL` = la boucle de Willy |
| `agent_session` | id de session côté agent (ACP `sessionId`), pour reprendre une conversation |

Le mode (terminal ou intégré) est une propriété de l'agent, pas de la session : un agent configuré
« ACP » s'ouvre toujours dans le fil, un agent « terminal » toujours dans le terminal.

`Session` (`types.rs`) gagne `agent: Option<String>`. L'interface s'en sert pour choisir la vue.

### Réglages : la liste des agents

Nouvelle section **Agents** dans les réglages, enregistrée dans `Settings` :

```rust
pub struct ExternalAgent {
    pub id: String,            // "claude", "codex", "gemini", "opencode", ou un id libre
    pub name: String,          // affiché dans la barre latérale
    pub kind: String,          // "terminal" | "acp"
    pub command: String,       // programme lancé
    pub args: Vec<String>,
    pub resume_args: Vec<String>, // mode terminal : reprendre la dernière conversation
    pub env: Vec<(String, String)>,
    pub enabled: bool,
}
```

Préréglages proposés (à vérifier un par un sur la version installée, surtout les reprises) :

| Agent | Terminal | Reprise (terminal) | ACP |
|-------|----------|--------------------|-----|
| Claude Code | `claude` | `claude --continue` | `npx -y @zed-industries/claude-agent-acp@<version>` |
| Codex | `codex` | `codex resume --last` | `npx -y @zed-industries/codex-acp@<version>` |
| Gemini CLI | `gemini` | `gemini --resume` | `gemini --acp` (natif) |
| OpenCode | `opencode` | à vérifier | à vérifier |

Un préréglage n'apparaît que si son programme est trouvé dans le PATH (sous Windows, chercher aussi
`.cmd` et `.exe`, l'installation npm crée des `.cmd`). Les versions des adaptateurs ACP sont
**figées** dans le préréglage : ils évoluent vite, et une montée de version se teste.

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

---

## Étape 2 : mode intégré (ACP)

Willy devient client de l'[Agent Client Protocol](https://agentclientprotocol.com) : JSON-RPC sur
l'entrée et la sortie standard de l'agent. L'agent s'affiche alors dans le fil de Willy, avec les
mêmes cartes d'outils, le même panneau de plan et les mêmes demandes d'autorisation que la boucle
de Willy.

### Cœur (Rust)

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

### Interface

- Même fil, même champ de saisie. Les pièces jointes sont envoyées en `resource_link`.
- Le bouton Arrêter envoie `session/cancel`.
- Si l'agent expose des modes (`session/set_mode`) ou des modèles, un menu dans le pied du champ de
  saisie. Sinon rien.
- Ce qui n'a pas de sens pour un agent externe est masqué : occupation du contexte, cache de prompt,
  vitesse de génération, résumé, retour arrière (sauf si l'agent le permet), orchestrateur.
- Un agent qui demande une connexion (`authenticate`) : message « Connecte-toi d'abord dans le
  terminal » et un bouton qui ouvre le terminal de la session avec la commande de connexion du CLI.

### Dépendance à Node

Les adaptateurs de Claude Code et Codex sont des paquets npm : il faut Node (`npx`). Willy le
détecte et, s'il manque, l'agent reste disponible en mode terminal seulement, avec une explication.

### Tests

- Un faux agent ACP (`mock_acp.rs`, sur le modèle de `mock_llm.rs`) : il répond à `initialize`,
  envoie du texte, un appel d'outil avec diff, un plan, une demande d'autorisation, puis termine.
  Tests : suite d'`AgentEvent` attendue, réponse automatique selon le mode, refus d'une écriture hors
  du dossier, annulation en cours de tour.
- Test `--ignored` contre le vrai `gemini --acp` (natif, sans Node).

**Fini quand :** une session « Gemini (intégré) » sur Willy affiche ses lectures, ses modifications
avec diff et son plan dans le fil ; en mode Manuel, une modification attend Entrée / Échap ; la
session se rouvre après un redémarrage avec son historique.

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

---

## Étape 4 : pistes

- **Les CLI sur le modèle local.** Codex et OpenCode savent viser un serveur compatible OpenAI :
  un préréglage « Codex sur llama.cpp » passerait le serveur de Willy en configuration. Pour Claude
  Code (`ANTHROPIC_BASE_URL`), il faut d'abord vérifier que llama.cpp sert l'API Anthropic avec les
  appels d'outils. Attention : la clé de llama-server devrait alors être passée à l'agent ; à faire
  seulement sur demande explicite dans le préréglage.
- **Étape de plan confiée à un agent externe** : l'orchestrateur (`orchestrator.rs`) pourrait
  exécuter une étape avec un agent ACP au lieu d'un sous-agent local. Utile pour une étape que le
  modèle local rate.

---

## Sécurité

- Un agent externe tourne avec les droits de l'utilisateur, comme ses CLI dans un terminal. Willy
  ne promet pas de le confiner en mode terminal ; l'isolation par worktree protège le dépôt
  principal, pas le reste de la machine.
- En mode intégré, les lectures, écritures et commandes passent par Willy et restent dans le dossier
  de la session. Un agent peut toutefois agir sans passer par le client (outils internes de
  l'adaptateur) : on ne le présente pas comme un bac à sable.
- Aucune clé de Willy dans l'environnement d'un agent, sauf choix explicite (étape 4).

## Risques

- **ACP et ses adaptateurs changent vite** : versions figées, faux agent dans les tests, test réel
  `--ignored`.
- **Windows** : lancer `npx` et des `.cmd` depuis un PTY, chemins avec `\`. La CI Windows le verra,
  mais il faut des tests qui le couvrent.
- **Statut heuristique en mode terminal** : un CLI qui affiche une animation pendant qu'il attend
  restera `working`. Corrigé à l'étape 3 par les signaux des CLI.
- **Coût** : les agents cloud consomment le compte de l'utilisateur ; lancer un lot de 3 agents
  coûte 3 fois plus. À dire dans l'interface du lot.

## Décisions (8 décembre 2026)

1. Une session d'agent externe est **isolée par défaut** quand le projet est un dépôt git.
2. Mode intégré : on commence par **Gemini** (ACP natif, sans Node), puis Claude Code, puis Codex.
3. **Node** est une dépendance optionnelle, seulement pour les adaptateurs ACP de Claude Code et
   Codex. Sans Node, ces agents restent disponibles en mode terminal.
4. **Un seul mode par agent** (terminal ou intégré), pas de bascule dans la session. Pour avoir les
   deux, on déclare deux agents (par exemple « Claude Code » et « Claude Code (intégré) »).
