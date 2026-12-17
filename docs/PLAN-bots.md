# Les bots : plusieurs IA dans une même conversation (plan)

Plan du 17 décembre 2026. **État** : plan et maquette (`docs/maquette-bots.html`) validés par
l'utilisateur, étapes 1 (socle) et 2 (plusieurs bots dans une session) codées et essayées
avec le vrai Claude Code et Qwen4 (`real_bots_work_together`), puis dans une vraie fenêtre. L'app iPhone (`plusieurs-ecrans`) est fusionnée dans cette branche et nomme
les bots. Étape 3 (Codex) codée et essayée avec le vrai Codex 0.177 sur un abonnement ChatGPT Go
(`real_codex_reads_then_writes`). Étape 4 (fournisseurs en ligne)
codée, vérifiée avec les listes publiques de Venice et d'OpenRouter, pas encore avec une vraie clé. Étape 5 (salon)
codée, essayée de bout en bout avec Qwen4 (`real_room`), puis avec les vrais Claude Code et Codex
(`real_bots_use_the_room`) et dans la fenêtre. Étape 6
(superviseur) codée, essayée de bout en bout avec Qwen4 (`real_overseer`), puis dans la fenêtre avec un modèle local, pas
encore avec Claude Code ou Codex dans ce rôle. Cet essai a montré un bot qui copiait son fichier dans le vrai dossier du
projet : une commande qui nomme ce dossier revient maintenant toujours à l'utilisateur. Un autre a montré un
superviseur qui décidait de tout devant une simple idée : il doit maintenant dire ce qui n'est pas décidé, et rien ne
part avant la réponse (`real_overseer_asks`). Écart avec le plan :
sans le clavier, les lectures et recherches web d'un bot sur Claude Code passent par ton accord au lieu d'être refusées.

## L'idée

Aujourd'hui, une session Willy a **un seul moteur** (`sessions.agent` : le modèle local, ou un agent CLI). On peut en changer entre deux tours, pas en avoir plusieurs. Tu veux des **bots** nommés, reliés chacun à une IA, qu'on invite à un, deux ou tous dans une session de code ou dans le salon d'un projet.

**Aucun nom n'est lié à une IA** : n'importe quel bot passe par n'importe quel fournisseur, et
l'utilisateur en crée autant qu'il veut. Le tableau montre un exemple de réglage, pas une règle. Plus
loin dans ce plan, « Léza » ou « Pélikan » veut dire « un bot sur Claude Code » ou « un bot sur Codex ».

| Bot (exemple) | IA | Passe par | Payé par |
|---|---|---|---|
| **Zabrico** | modèle local | boucle de Willy | rien |
| **Léza** | Claude | Claude Code, déjà dans le fil | abonnement |
| **Pélikan** | ChatGPT | Codex | abonnement |
| **Zandoli** | Venice, Refuseless ou autre | boucle de Willy sur un serveur en ligne au format OpenAI | clé, à l'usage |

### Tes décisions (17 décembre 2026)

1. Répondent **ceux que tu cites** avec `@`. Sans `@`, c'est le bot principal. Un bot peut en appeler un autre, avec un plafond.
2. **Un seul bot modifie les fichiers à la fois** : il a le clavier. Les autres lisent et conseillent.
3. **Un salon par projet**. Un bot y propose une session et tu valides. Un bot nommé **superviseur** peut lancer seul.
4. Chaque bot a une **fiche de rôle modifiable**.
5. Ordre : d'abord les bots dans une session, le salon ensuite.
6. Pas de Gemini : un fournisseur en ligne avec une clé à la place (Venice, Refuseless…), seule exception à « jamais l'API ».
7. **Les noms et les IA du premier message étaient des exemples** : un bot peut être derrière n'importe quel fournisseur.
8. **Les quatre bots de l'exemple sont fournis d'office** : Zabrico et Zandoli sur le modèle de l'agent principal, Léza sur Claude Code, Pélikan sur Codex.

### Choix que je propose (à corriger si besoin)

- **Le bot principal est celui qui a le clavier.** Une seule notion au lieu de deux. Dans le salon, personne n'a le clavier.
- **Les bots répondent l'un après l'autre**, dans l'ordre où tu les cites : chacun lit les réponses précédentes. Pas de réponses en parallèle dans cette version. Un bot appelé par un autre passe avant la suite de la file.
- **Plafond : 6 réponses déclenchées par des bots** après ton message, réglable. Ton message remet le compteur à zéro et passe devant la file. Arrêter coupe toute la file.
- **Le bot par défaut se choisit** dans les réglages (Zabrico au départ) : il mène les nouvelles sessions, et les réglages disent si elles sortent de chez toi.
- Willy reste le nom de l'app. L'espace Assistant ne change pas : c'est Willy, sur le modèle de l'agent principal, quelle que soit l'IA des bots.
- **Retirer un bot le met de côté** (`retired`) au lieu de l'effacer : ses réponses gardent son nom, et un bot fourni avec Willy ne revient pas au lancement suivant.

## Étapes

| # | Étape | Taille | Utilisable seule |
|---|---|---|---|
| 0 | Maquette à valider | S | |
| 1 | Socle : bots, membres, auteur des messages | M | oui, sans effet visible à part les noms |
| 2 | Plusieurs bots dans une session (Zabrico et Léza) | L | **premier jalon** |
| 3 | Codex comme IA de bot | M | oui |
| 4 | Fournisseurs en ligne avec une clé | M | oui |
| 5 | Salon et sessions proposées | L | oui |
| 6 | Bot superviseur | M | oui |

### 0. Maquette

Une maquette du fil à trois bots, de la barre des membres, du menu `@`, de la fiche d'un bot et du salon. Chaque bot a un **pictogramme** et une couleur : Zandoli et Zabrico commencent tous deux par Z, des initiales se confondraient. Rien n'est codé avant ta validation. Le plan est copié dans `docs/PLAN-bots.md`.

Branche `bots`, à partir de `plusieurs-ecrans` (pas encore dans `main`, et dont ce plan dépend). Tes modifications non commitées sur cette branche restent à toi : on décide de leur sort avant de partir.

### 1. Socle

- **`bots.rs` (nouveau)** : `Bot { id, name, color, icon, card, engine }`, avec `engine` = `Model(Role)` ou `Cli { agent, model }`. Liste dans `Settings.bots`, préréglages fusionnés comme `agents::presets()` dans `Settings::from_json` (`types.rs`).
- **Table `session_bots`** (`store.rs`) : session, bot, ordre, `conversation` (id chez le CLI), `seen` (dernier message lu). Plus `sessions.lead`. Cela règle la dette notée dans `PLAN-agents-externes.md` : `agent_started` par session au lieu de par agent.
- **Migration** : une session menée par Claude Code devient une session de Léza et garde sa conversation ; une session locale devient une session de Zabrico. `sessions.agent` ne sert plus qu'aux agents en terminal seul (OpenCode, agents ajoutés à la main).
- **Auteur** : champ `bot` sur `Message` et sur `EventEnvelope`. `blocks.ts` (`play`, `authorOf`) lit l'auteur de l'événement, plus celui de la session. Les anciens messages gardent leur auteur grâce au champ `agent`.
- **Bot à modèle** : un tour reçoit des réglages dont `roles.main` est celui du bot. Le reste de la boucle (`RoleName::Main`) ne change pas. Attention à `with_live_servers`, qui doit écrire le contexte détecté chez le bot, pas dans le rôle principal.
- `AppState.acp` : une connexion par session **et par bot**.
- À vérifier au passage : Willy passe `--permission-mode default` à Claude Code, valeur absente de l'aide de la version installée (elle liste `manual`).

### 2. Plusieurs bots dans une session

**Cœur**
- **`rounds.rs` (nouveau)** : cherche les `@Nom` (sans tenir compte des majuscules ni des accents, hors blocs de code, `@tous` compris), tient la file et compte les réponses. `runner::send_now` y passe. Il y a toujours un seul tour à la fois par session (`SessionState.running`). Nouvel événement `Round { queue, used, max }`.
- Seule la **réponse finale** d'un bot peut en appeler un autre, présent dans la session.
- **Ce que chacun voit** (`agents/relay.rs`, à généraliser) : ses propres messages tels quels, ceux des autres signés (« Léza : … ») avec une ligne par outil. Les CLI reçoivent ce qu'ils ont manqué depuis `seen`. Les bots à modèle reçoivent la même vue à la place de `handoff_note`, sans prendre les outils des autres pour les leurs.
- **Fiche et situation** : la fiche va dans les consignes du bot (prompt système, `--append-system-prompt`). Pour un bot à modèle, qui est là et qui a le clavier y vont aussi : joint au message puis retiré, ce texte faisait relire tout le tour précédent à llama.cpp (constaté à l'essai). Pour un CLI, il part avec le message, sans être enregistré.

**Sans clavier, l'écriture est bloquée, pas seulement déconseillée**

| Bot | Blocage |
|---|---|
| À modèle | `tools::read_only_specs()` + `with_extensions(…, true)`, et refus dans `run_tool` si `tools::access` n'est pas `Read` |
| Léza | `--tools` limité à la lecture et au web, `--strict-mcp-config`, toute demande d'accord refusée d'office |
| Pélikan | bac à sable `read-only` de Codex |

**Interface**
- `ComposerFooter.tsx` : le sélecteur de moteur devient la **barre des membres** (inviter, retirer, donner le clavier, ouvrir le terminal de Léza).
- `Composer.tsx` : le menu `@` montre les bots, puis les fichiers.
- `speaker.tsx` : nom, couleur et pictogramme viennent du bot. Indicateur « Léza, puis Pélikan · 2 sur 6 ».
- Réglages → **Bots** : fiche, couleur, IA, modèle, essai. Accueil, barre latérale, ⌘K et « Comparer » (`batch.rs`) parlent de bots.
- **Inviter un bot en ligne dans une conversation commencée demande confirmation**, comme `useEngine.setAgent` : son contenu quitte la machine.
- Modifier ou relancer un message reste interdit si un bot CLI a parlé depuis : il garde sa propre mémoire.

**Fini quand** : « @Léza corrige ce bug » puis Léza appelle `@Zabrico` pour relire, Zabrico répond sans pouvoir écrire, et le fil montre qui a dit quoi, même après redémarrage.

### 3. Codex comme IA de bot

N'importe quel bot pourra le choisir, à côté de Claude Code.

- **`agents/codex.rs` (nouveau)** : `codex app-server` sur stdio (`thread/start`, `thread/resume`, `turn/start`, `turn/interrupt`, éléments au fil de l'eau, demandes d'accord). Le transport JSON-RPC d'`acp.rs` est extrait dans `agents/rpc.rs` et partagé.
- Première action : générer le schéma avec `codex app-server generate-json-schema`. Les noms exacts des demandes d'accord viennent d'un résumé, pas du schéma. La commande est marquée expérimentale : version contrôlée, message clair si elle ne convient pas.
- Modes : Manuel et Auto → `workspace-write` avec demandes, Complet et Yolo → accès complet, sans clavier → `read-only`.

**Fait**, avec ces précisions :
- En Manuel et en Auto, Codex demande tout (`untrusted`) et c'est Willy qui répond : les fichiers gardés et les suppressions se demandent aussi en Auto.
- Sans clavier, il ne demande rien (`never`), et ses serveurs MCP, extensions et crochets sont coupés à l'ouverture de la conversation : changer le clavier de main la rouvre.
- Le modèle réglé dans Codex peut manquer à l'abonnement (`gpt-5.6-sol` sur ChatGPT Go) : Willy prend alors celui que le compte recommande (`model/list`).
- Pas fait : afficher ce qui reste de l'abonnement (`account/rateLimits/read`), et proposer la liste des modèles dans les réglages.

### 4. Fournisseurs en ligne avec une clé

**Fait le 17 décembre 2026**, sauf l'essai d'une conversation avec une vraie clé. Ce qui a été appris :

- Venice et OpenRouter donnent leur liste de modèles à tout le monde : la clé se vérifie ailleurs (`extras::key_check`). Venice répond 402, pas 401, à un message sans clé.
- Chaque fournisseur décrit ses modèles à sa façon (`catalog.rs`). Refuseless ne dit pas lesquels savent appeler des outils : c'est là que sert l'essai.
- Sa doc officielle (docs.refuseless.com) a été lue : il est dans la liste. Celle de Mistral demande une clé pour être vérifiée : il passe par « Autre ».
- Un serveur strict refuse une option qu'il ne connaît pas : Willy la retire, réessaie et s'en souvient (`extras::give_up`).

Le plan d'origine :

- Réglages → Modèles : préréglage **Venice** (`https://api.venice.ai/api/v1`) et serveur libre au format OpenAI. Refuseless n'est ajouté qu'après lecture de sa doc officielle : je n'ai trouvé que des sources tierces.
- La clé va dans le **trousseau** (`secrets.rs`). Les clés de serveurs sont aujourd'hui dans les réglages : on les y déplace toutes.
- Un essai vérifie que le modèle choisi **sait appeler des outils**. Sinon le bot discute sans lire les fichiers, et l'interface le dit.
- Marque « payé à l'usage » et tokens consommés par session. C'est toi qui crées le compte et saisis la clé.

### 5. Salon

- Une session `kind = 'room'` par projet, créée à la première ouverture, en tête du projet dans la barre latérale. Tous les bots y sont en lecture seule.
- **Proposer une session** : outil `propose_session` (titre, demande, clavier, relecteurs). Les bots à modèle l'ont directement. Léza et Pélikan l'ont par le serveur MCP de `supervise/`, sur un port interne, avec un **jeton propre à chaque bot et à chaque salon**, transmis par l'environnement et jamais en argument.
- La carte **Lancer / Modifier / Ignorer** appelle `runner::create_session` (isolée si le projet est sous git), ajoute les membres et envoie la demande. À la fin, un résumé revient dans le salon avec un lien.

### 6. Bot superviseur

- Dans le salon, tu nommes **un** bot superviseur. Il reçoit les outils de `supervise/tools.rs`, limités à ce projet et étendus aux sessions menées par n'importe quel bot (aujourd'hui : le modèle local seulement).
- Il lance et suit seul, et il est réveillé à la fin d'une session. **Garde-fous** : 2 sessions à la fois, 5 lancements par message de ta part (réglables), sessions toujours isolées, jamais les modes Complet et Yolo, jamais de fusion de branche.
- Les commandes shell attendent **ton** accord par défaut. Une case lui permet d'y répondre à ta place.
- « Reprendre la main » existe déjà (`supervise::set_active`) et l'arrête.

**Choix faits en codant** : il ne lit que les sessions lancées depuis ce salon, pas tout le projet (un bot en ligne n'a pas à lire tes autres conversations). Une relance compte comme un lancement. Au-delà des limites, ou sans git, `start_session` devient une simple proposition. Même autorisé à répondre, il te laisse les fusions, les publications et tout ce qui n'est pas une commande.

## Risques

- **Règles d'Anthropic** : te connecter toi-même au vrai Claude Code est permis. Faire passer les abonnements d'autres personnes par une app tierce ne l'est pas. Sans souci pour ton usage, à revoir avant de diffuser Willy avec Léza.
- **Gemini CLI** reste proposé comme agent alors que Google l'a coupé pour les abonnements personnels et interdit l'accès par une app tierce. Je le retire des choix par défaut et je corrige la doc.
- **Consommation** : chaque bot cité relit ce qu'il a manqué. D'où le plafond et la file visible.
- **Petit modèle local** : il peut mal suivre une discussion à plusieurs voix. À essayer tôt avec ton Qwen4, dès l'étape 2.

## Vérification

À chaque étape :
- **Tests Rust** (`cargo test`, clippy) : `@`, file et plafond, vue de chaque bot, migration d'une vraie base copiée, refus d'écriture sans clavier pour chaque type de bot. Avec `mock_llm.rs`, les faux CLI d'`agents/chat/tests.rs`, et un faux `app-server`.
- **Tests d'interface** (`pnpm test`, `pnpm build`) : auteur des blocs en direct et après relecture, menu `@`.
- **À l'œil** : `docs/captures.html` mis à jour avec `api.ts`, dans le navigateur puis WebKit (`scripts/webkit-shot.swift`), en clair et en sombre, fenêtre étroite comprise.
- **En vrai** : quelques messages courts avec Claude Code, Codex et ton llama.cpp, dans un projet d'essai. Ils consomment tes abonnements : je te préviens avant.
- Puis la passe `/engineering:tech-debt` sur le périmètre, une ligne dans `UPCOMING`, et la doc relue avant tout push.
