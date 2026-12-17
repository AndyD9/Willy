# Les bots : plusieurs IA dans une même conversation (plan)

Plan du 17 décembre 2026. **État** : plan et maquette (`docs/maquette-bots.html`) validés par
l'utilisateur, étape 1 (socle) codée, étape 2 à faire.

## L'idée

Aujourd'hui, une session Willy a **un seul moteur** (`sessions.agent` : le modèle local, ou un agent CLI). On peut en changer entre deux tours, pas en avoir plusieurs. Tu veux des **bots** nommés, reliés chacun à une IA, qu'on invite à un, deux ou tous dans une session de code ou dans le salon d'un projet.

| Bot | IA | Passe par | Payé par |
|---|---|---|---|
| **Zabrico** | modèle local | boucle de Willy | rien |
| **Léza** | Claude | Claude Code, déjà dans le fil | abonnement |
| **Pélikan** | ChatGPT | Codex, à brancher (0.177.4 marche et il est connecté) | abonnement |
| **Zandoli** | Venice, Refuseless ou autre | boucle de Willy sur un serveur en ligne au format OpenAI | clé, à l'usage |

### Tes décisions (17 décembre 2026)

1. Répondent **ceux que tu cites** avec `@`. Sans `@`, c'est le bot principal. Un bot peut en appeler un autre, avec un plafond.
2. **Un seul bot modifie les fichiers à la fois** : il a le clavier. Les autres lisent et conseillent.
3. **Un salon par projet**. Un bot y propose une session et tu valides. Un bot nommé **superviseur** peut lancer seul.
4. Chaque bot a une **fiche de rôle modifiable**.
5. Ordre : d'abord les bots dans une session, le salon ensuite.
6. Zandoli ne passe pas par Gemini : c'est la seule exception à « jamais l'API ».

### Choix que je propose (à corriger si besoin)

- **Le bot principal est celui qui a le clavier.** Une seule notion au lieu de deux. Dans le salon, personne n'a le clavier.
- **Les bots répondent l'un après l'autre**, dans l'ordre où tu les cites : chacun lit les réponses précédentes. Pas de réponses en parallèle dans cette version. Un bot appelé par un autre passe avant la suite de la file.
- **Plafond : 6 réponses déclenchées par des bots** après ton message, réglable. Ton message remet le compteur à zéro et passe devant la file. Arrêter coupe toute la file.
- **Zabrico est le bot par défaut** : une nouvelle session reste locale tant que tu n'invites personne.
- Willy reste le nom de l'app. L'espace Assistant ne change pas.

## Étapes

| # | Étape | Taille | Utilisable seule |
|---|---|---|---|
| 0 | Maquette à valider | S | |
| 1 | Socle : bots, membres, auteur des messages | M | oui, sans effet visible à part les noms |
| 2 | Plusieurs bots dans une session (Zabrico et Léza) | L | **premier jalon** |
| 3 | Pélikan | M | oui |
| 4 | Zandoli | M | oui |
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
- **Fiche et situation** : la fiche va dans les consignes du bot (prompt système, `--append-system-prompt`). Qui est là, qui a le clavier et le nombre de réponses restantes partent avec le message, sans être enregistrés, comme `AUTONOMOUS_NOTE` : le cache de llama.cpp est préservé.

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

### 3. Pélikan

- **`agents/codex.rs` (nouveau)** : `codex app-server` sur stdio (`thread/start`, `thread/resume`, `turn/start`, `turn/interrupt`, éléments au fil de l'eau, demandes d'accord). Le transport JSON-RPC d'`acp.rs` est extrait dans `agents/rpc.rs` et partagé.
- Première action : générer le schéma avec `codex app-server generate-json-schema`. Les noms exacts des demandes d'accord viennent d'un résumé, pas du schéma. La commande est marquée expérimentale : version contrôlée, message clair si elle ne convient pas.
- Modes : Manuel et Auto → `workspace-write` avec demandes, Complet et Yolo → accès complet, sans clavier → `read-only`.

### 4. Zandoli

- Réglages → Serveurs : préréglage **Venice** (`https://api.venice.ai/api/v1`) et serveur libre au format OpenAI. Refuseless n'est ajouté qu'après lecture de sa doc officielle : je n'ai trouvé que des sources tierces.
- La clé va dans le **trousseau** (`secrets.rs`). Les clés de serveurs sont aujourd'hui dans les réglages : on les y déplace toutes.
- Un essai vérifie que le modèle choisi **sait appeler des outils**. Sinon Zandoli discute sans lire les fichiers, et l'interface le dit.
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
