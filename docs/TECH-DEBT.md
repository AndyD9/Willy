# Dette technique de Willy

Audit du 7 décembre 2026, après le découpage de `agent.rs`, `tools.rs`, `mcp.rs` et `App.tsx`.

**Score** = (Impact + Risque) × (6 − Effort), chaque note de 1 à 5. Plus le score est haut, plus
ça vaut le coup de le traiter tôt. Effort : 1 ≈ une heure, 2 ≈ une demi-journée, 3 ≈ une journée,
4 ≈ plusieurs jours.

## Où on en est

- **Étape 0 faite** (7 décembre 2026) : 1, 2, 12, 13. Release corrigée et `latest.json` de la
  0.2.2 réparé ; CI sur chaque push et PR (`.github/workflows/ci.yml`) ; clippy sans avertissement
  (vérifié par la CI) ; `npm version` aligne `Cargo.toml` et exige une entrée dans `changelog.ts` ;
  ancien plan archivé dans `docs/archive/`.
- **Étape 1 faite** (7 décembre 2026) : 4, 3, 5, 6. Un seul `in_turn` pour début et fin de tour ;
  état par session regroupé dans `SessionState`, oublié quand la session est supprimée (et un
  tour ne peut plus remplacer le jeton d'un tour en cours) ; tests de l'interface avec vitest
  (`pnpm test`, dans la CI) ; deux tests d'intégration de `willy run` contre `mock_llm.rs`, qui
  ont trouvé un défaut corrigé : une écriture refusée apparaissait dans `files_changed`.
- **Étapes 2 et 3 faites** (7 décembre 2026), sauf 14 :
  - 6 : la CI tourne aussi sous Windows. Elle a trouvé des défauts invisibles sur macOS : la
    branche ne compilait plus sous Windows (bloc `extern` non `unsafe` en Rust 2024) ; les
    chemins de la recherche documentaire s'affichaient avec des `\` ; l'onglet de terminal ne
    se fermait jamais après `exit` (la sortie d'un ConPTY ne se ferme qu'avec lui) ; un fichier
    cité avec des `\` s'ouvrait dans l'Explorateur au lieu de montrer son diff.
  - 7 : `llm/` (`stream.rs` commun : flux, garde-fous, coupe, mesures ; `openai.rs` et
    `ollama.rs` ne gardent que leur format). Le client Ollama est désormais testé contre
    `mock_llm.rs`.
  - 8 : revue des `unwrap`/`expect` hors tests. Ceux qui restent reposent sur un invariant
    (regex constantes, flux d'un processus en `piped`, entrée insérée sous le même verrou) ; les
    chemins de worktree non UTF-8 deviennent une erreur. Les `lock().unwrap()` ne peuvent pas
    échouer avec `panic = "abort"`. Les découpes de texte respectent les caractères.
  - 9 : `App.tsx`, remonté à 1 239 lignes, redécoupé le 16 décembre 2026 (465 lignes, sans logique à
    lui : `useNavigation`, `usePanels`, `useSending`, `useEngine`…, et `components/session/`). Avant :
    825 → 481 lignes, logique dans `src/hooks/` (`useSessions`,
    `useAgentEvents`, `useServer`…), comparée avant/après sur une page de test qui simule Tauri.
  - 10 : `lib.rs` → `commands/` (535 → 109 lignes), `index/`, `llm/`, `components/transcript/`,
    `components/settings/`. Plus aucun fichier au-dessus de 500 lignes.
  - 11 : `chrono` retiré (`clock.rs` : `std` pour les horodatages, `time` pour la date locale du
    prompt ; formats vérifiés identiques). Il reste listé dans `Cargo.lock` comme dépendance
    optionnelle non compilée de `serde_with` (via Tauri). TypeScript 7.
- **8 décembre 2026, relais à l'orchestrateur** : un plan écrit pendant la vérification d'un plan
  déjà exécuté n'était jamais lancé (le tour s'arrêtait sans rien dire). Il l'est maintenant, deux
  fois au plus par tour. Le relais passe par la valeur de retour de la boucle d'agent (`LoopEnd`)
  et par un paramètre (`PlanPolicy`) : `handoff` et `plan_requested` ne sont plus dans
  `SessionState`.
- **17 et 22 décembre 2026, passes sur tout le code** : voir plus bas.
- **Reste 14 (signature)** : c'est une décision et un coût, pas du code. Il faut un compte Apple
  Developer (99 $/an) pour signer et notariser sous macOS, et un certificat de signature de code
  pour Windows (par exemple Azure Trusted Signing, quelques euros par mois, ou un certificat OV).
  Une fois les identifiants dans les secrets GitHub, `release.yml` n'a besoin que des variables
  d'environnement de `tauri-action`.

## Liste classée

| # | Élément | Type | I | R | E | Score |
|---|---------|------|---|---|---|-------|
| 1 | `latest.json` écrasé par la course entre les deux builds ; double déclenchement possible | Infra | 3 | 5 | 1 | **40** |
| 2 | Aucune CI de tests : ni `cargo test`, ni clippy, ni `tsc` sur les push et PR | Infra / tests | 3 | 4 | 1 | **35** |
| 15 | Les serveurs MCP d'un projet (`.mcp.json`) se lancent au premier message, sans demander (17 décembre 2026) | Sécurité | 2 | 4 | 2 | **24** |
| 3 | État par session éparpillé dans 10 tables de `AppState`, jamais nettoyé | Architecture | 2 | 3 | 2 | **20** |
| 4 | Début et fin de tour recopiés 4 fois (`run_turn`, `run_plan`, `run_compact`, `run_script`) | Code | 2 | 2 | 1 | **20** |
| 5 | Pas de tests côté interface (`blocks.ts` est pourtant pur et facile à tester) | Tests | 2 | 3 | 2 | **20** |
| 6 | `willy run` : pas de test d'intégration, jamais essayé sur Windows | Tests | 2 | 3 | 2 | **20** |
| 7 | `llm.rs` : deux clients en streaming (OpenAI, Ollama) aux garde-fous dupliqués | Code | 3 | 3 | 3 | **18** |
| 8 | 105 `lock().unwrap()` avec `panic = "abort"` en release : une panique ferme l'app | Code | 1 | 3 | 2 | **16** |
| 9 | `App.tsx` (825 l.) garde toute la logique des sessions et des événements | Architecture | 3 | 2 | 3 | **15** |
| 10 | Fichiers encore lourds : `index.rs` 716, `llm.rs` 635, `Transcript.tsx` 619, `lib.rs` 527, `SettingsDialog.tsx` 522 | Code | 2 | 1 | 2 | **12** |
| 11 | Dépendances : `chrono` signalé non maintenu (RUSTSEC-2026-0543), 4 dépendances indirectes aussi ; TypeScript 7 disponible | Dépendances | 1 | 2 | 2 | **12** |
| 12 | 20 avertissements clippy (16 corrigeables automatiquement) | Code | 1 | 1 | 1 | **10** |
| 13 | Docs et versions qui dérivent : `docs/PLAN.md` daté (archivé), `changelog.ts` tenu à la main, `Cargo.toml` en 0.1.0 | Documentation | 1 | 1 | 1 | **10** |
| 14 | Builds ni signés (Windows) ni notarisés (macOS) : alertes SmartScreen et Gatekeeper | Infra | 2 | 3 | 4 | **10** |

## Passe du 17 décembre 2026, sur tout le code

Cœur en Rust, interface, téléphone, CI et dépendances, relus en entier. Tout ce qui suit est corrigé.

| Élément | Type | I | R | E | Score |
|---------|------|---|---|---|-------|
| CI Windows rouge : les tests qui lisent les sources échouent sur des fins de ligne CRLF (`.gitattributes`) | Infra | 4 | 3 | 1 | **35** |
| Une touche restée enfoncée accordait une demande qu'on n'avait pas lue | Sécurité | 2 | 4 | 1 | **30** |
| Texte en cours perdu en changeant de session, et sur le téléphone à chaque demande d'accord | Interface | 4 | 2 | 1 | **30** |
| Un PDF abîmé ferme l'app (`panic = "abort"`) : lu dans un autre processus | Code | 2 | 5 | 2 | **28** |
| Réglages illisibles en partie : tout revenait aux valeurs d'usine, sans copie | Données | 2 | 5 | 2 | **28** |
| Projet retiré pendant qu'un tour y travaille : le tour, ses CLI et ses connexions continuaient | Code | 2 | 5 | 2 | **28** |
| Commande interrompue : ses processus enfants restaient en route | Code | 3 | 4 | 2 | **28** |
| Échecs muets (ajout ou retrait d'un projet, suppression, documents, téléphone) | Interface | 3 | 2 | 1 | **25** |
| Serveur muet au démarrage : les projets n'apparaissaient qu'après lui | Interface | 3 | 2 | 1 | **25** |
| Réponse arrivée trop tard qui s'affiche dans une autre session (changements, canevas, serveur, réglages d'un bot) | Interface | 3 | 3 | 2 | **24** |
| Commandes lentes sur le fil principal : la fenêtre se figeait (retour en arrière, recherche, suite) | Architecture | 3 | 3 | 2 | **24** |
| Le contexte maximal d'un modèle Ollama abaissait pour de bon celui du serveur | Code | 3 | 3 | 2 | **24** |
| Un connecteur lent à démarrer bloquait ceux des autres projets | Architecture | 3 | 3 | 2 | **24** |
| Aperçu sans Tauri : 31 commandes manquantes, sans que rien ne le dise | Tests | 3 | 2 | 2 | **20** |
| Fenêtres et menus mal tenus au clavier (Échap, Tab, flèches, nom annoncé) | Accessibilité | 2 | 2 | 2 | **16** |

## Passe du 22 décembre 2026, sur tout le code

Relecture de tout ce qui a changé depuis le 17 décembre (0.7.1 à 0.7.4), et recherches mécaniques sur
l'ensemble : code mort, doublons, commandes sans appel, paniques, dépendances. Tout ce qui suit est corrigé.

| Élément | Type | I | R | E | Score |
|---------|------|---|---|---|-------|
| Message écrit pendant un plan oublié par la vérification sur preuves : perdu si le contexte était résumé, ou s'il arrivait après le début du plan | Code | 2 | 4 | 1 | **30** |
| Modèle choisi pour une session ignoré par les contrôles : nommer un superviseur, inviter un bot, lui donner la main, `willy_send` | Code | 2 | 3 | 1 | **25** |
| 15, connecteurs d'un projet lancés sans demander : Willy demande une fois par projet, en montrant ce qui serait lancé. Un oui vaut aussi pour ce que le fichier contiendra plus tard | Sécurité | 2 | 4 | 2 | **24** |
| `agent_loop` : 252 lignes ; l'exécution des outils est sortie dans `ToolsRun`, les garde-fous dans `Watch` | Code | 3 | 2 | 2 | **20** |
| Copies isolées gardées pour toujours au retrait de leur projet : effacées si rien ne peut s'y perdre, sinon gardées et montrées. Les objectifs de ces sessions restaient aussi | Données | 2 | 2 | 2 | **16** |
| Terminal : un signal reçu pendant une lecture passait pour la fin du programme ; fermer un terminal terminé visait un numéro de processus peut-être repris par un autre | Code | 2 | 3 | 2 | **20** |
| Quatre vieux worktrees de développement, leurs caches (près de 58 Go) et 31 branches déjà fusionnées | Infra | 2 | 1 | 1 | **15** |
| Dépendances : correctifs et versions mineures, TypeScript 7.1 | Dépendances | 1 | 2 | 1 | **15** |
| 16, test instable du faux agent : les tests de terminal lançaient le vrai `.zshrc` ; ils ont maintenant une configuration vide | Tests | 1 | 2 | 2 | **12** |
| Un petit PDF ou DOCX piégé remplissait la mémoire (1 Mo → 2 Go) : lecteur de PDF arrêté à 1 Go, DOCX à 100 Mo décompressés | Code | 1 | 3 | 1 | **20** |
| `essais/liaison`, programme jetable que la vraie liaison remplace | Code | 1 | 1 | 1 | **10** |
| `rustfmt` jamais appliqué : lignes de 140 caractères (`rustfmt.toml`), vérifié par la CI ; `.git-blame-ignore-revs` saute ce commit | Code | 2 | 1 | 2 | **12** |
| Six fichiers Rust de plus de 600 lignes : `store.rs`, `types.rs`, `machine.rs`, `agents.rs`, `agents/codex.rs` et `agents/chat.rs` découpés par sujet | Code | 2 | 1 | 3 | **9** |
| Dossier temporaire des tests recopié dans 18 fichiers (`testing::temp_dir`), réponse du modèle construite à la main (`Message::assistant`) | Tests | 1 | 1 | 1 | **10** |
| Messages d'avant les bots lus sans leur bot par deux lectures de `store.rs` ; commentaires faux ou mal placés ; ce registre | Code, docs | 1 | 1 | 1 | **10** |

## Ce qui reste, avec la raison

| Élément | Type | I | R | E | Score | Pourquoi pas maintenant |
|---------|------|---|---|---|-------|-------------------------|
| 14, signature | Infra | 2 | 3 | 4 | **10** | Coût et compte à ouvrir |
| 5 dépendances indirectes plus maintenues : `chrono` (iroh), `ttf-parser` (pdf-extract), `zvariant`, `zvariant_derive` et `zbus_names` (modules de Tauri, Linux) | Dépendances | 1 | 2 | 3 | **9** | Aucune version publiée de ce qui les tire ne s'en passe : à revoir à chaque mise à jour. `ttf-parser` partira avec la demande 163 de `pdf-extract` (lopdf 0.45), déjà écrite, pas encore acceptée. Essayé avec lopdf 0.48 : même texte aux blancs près sur 482 PDF |

## Détail

Les points 1 à 13, 15 et 16 sont traités (voir « Où on en est »).

**14. Signature.** Certificat Windows et compte Apple Developer (notarisation) : coût et
démarches, à décider quand Willy sort de l'alpha. Côté macOS, `release.yml` est prêt : il ne
manque que les six secrets Apple (docs/DOCUMENTATION.md, « Signer l'app »). Windows demande d'abord de
choisir le fournisseur du certificat.

**16. Test du faux agent instable.** Le 20 décembre 2026, `a_fake_agent_writes_rings_then_exits`
(aujourd'hui dans `agents/runs.rs`) a échoué une fois dans `cargo test --lib` : dernier statut vu différent
de « attend ». Il est repassé 96 fois de suite le 22 décembre, douze à la fois sur une machine chargée.
Écartés : une séquence coupée entre deux lectures (testé à toutes les tailles), le regroupement des
lectures, les minuteries, un lecteur en retard. Suspect restant, jamais pris sur le fait : le vrai `.zshrc`,
que ce test lançait. Ce qu'il écrit après la sonnerie refait passer le statut à « travaille », le symptôme
noté. Les tests de terminal ont maintenant une configuration de zsh vide (`testing::zsh_dir`). Si le test
échoue encore, la cause est dans Willy, et son message donne les statuts vus et toute la sortie.

## Plan, à côté des fonctionnalités

1. **À chaque mise à jour des dépendances** : revoir les 5 qui ne sont plus maintenues.
2. **Avant une sortie publique** : 14 (signature).
