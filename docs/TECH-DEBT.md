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
- **17 décembre 2026, passe sur tout le code** : voir plus bas.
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

Restent, avec la raison :

| Élément | Type | I | R | E | Score | Pourquoi pas maintenant |
|---------|------|---|---|---|-------|-------------------------|
| 15, connecteurs d'un projet lancés sans demander | Sécurité | 2 | 4 | 2 | **24** | Choix de produit : quand demander, et pour combien de temps |
| Copies isolées (worktrees) gardées quand on retire leur projet | Données | 2 | 2 | 2 | **16** | Choix de produit : les effacer peut perdre du travail |
| Test instable : `agents::tests::a_fake_agent_writes_rings_then_exits` a échoué une fois dans la suite complète (20 décembre 2026) | Tests | 1 | 2 | 2 | **12** | Jamais reproduit seul : à surveiller |
| `rustfmt` jamais appliqué (environ 1 800 écarts) | Code | 2 | 1 | 2 | **12** | Toucherait tout le code : conflits avec la branche des bots, à faire une fois fusionnée |
| 14, signature | Infra | 2 | 3 | 4 | **10** | Coût et compte à ouvrir |
| `essais/liaison`, programme d'essai | Code | 1 | 1 | 1 | **10** | Sert encore à l'essai du téléphone entre deux réseaux (docs/PLAN-mobile.md) |
| 5 dépendances indirectes plus maintenues | Dépendances | 1 | 2 | 3 | **9** | Tirées par d'autres bibliothèques ; aucune faille connue |

## Détail

**1. Release : `latest.json` et double déclenchement.** Les builds Windows et macOS écrivaient
chacun `latest.json` ; en 0.2.2 ils ont fini à 0,4 s d'écart et macOS a effacé Windows : les
Willy installés sur Windows ne voient pas la mise à jour. Le correctif (fichier écrit une seule
fois par l'étape `publish`) est prêt dans `release.yml`, pas encore commité. Reste : réparer le
`latest.json` de la 0.2.2, et faire échouer `create-release` si une release existe déjà pour le
tag (le push du tag a déclenché un second run dix minutes après le lancement manuel).
*Pourquoi :* sans ça, chaque release est une loterie pour les mises à jour automatiques.

**2. CI de tests.** `windows.yml` ne fait que construire, et seulement à la main. Un workflow sur
push et PR avec `cargo test --lib`, `cargo clippy -- -D warnings` (après le point 12) et
`tsc --noEmit` prend une heure à écrire.
*Pourquoi :* le découpage de cette semaine a déplacé 3 000 lignes ; seuls les tests locaux l'ont
vérifié.

**3. État par session.** `running`, `pending`, `always_allowed`, `known_files`, `handoff`,
`plan_requested`, `skipped`, `mcp_tools`, `mcp_warned`… chacune est une table indexée par session.
`known_files`, `always_allowed`, `mcp_tools` et `mcp_warned` ne sont jamais vidées, même à la
suppression d'une session. Regrouper dans une `SessionState` par session, retirée d'un coup.
*Pourquoi :* oublis de nettoyage, et chaque nouvelle fonction ajoute une table de plus.

**4. Tours dupliqués.** Chaque point d'entrée refait : `TurnStart`, gestion de l'erreur
(« Interrompu. » ou message), retrait de `running`, `TurnEnd`. Un `with_turn(ctx, async {…})`
suffit.
*Pourquoi :* une correction faite dans un seul des quatre laisse les trois autres en l'état.

**5. Tests de l'interface.** Vitest sur `blocks.ts` (événements → blocs, permission en attente,
résumés) et `appHelpers.ts`.
*Pourquoi :* c'est là que se trouvent les bugs d'affichage du fil, aujourd'hui vérifiés à l'œil.

**6. `willy run`.** Un test qui lance la commande contre le faux serveur (`mock_llm.rs`) dans un
dossier temporaire, et vérifie le JSON et le code de sortie. Sur Windows, l'app est compilée sans
console : vérifier que `AttachConsole` suffit, sinon garder `--out`.
*Pourquoi :* c'est l'interface avec les orchestrateurs ; une régression y passe inaperçue.

**7. Clients LLM.** `complete_openai` et `complete_ollama` refont chacun le découpage du flux,
les garde-fous de boucle, la coupe et les mesures. Extraire la partie commune (accumulateur de
flux) et ne garder que le format propre à chaque API.
*Pourquoi :* le détecteur de boucle a dû être branché deux fois ; ce sera pareil pour la suite.

**8. Paniques.** Avec `panic = "abort"`, un `unwrap` qui échoue ferme l'app entière, sessions en
cours comprises. Les verrous ne peuvent pas être empoisonnés (abort), donc le risque vient des
autres `unwrap`/`expect` hors tests : à passer en revue.

**9. `App.tsx`.** Sortir `useSessions` (projets, sessions, sélection) et `useAgentEvents`
(écoute, notifications, file d'attente). Les composants d'affichage sont déjà sortis.

**10. Fichiers lourds restants.** Même méthode que pour `agent/` : découper par responsabilité,
sans changer le comportement. `lib.rs` → un dossier `commands/` par domaine.

**11. Dépendances.** Aucune faille connue (`cargo audit`, 594 crates). `chrono` sert surtout à
la date du prompt : `std` ou `time` suffisent. Les 4 autres viennent de Tauri (Linux) et de
l'extraction PDF : attendre leurs mises à jour.

**12. Clippy.** `cargo clippy --fix`, puis relire les 4 restants.

**13. Docs et versions.** Archiver `docs/PLAN.md` (phase 3 finie), ajouter la mise à jour de
`changelog.ts` au mode d'emploi de release, aligner `Cargo.toml` sur `package.json`.

**14. Signature.** Certificat Windows et compte Apple Developer (notarisation) : coût et
démarches, à décider quand Willy sort de l'alpha.

**15. Serveurs MCP d'un projet.** Ouvrir un dépôt cloné puis y écrire un message suffit à lancer ce que
son `.mcp.json` demande. Le modèle ne peut plus l'écrire sans accord, mais un dépôt peut l'apporter.
Claude Code demande une fois par projet s'il faut s'y fier. À décider : la même question dans Willy, ou
seulement un avertissement.

**16. Test du faux agent instable.** Le 20 décembre 2026, `a_fake_agent_writes_rings_then_exits`
a échoué une fois dans `cargo test --lib` (dernier statut vu différent de « attend », `agents.rs`),
puis a passé seul, dans la suite complète trois fois et lancé 12 fois en parallèle. L'ordre lecture
puis `on_exit` de `terminal.rs` est bon ; la cause reste inconnue. À reprendre s'il échoue de nouveau,
en notant le statut obtenu.

## Plan par étapes, à côté des fonctionnalités

**Étape 0 — tout de suite (une demi-journée).** 1, 2, 12, 13. Fiabilise les releases et met un
filet sous les prochains changements.

**Étape 1 — avec la prochaine fonctionnalité (2 à 3 jours).** 4, 3, 5, 6. Petits refactors qui
rendent l'ajout de fonctions plus sûr, et les tests qui manquent sur les parties les plus
touchées.

**Étape 2 — au fil de l'eau.** 7, 9, 8, 10 : à traiter quand on touche ces fichiers pour autre
chose, un fichier à la fois.

**Étape 3 — décisions.** 11 (remplacer `chrono`), 14 (signature) : à planifier avant une sortie
publique.
