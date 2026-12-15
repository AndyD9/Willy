# Willy : un agent CLI pilote le modèle local (spec)

Spec du 8 décembre 2026, validée (voir « Décisions » en fin de document).

**État (8 décembre 2026)** : étape 1 faite (serveur MCP, journal, recadrage, refus motivés, réglages,
bandeau « Reprendre la main », marque du CLI dans la barre latérale, tests de bout en bout contre
`mock_llm.rs`). Le superviseur et la reprise en main sont enregistrés avec la session. Reste à
faire : l'essai avec un vrai Claude Code. Étapes 2 à 5 à venir. `PLAN-agents-externes.md`, mis de côté le 8,
est repris le 9 décembre : là, l'utilisateur choisit par conversation entre le modèle local et un CLI
qui travaille lui-même. Les deux plans partagent le lancement des CLI (préréglages, terminal lié à la
session).

**L'idée.** Un agent en ligne de commande, Claude Code, Codex, Gemini CLI, OpenCode ou un autre,
fait faire une tâche par Willy et son modèle local. Il lance la session, regarde ce que fait le
modèle local, le recadre quand il part dans le décor, répond aux demandes d'autorisation, relit le
diff et vérifie le résultat. Le gros du travail (lectures, essais, écritures) est fait en local et
ne coûte rien. Le CLI ne sert qu'à diriger et à contrôler.

**Pas d'API.** On ne passe jamais par l'API d'Anthropic, d'OpenAI ou de Google, et Willy ne demande
aucune clé. Le superviseur est le CLI lui-même, avec le compte auquel l'utilisateur s'est déjà
connecté (abonnement Claude, ChatGPT, Google), comme dans Orca.

L'utilisateur voit tout dans l'app Willy : le CLI d'un côté, la session du modèle local de l'autre.
Il peut intervenir à tout moment.

| # | Étape | Taille | Dépend de |
|---|-------|--------|-----------|
| 1 | Serveur MCP dans Willy : lancer, observer, recadrer, autoriser | L | — |
| 2 | Lancer le superviseur depuis Willy : le CLI dans un terminal, déjà branché sur Willy | M | 1 |
| 3 | Les consignes du superviseur, réglées sur de vraies tâches | S | 1, 2 |
| 4 | Option : supervision automatique par le CLI sans fenêtre (`claude -p`…) | M | 1, 3 |
| 5 | Option : superviseur local, le modèle de Willy consulté aux moments clés | M | 1 |

## Comment le CLI parle à Willy : un serveur MCP

Tous ces CLI savent utiliser des serveurs MCP. Si Willy en expose un, le CLI a des outils « Willy »
sans qu'on ait à analyser sa sortie de terminal ni à connaître son format. Ça marche avec n'importe
quel CLI compatible MCP, y compris ceux qui n'existent pas encore.

`willy run` (`headless.rs`) existe déjà, mais c'est un tir unique : un fichier d'instructions en
entrée, un résumé à la fin, personne ne peut regarder ni corriger en cours de route. Le serveur MCP
comble ce manque.

Le serveur tourne **dans l'app** : les sessions pilotées sont les sessions de l'app, visibles en
direct, avec le même état, les mêmes autorisations, le même arrêt. L'app doit être ouverte.

Deux façons de démarrer, qui utilisent le même serveur :

- **Depuis Willy** (étape 2, le cas normal) : un bouton lance le CLI choisi dans un terminal, déjà
  branché sur Willy et sur la bonne session, avec ses consignes de superviseur.
- **Depuis le CLI** : l'utilisateur, déjà dans Claude Code ou Codex, a ajouté Willy une fois pour
  toutes à ses serveurs MCP et demande « fais faire ça par Willy ».

## Ce qui existe déjà et qu'on réutilise

- Le jeton d'interruption par session (`SessionState.running`) et `cancel_turn`.
- Les demandes d'autorisation : `state.pending` (un `oneshot` par demande), `respond_permission`.
  Une demande ne reçoit qu'une réponse : si l'utilisateur et le superviseur répondent, le premier
  gagne.
- La consigne glissée au modèle avant l'étape suivante (`nudge` dans `agent/step_loop.rs`), déjà
  utilisée par les garde-fous contre les boucles. Le recadrage en cours de tour s'appuie dessus.
- `Ctx.emitter`, injectable : on peut dupliquer les événements vers un journal sans toucher à la
  boucle.
- `worktree::changes` et `worktree::diff`, `rewind_session`, `set_session_mode`, `skip_step`.
- Le terminal intégré (`terminal.rs`, xterm.js), testé sous macOS et Windows.
- Le client MCP de Willy (`mcp/client.rs`, JSON-RPC écrit à la main) et ses tests avec un serveur
  HTTP local : on connaît le format des deux côtés.

---

## Étape 1 : serveur MCP dans Willy

### Activation et jetons

- Le serveur démarre avec l'app dès qu'un superviseur est utilisé, et n'écoute que sur
  `127.0.0.1` (port par défaut `47321`, modifiable).
- **Jeton par session** : quand Willy lance lui-même un superviseur (étape 2), il crée un jeton
  valable pour cette session seulement. Le CLI ne peut ni voir ni toucher les autres sessions.
- **Jeton global** : pour démarrer depuis le CLI. Réglages → **Pilotage** :
  interrupteur (désactivé par défaut), jeton tiré au hasard et gardé dans `kv`, régénérable, et la
  commande à copier pour chaque CLI détecté, par exemple :

  ```bash
  claude mcp add --transport http willy http://127.0.0.1:47321/mcp --header "Authorization: Bearer <jeton>"
  ```

- Requête refusée sans jeton valide, ou avec un en-tête `Origin` qui n'est pas local (protection
  contre le DNS rebinding, recommandée par la spec MCP).

### Transport

MCP « Streamable HTTP », réponses JSON simples (pas de flux SSE) : chaque appel d'outil est une
requête POST et sa réponse. Serveur HTTP : `axum` (construit sur tokio et hyper, déjà présents via
reqwest). Le JSON-RPC (`initialize`, `tools/list`, `tools/call`) est écrit à la main, comme le
client.

Nouveau module `src-tauri/src/supervise/` :

- `server.rs` : HTTP, jetons, `Origin`, JSON-RPC ;
- `bridge.rs` : `willy mcp`, le même serveur en stdio pour les apps qui lancent leurs serveurs
  (Claude Desktop, l'app ChatGPT, VS Code…). Elle relit port et jeton dans les réglages à chaque
  requête : la config de ces apps ne contient aucun secret. Les réglages donnent l'entrée de chacune ;
- `tools.rs` : les outils ci-dessous ;
- `journal.rs` : le journal d'événements par session.

### Journal d'événements

Pour que le superviseur puisse « regarder », chaque session garde en mémoire un journal numéroté
des événements (`AgentEvent`), alimenté en dupliquant l'émetteur dans `start_run`. Taille bornée
(environ 2 000 événements par session), oublié avec la session.

Ce que lit le superviseur est **condensé**, pour qu'il consomme peu de son quota :

| Événement | Ce que voit le superviseur |
|-----------|----------------------------|
| `TextDelta` successifs | un seul message, le texte complet de l'étape |
| `ReasoningDelta` | rien par défaut (option `reasoning: true`) |
| `ToolCall` | nom et arguments, coupés à ~300 caractères (une écriture : chemin et taille) |
| `ToolResult` | début du résultat (~400 caractères), `is_error` |
| écriture de fichier | le diff de l'écriture, coupé à ~80 lignes |
| `PermissionRequest` | id, outil, titre, détail (le diff pour une modification) |
| `Plan` | la liste des étapes et leur statut |
| `Notice`, `Error` | tels quels (boucle détectée, résumé du contexte, erreur serveur) |
| `TurnEnd` | fin du tour, avec la dernière réponse du modèle |
| `PromptProgress`, `Stats`, `Usage` | rien (option `stats: true` pour un résumé) |

### Outils exposés

Noms en anglais (les descriptions sont lues par le modèle qui pilote). Avec un jeton de session,
l'argument `session` est implicite et les outils de création ou de liste sont limités à elle.

| Outil | Rôle |
|-------|------|
| `willy_projects` | projets connus (id, nom, dossier) |
| `willy_sessions` | sessions d'un projet, avec statut (`idle`, `running`, `waiting_permission`) |
| `willy_start` | crée une session (isolée par défaut si dépôt git) et lance le premier tour. Arguments : projet, consigne, `isolated`, `mode` |
| `willy_wait` | attend du nouveau et renvoie les événements condensés depuis `since`, avec le numéro suivant. Rend la main dès qu'une demande d'autorisation arrive, que le tour se termine, ou au bout de `timeout` (max 50 s) |
| `willy_send` | envoie un message. Session au repos : nouveau tour. Tour en cours : **recadrage**, glissé au modèle avant sa prochaine étape |
| `willy_permission` | répond à une demande : `allow`, `always` ou `deny`, avec une raison facultative transmise au modèle local |
| `willy_cancel` | arrête le tour en cours |
| `willy_rewind` | retire le dernier message de l'utilisateur et la suite, pour reformuler (les fichiers modifiés ne sont pas restaurés, comme dans l'app) |
| `willy_changes` | fichiers modifiés et diff de la session (par rapport à son point de départ) |
| `willy_read` | relit le fil complet, par morceaux, pour reprendre une session en cours |
| `willy_set_mode` | change le mode d'autorisation (`manual`, `auto`, `full` ; pas `yolo`) |
| `willy_skip_step` | passe une étape du plan exécuté par l'orchestrateur |

Pas d'outil pour fusionner ni pour supprimer une session : ces décisions restent à l'utilisateur,
dans l'app.

### Recadrage en cours de tour

- Nouveau dans `SessionState` : une file `steer: Vec<String>`.
- `willy_send` pendant un tour ajoute le message à la file et rend la main tout de suite.
- En haut de chaque étape de `agent_loop` (agent principal seulement), la file est vidée : chaque
  message est **ajouté à l'historique** comme message utilisateur et enregistré (contrairement à
  `nudge`, qui ne vaut que pour une étape). Le modèle le voit à l'appel suivant, qu'il soit en train
  de lire, d'écrire ou de tester.
- Un sous-agent ou une étape d'orchestrateur en cours reçoit le recadrage à la fin de son travail,
  par l'agent principal. Si c'est urgent, le superviseur arrête le tour (`willy_cancel`) et relance.
- Si le tour se termine avant que la file soit vidée, les messages restants lancent un nouveau tour.

### Autorisations par le superviseur

- Réglage par session, et par défaut dans les réglages : les demandes vont à **moi**, au
  **superviseur**, ou **aux deux** (par défaut quand une session est supervisée : aux deux, le
  premier qui répond gagne).
- `willy_wait` rend la main dès qu'une demande arrive : le superviseur voit le diff ou la commande
  et répond.
- Un refus avec raison arrive au modèle local dans le résultat de l'outil : « Refusé par le
  superviseur : n'ajoute pas de dépendance, utilise ce qui existe dans `llm/stream.rs` ». C'est un
  levier de recadrage précis, au moment exact où le modèle se trompe. `respond_permission` reçoit
  pour cela une raison facultative.

### Ce que voit l'utilisateur dans l'app

- Les messages du superviseur s'affichent comme un bloc à part dans le fil, marqué **Superviseur**
  avec le nom du CLI (stockés comme messages utilisateur avec le préfixe `[Superviseur]`, que
  `blocks.ts` reconnaît).
- Une réponse du superviseur à une demande d'autorisation est affichée : « Autorisé par Claude
  Code », « Refusé par Codex : <raison> ».
- Dans la barre latérale, une session supervisée porte la marque du CLI. L'utilisateur peut écrire
  dans la même session : ses messages et ceux du superviseur se suivent dans le fil.
- Bouton **Reprendre la main** : coupe la supervision de cette session (les appels du superviseur
  sur elle sont refusés avec un message clair, son jeton de session est révoqué).

### Le modèle local

Le prompt système (`agent/context.rs`) gagne une phrase quand la session est supervisée : des
messages marqués `[Superviseur]` peuvent arriver pendant le travail ; ils corrigent la direction et
passent avant le plan en cours, mais pas avant une consigne de l'utilisateur.

### Tests

- `journal.rs` : condensation (textes regroupés, résultats coupés, diff d'écriture).
- Bout en bout contre `mock_llm.rs`, avec un vrai client HTTP :
  `initialize` → `tools/list` → `willy_start` → `willy_wait` jusqu'à une demande d'autorisation →
  `willy_permission deny` avec raison (le faux modèle doit la recevoir) → `willy_send` en cours de
  tour (le message doit être dans l'appel suivant au modèle) → `willy_wait` jusqu'à la fin.
- Refus : sans jeton, mauvais jeton, jeton d'une autre session, `Origin` externe, session reprise
  en main.
- Sous Windows dans la CI, comme le reste.

**Fini quand :** depuis Claude Code, avec Willy ajouté par la commande des réglages, on demande « fais
corriger tel bug par Willy et vérifie » ; Claude lance la session, voit le modèle local lire et
écrire, refuse une modification avec une raison, recadre une fois en cours de tour, relit le diff et
lance les tests ; l'utilisateur a suivi tout ça dans l'app.

---

## Étape 2 : lancer le superviseur depuis Willy

Le côté « Orca » : Willy lance le CLI lui-même, dans un terminal, déjà branché sur Willy.

### Les CLI connus

Réglages → **Superviseurs** : la liste des CLI, avec des préréglages qui n'apparaissent que si le
programme est trouvé dans le PATH (sous Windows, chercher aussi `.cmd` et `.exe`, l'installation npm
crée des `.cmd`). On peut en ajouter un à la main (programme, arguments).

Pour chaque préréglage, Willy sait comment lui passer, **pour ce lancement seulement**, sans toucher
à sa configuration globale :

| CLI | Serveur MCP de Willy | Consignes de superviseur | Empêcher d'écrire lui-même |
|-----|----------------------|--------------------------|----------------------------|
| Claude Code | `--mcp-config <fichier>` | `--append-system-prompt` | `--disallowedTools Edit,Write,NotebookEdit` |
| Codex | `-c mcp_servers.willy.…` (à vérifier : prise en charge du transport HTTP) | dans le premier message | à vérifier |
| Gemini CLI | à vérifier (sinon `gemini mcp add` une fois, commande affichée) | dans le premier message | à vérifier |
| OpenCode | à vérifier | dans le premier message | à vérifier |

Chaque ligne « à vérifier » est testée sur la version installée avant d'être activée. Quand un CLI
ne permet pas de lui passer le serveur pour un seul lancement, Willy affiche la commande pour
l'ajouter une fois pour toutes, avec le jeton global.

La connexion au service reste celle du CLI : Willy ne lit, ne stocke et ne transmet aucun
identifiant de ces services. Les clés des serveurs de modèles de Willy (llama.cpp) ne sont jamais
passées dans l'environnement du CLI.

### Lancement

- Sur une session, ou depuis **Nouvelle session** : « Superviser avec Claude Code » (ou un autre CLI
  détecté). Le champ de saisie sert alors à écrire la tâche pour le superviseur.
- Willy crée la session (isolée par défaut si dépôt git), son jeton de session, le fichier de
  configuration MCP temporaire, puis lance le CLI dans un terminal, **dans le dossier de la
  session** : le superviseur peut lire le code, lancer les tests et relire le diff lui-même.
- Sous macOS et Linux, le CLI est lancé via le shell de connexion (`$SHELL -lc …`) pour retrouver le
  PATH de l'utilisateur (nvm, Homebrew) : une app lancée du Dock n'a pas le PATH du terminal.
- Le premier message contient la tâche et, pour les CLI qui n'ont pas d'option de consignes, les
  consignes de superviseur (étape 3).
- `Terminals::open` prend la commande à lancer (`None` = le shell, comme aujourd'hui). Le terminal du
  superviseur est **lié à la session** : il continue quand on change de session, il est fermé par
  `delete_session` et par « Reprendre la main ». Un tampon des derniers ~200 Ko de sortie est rejoué
  quand on revient sur la session.

### Interface

- **Vue de la session supervisée** : le fil de Willy et le terminal du superviseur côte à côte (sur
  un écran étroit, l'un au-dessus de l'autre).
- **Barre latérale** : la marque du CLI et l'état du superviseur, déduit de sa sortie : il travaille
  (sortie dans les 3 dernières secondes), il attend ta réponse (silence ou caractère BEL après de la
  sortie), il s'est arrêté.
- **Après un redémarrage de l'app** : le CLI a disparu. Bouton « Relancer le superviseur », qui
  reprend sa dernière conversation si le CLI le permet (`claude --continue`, `codex resume --last`,
  `gemini --resume`, à vérifier).

### Tests

- `terminal.rs` : lancer un programme donné au lieu du shell, macOS et Windows.
- Préréglages : détection dans un PATH de test contenant des faux `claude` et `codex.cmd` ; arguments
  produits pour chaque CLI ; fichier MCP temporaire supprimé à la fermeture.
- Un faux superviseur (script) qui appelle le serveur MCP avec le jeton de session reçu, et se fait
  refuser sur une autre session.

**Fini quand :** depuis l'app, « Superviser avec Claude Code » sur Willy lance Claude Code à côté de
la session ; il fait travailler le modèle local, le recadre et vérifie ; aucune clé d'API n'est
configurée nulle part.

---

## Étape 3 : les consignes du superviseur

Un seul texte, dans le dépôt (`src-tauri/assets/superviseur.md`), passé au CLI au lancement. Il est
aussi publié comme skill Claude Code (`.claude/skills/piloter-willy/`) pour le démarrage depuis le
CLI. Ce qu'il dit :

- découper : des consignes courtes et précises, une à la fois, avec les fichiers à regarder et le
  critère de fin (le modèle local réussit bien une tâche courte, mal une longue) ;
- attendre avec `willy_wait` plutôt que relire tout le fil ;
- recadrer tôt : boucle, fichier hors sujet, refonte non demandée, test supprimé pour passer ;
- refuser avec une raison utile plutôt qu'un simple non ;
- ne pas écrire le code soi-même : faire faire, puis vérifier ;
- vérifier à la fin (diff, tests) avant de dire que c'est fait, et laisser la fusion à
  l'utilisateur.

Réglage sur de vraies tâches : longueur des extraits, ce qui manque au superviseur pour juger,
nombre d'appels `willy_wait` par tâche, quota consommé comparé à la même tâche faite par le CLI seul.

**Fini quand :** sur trois tâches réelles de Willy (un bug, une petite feature, un renommage),
Claude Code et un deuxième CLI pilotent sans aide et consomment nettement moins que s'ils faisaient
le travail eux-mêmes.

---

## Étape 4 (option) : supervision automatique, toujours par le CLI

Willy consulte le superviseur aux moments clés sans qu'il tourne en continu, en lançant le CLI
**sans fenêtre** : `claude -p`, `codex exec`, `gemini -p`. Toujours avec le compte du CLI, jamais
avec une clé d'API.

- Moments, chacun activable :
  - après l'écriture du plan (le plan tient-il debout ?) ;
  - quand les garde-fous se déclenchent (boucle, étapes sans progrès, `loopguard.rs`) ;
  - avant la réponse finale (le diff répond-il à la demande ?).
- Le CLI reçoit un résumé condensé (même format que le journal) et répond « continuer » ou par un
  recadrage, injecté comme un message `[Superviseur]`.
- Chaque consultation compte dans le quota de l'abonnement : un compteur par session, et un plafond
  réglable.

À décider après l'étape 3, selon ce que coûte et apporte la supervision continue.

---

## Étape 5 (option) : superviseur local, le modèle de Willy à la place du CLI

Ajoutée le 9 décembre 2026. Faire tenir à Qwen4 (ou à un autre modèle local) le rôle de superviseur,
sans abonnement ni quota.

### Ce qu'on reprend de Claude, et ce qu'on ne reprend pas

Claude superviseur apporte trois choses :

- **un harnais** : Claude Code fait la boucle, parle MCP, relit le code et lance les tests ;
- **un regard neuf** : son contexte est séparé de celui du modèle qui travaille ;
- **le jugement** d'un gros modèle.

Les deux premiers se reprennent. Le troisième non : Qwen4 35B-A3B n'a que 3B paramètres actifs. On ne
copie donc pas la *forme* de la supervision par Claude (une boucle longue de `willy_wait`, où le
contexte se remplit d'événements et où chaque décision est libre) : c'est exactement ce que réussit
mal un petit modèle. On copie la *fonction* : des consultations courtes, sans état, à réponse imposée.
**C'est Willy qui tient la boucle, pas le modèle.**

### Consultations aux moments clés

Mêmes moments que l'étape 4, chacun activable. Si l'étape 4 est faite d'abord, ses points d'appel
servent aux deux ; sinon c'est celle-ci qui les crée.

| Moment | Ce que reçoit le superviseur | Ce qu'il peut répondre |
|--------|------------------------------|------------------------|
| plan écrit | la demande, le plan | continuer, recadrer |
| garde-fou déclenché (`loopguard.rs`) | la demande, les ~30 derniers événements condensés, l'avis du garde-fou | continuer, recadrer |
| demande d'autorisation (commande shell) | la demande, la commande, le dossier | refuser avec raison, ou laisser passer à l'utilisateur |
| avant la réponse finale | la demande, le diff, le résultat des vérifications (ci-dessous) | continuer, recadrer |

Le superviseur local **ne peut pas autoriser** : son « continuer » sur une demande d'autorisation ne
répond pas, la demande reste à l'utilisateur (et au CLI s'il y en a un). Un modèle à 3B paramètres
actifs ne doit pas pouvoir lancer une commande shell à la place de quelqu'un ; un refus à tort, lui,
ne coûte qu'un essai au modèle qui travaille.

- Un seul appel par consultation, au rôle `Supervisor` (nouveau `RoleName`, facultatif comme
  `Title` : vide = désactivé ; on peut y mettre un autre modèle que celui de la session).
- Prompt de relecteur court et fixe, sans l'historique du modèle qui travaille : le regard neuf
  vient de là. Température basse.
- Sortie imposée par un schéma JSON (`response_format` / `json_schema` de llama.cpp, à ajouter au
  client `llm/openai.rs` ; pour Ollama, `format`) :
  `{"verdict": "continue" | "steer" | "deny", "message": "…"}`. Une réponse illisible vaut
  « continuer » et s'affiche comme un avertissement : le superviseur local ne doit jamais bloquer
  une session.
- La réponse passe par les chemins de l'étape 1 : un recadrage par la file `steer`
  (`runner::supervisor_message`), un refus par la raison transmise avec la réponse à la demande. Les
  messages s'affichent « Superviseur · Qwen4 (local) ».
- Avec `--parallel 2` sur llama.cpp, la consultation prend le second slot et n'évince pas le cache
  du modèle qui travaille. Avec un seul slot, elle passe quand même, au prix d'un recalcul du
  prompt de la session à l'étape suivante : à mesurer.
- Compteur de consultations par session et plafond réglable, comme à l'étape 4 : ici ce n'est pas le
  quota qui compte mais le temps de calcul.

### Compenser le jugement par des vérifications

Un petit modèle juge bien « les tests échouent et le diff touche un fichier hors sujet », mal « cette
conception est-elle bonne ». Avant la consultation finale, Willy lance donc lui-même les commandes de
vérification du projet (réglage par projet : compilation, tests ; vide = aucune) et joint leur sortie,
coupée, à ce que reçoit le superviseur. Le superviseur n'a pas d'outils : il ne lit que ce qu'on lui
donne.

### Ce qui reste à Claude

Les deux se combinent : le superviseur local aux moments clés, fréquents et gratuits, et un CLI
(étapes 1 à 4) pour la vérification finale, rare. Une session peut avoir les deux : pour une demande
d'autorisation, le refus du modèle local arrive en général le premier et l'emporte (décision 1) ;
le CLI le voit dans `willy_wait` et peut relancer par un recadrage s'il n'est pas d'accord.

### Essai rapide sans code

Avant de coder, mesurer ce que vaut Qwen4 en superviseur « à la Claude » : un CLI ouvert compatible
MCP (OpenCode, par exemple) configuré sur llama-server et branché sur le serveur MCP de Willy,
avec les consignes de l'étape 3. On s'attend à un résultat médiocre (boucle longue), mais l'essai dit
ce qui manque et sert de point de comparaison. Ne pas brancher Willy sur son propre serveur MCP tant
que les jetons par session (étape 2) n'existent pas : une session pourrait se superviser elle-même.

### Tests

- Contre `mock_llm.rs` : à chaque moment, le faux superviseur répond `continue`, `steer` ou `deny` ;
  le recadrage arrive dans l'appel suivant, la raison du refus dans le résultat de l'outil.
- Réponse illisible ou délai dépassé : la session continue, avertissement affiché.
- Plafond atteint : plus de consultation, avertissement affiché une fois.

**Fini quand :** sur les trois tâches réelles de l'étape 3, le superviseur local relève au moins une
vraie erreur (boucle, fichier hors sujet, test cassé) sans recadrage injustifié qui fasse dérailler
la session, et le temps total ne dépasse pas de plus d'un tiers celui de la même tâche sans lui.

---

## Sécurité

- Le serveur n'écoute que sur `127.0.0.1`, exige un jeton et refuse les `Origin` externes. Le jeton
  global est désactivé par défaut ; les jetons de session ne valent que pour leur session et sont
  révoqués quand elle est reprise en main ou supprimée.
- Qui a un jeton peut faire, dans les sessions concernées, tout ce qu'un utilisateur de Willy peut y
  faire, y compris autoriser des commandes shell. Les jetons ne sont jamais écrits dans les journaux.
- Le superviseur ne peut pas passer une session en `yolo`, ni fusionner, ni supprimer.
- Le CLI tourne avec les droits de l'utilisateur, comme dans un terminal : Willy ne le confine pas.
  Lui interdire d'écrire (quand le CLI le permet) évite surtout qu'il fasse le travail à la place du
  modèle local.
- Aucune clé, ni de Willy ni d'un service, n'est transmise au CLI.

## Risques

- **Travail en cours sur les mêmes fichiers** : au 8 décembre 2026, `agent/mod.rs`,
  `agent/step_loop.rs`, `agent/dispatch.rs`, `orchestrator.rs` et `state.rs` sont modifiés et non
  commités. L'étape 1 touche ces fichiers (file de recadrage, raison d'un refus) : la commencer une
  fois ce travail commité.
- **Différences entre CLI** : options de lancement, transport MCP HTTP, reprise. D'où les lignes « à
  vérifier » et le repli sur la commande à copier.
- **Délai des outils MCP** : un `willy_wait` trop long peut dépasser le délai d'un client. D'où la
  limite de 50 s et le numéro `since` pour reprendre sans rien perdre.
- **Recadrage mal placé** : un message glissé au milieu d'une suite d'appels d'outils peut dérouter
  le modèle local. À observer avec Qwen4 ; si besoin, ne le glisser qu'après un résultat d'outil.
- **Quota de l'abonnement** : relire trop souvent ou trop en détail annule l'intérêt. C'est le but de
  la condensation et de l'étape 3.
- **Windows** : lancer `npx` et des `.cmd` depuis un terminal, chemins avec `\`. La CI Windows le
  verra.
- **Superviseur local trop zélé** (étape 5) : un petit modèle qui recadre à tort fait plus de dégâts
  qu'il n'en évite, et il partage les angles morts du modèle qu'il relit. D'où la sortie imposée, le
  prompt sans l'historique, les vérifications jointes et le critère « sans recadrage injustifié ».

## Décisions (8 décembre 2026)

1. Les demandes d'autorisation d'une session supervisée vont **à l'utilisateur et au superviseur** ;
   la première réponse l'emporte.
2. Une session supervisée est **isolée par défaut** quand le projet est un dépôt git.
3. Mode par défaut d'une session supervisée : **`auto`**. Les modifications passent, les commandes
   shell sont soumises au superviseur (et à l'utilisateur).
4. Premier CLI pris en charge de bout en bout : **Claude Code**. Le deuxième (Codex ou Gemini CLI)
   sera choisi à l'étape 3, selon ce que les vérifications de l'étape 2 auront montré.
