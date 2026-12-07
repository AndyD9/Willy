# Willy : plan de la phase 3 (archivé : phase terminée, voir docs/TECH-DEBT.md pour la suite)

Quatre pistes. La première passe avant les autres, parce que c'est elle qui fait la différence avec
un modèle local, et parce que les autres en dépendent en partie.

| # | Piste | Taille | Dépend de |
|---|-------|--------|-----------|
| 1 | Tirer le meilleur du modèle local | L | — |
| 2 | Un modèle par rôle | M | — (1.5 en profite) |
| 3 | Outils externes via MCP | M | 1.4 (budget d'outils) |
| 4 | Version installable | S | — (indépendante) |

## État (décembre 2026)

Fait : 1.2, 1.3, 1.4, 1.5, pistes 2, 3 et 4 (sans CI de tests). Décisions :

- **Pas de banc d'essai en CLI ni de CI** pour l'instant. La boucle d'agent est testée avec un faux
  serveur OpenAI (`mock_llm.rs`), et contre un vrai `llama-server` avec les tests `--ignored`.
- **Orchestrateur** : le plan s'exécute sans validation préalable ; on peut passer une étape en cours
  de route.
- **MCP** : format de Claude Code ; client écrit à la main (JSON-RPC sur stdio et HTTP) plutôt que la
  crate `rmcp`.
- **Signature** : app signée ad hoc, non notarisée, pour usage personnel.
- **Mises à jour automatiques** (décembre 2026) : `tauri-plugin-updater`, Windows et macOS. Un tag
  `v*` lance `release.yml`, qui publie une release GitHub avec les paquets signés et `latest.json`.
  Clé de signature sans mot de passe, dans `~/.tauri/willy.key` et le secret
  `TAURI_SIGNING_PRIVATE_KEY`. La version vient de `package.json`.
- **Dev et prod** : même identifiant, mais bases séparées (`willy-dev.db` en développement).

Constaté contre llama.cpp : certains modèles envoient la liste `todos` encodée en chaîne, tronquée,
sans `status` (accepté désormais) ; `llama-server` renvoie parfois une erreur 500 quand il ne sait pas
lire la sortie du modèle (Willy relance l'appel une fois).

---

## Piste 1 : tirer le meilleur du modèle local

### 1.1 Banc d'essai (à faire en premier)

On ne peut pas optimiser ce qu'on ne mesure pas. La boucle d'agent tourne déjà sans fenêtre (les
tests d'intégration le font) : on en fait un outil en ligne de commande, `willy-bench`.

- Une dizaine de tâches de référence, chacune dans un petit dépôt de test, avec un script qui dit si
  c'est réussi :
  - répondre à une question en lisant 2 ou 3 fichiers ;
  - corriger un bug, avec un test qui doit passer ;
  - modifier plusieurs fichiers de façon cohérente (renommage) ;
  - trouver une information dans des PDF (index des documents) ;
  - une tâche longue qui force au moins une compaction ;
  - une tâche découpable en sous-tâches indépendantes.
- Mesures par tâche : réussite, étapes, tokens envoyés et générés, temps de traitement du prompt,
  taux de réutilisation du cache, nombre de compactions, appels bloqués par l'anti-boucle.
- Résultats en JSON, et une comparaison entre deux exécutions (« avant / après », ou deux modèles).

**Fini quand :** `willy-bench --model qwen4-obliterated` sort un tableau reproductible.

### 1.2 Compaction sans boucle

Problèmes constatés dans le code actuel :

- **Boucle de compaction.** Après un résumé, l'estimation repart de zéro. Si le résumé plus les
  6 messages gardés dépassent encore 75 % (un gros résultat d'outil suffit), Willy résume à nouveau
  **à chaque étape**.
- **Boucle d'échec.** Si le résumé échoue, il est retenté à chaque étape, au prix d'un appel complet au
  modèle chaque fois.
- **Limites fixes.** 6 messages gardés quelle que soit leur taille, et 12 000 caractères par résultat
  d'outil quelle que soit la fenêtre (avec 8k de contexte, c'est déjà 40 %).
- **Résumé de résumé.** Chaque compaction résume le résumé précédent : l'information se dégrade.

Corrections :

- **Hystérésis** : déclencher à 75 %, viser 40 % après. On choisit le point de coupe selon un budget
  de tokens, plus selon un nombre de messages.
- **Réduire avant de résumer** : les gros résultats d'outils anciens sont d'abord raccourcis
  mécaniquement. C'est gratuit et c'est souvent suffisant.
- **Garde-fous** : au plus 2 compactions par tour, au moins 3 étapes entre deux. Après un échec, pas
  de nouvel essai dans le tour (on raccourcit mécaniquement). Si une compaction réduit de moins de 30 %,
  on arrête et on prévient.
- **Budgets proportionnels à la fenêtre** : un résultat d'outil ne dépasse pas ~8 % du contexte, et
  le rapport d'un sous-agent ~5 %.
- **Résumé incrémental** : on met à jour le résumé existant avec les nouveaux échanges au lieu de
  résumer le résumé.
- **Faits garantis par le code** : le plan (todo), la liste des fichiers modifiés et les commandes
  lancées sont suivis par Willy lui-même et ajoutés tels quels au résumé. Ce qui compte ne dépend plus
  de la mémoire du modèle.

**Fini quand :** la tâche longue du banc d'essai ne fait jamais plus de 2 compactions, et le test
« un résultat d'outil énorme » ne déclenche plus de boucle.

### 1.3 Découpage automatique des grosses tâches (mode orchestrateur)

Un modèle local s'en sort bien sur une tâche courte avec un contexte propre, et mal sur une longue
tâche où le contexte s'encombre. Plutôt que de compter sur la compaction, Willy découpe.

- **Déclenchement** : le plan écrit par le modèle (`todo_write`) compte au moins 4 étapes, ou
  l'utilisateur tape `/plan`. Selon un réglage, Willy montre le plan pour validation avant d'exécuter,
  ou exécute directement.
- **Exécution pilotée par le code, pas par le modèle** : pour chaque étape, Willy lance un sous-agent
  avec un contexte neuf. Il reçoit l'objectif global, le plan avec les statuts, les rapports des étapes
  précédentes (courts) et les fichiers concernés. Le statut du plan est mis à jour par Willy, pas par le
  modèle.
- Les étapes indépendantes (marquées par le planificateur) tournent en parallèle, dans la limite des
  slots du serveur.
- **Échec d'une étape** : une nouvelle tentative avec le rapport d'erreur, puis Willy s'arrête et pose
  la question à l'utilisateur (carte dans le chat).
- **Limites par étape** : nombre d'étapes et de tokens, pour qu'une étape bloquée ne mange pas tout.
- **Fin** : l'agent principal relit les rapports, lance une vérification (tests, build) si le projet
  en a, et rédige la réponse finale.
- **Interface** : le panneau Plan montre quel sous-agent traite quelle étape. On peut mettre en pause,
  sauter ou modifier une étape.

**Fini quand :** la tâche découpable du banc réussit sans aucune compaction, et plus vite qu'en mode
normal.

### 1.4 Des outils qui pardonnent

- **`edit_file` tolérant** : si le texte exact n'est pas trouvé, Willy essaie une correspondance qui
  ignore les espaces et l'indentation, à condition qu'elle soit unique. Sinon il renvoie au modèle les
  lignes les plus proches, avec leurs numéros. C'est la première cause d'échec des petits modèles.
- **Arguments vérifiés** contre le schéma de l'outil, avec un message d'erreur précis. Réparation du
  JSON courant : virgules en trop, guillemets simples, retours à la ligne non échappés.
- **Lecture obligatoire avant modification** d'un fichier existant.
- **Moins d'outils à la fois** : un sous-agent de recherche n'a que les outils de lecture. Moins
  d'outils, c'est un prompt plus court et moins d'erreurs.
- **Anti-boucle élargi** : le même fichier relu sans cesse, ou N étapes sans information nouvelle,
  déclenchent un rappel à l'ordre, puis la conclusion forcée (qui existe déjà).

### 1.5 Exploiter llama.cpp

- **Cache** : relever `timings` dans chaque réponse (tokens traités, tokens repris du cache,
  tokens/s) et l'afficher. Vérifier que le début du prompt ne change jamais : prompt système, ordre des
  outils, instructions du projet.
- **Slots** : épingler l'agent principal sur un slot et les sous-agents sur les autres (`id_slot`),
  pour qu'un sous-agent n'efface pas le cache de l'agent principal. À vérifier sur ta build avec
  `--kv-unified`.
- **Réflexion à la demande** : couper le thinking (`chat_template_kwargs: {"enable_thinking": false}`)
  pour les résumés, les titres et les sous-agents simples. Le garder pour l'agent principal.
- **Échantillonnage par usage** : température basse (0,2–0,3) pour les résumés et les appels d'outils,
  et un `max_tokens` pour couper une génération qui part en boucle.
- **Barre d'état** : tokens/s, temps de traitement du prompt, part reprise du cache.

---

## Piste 2 : un modèle par rôle

Aujourd'hui, il y a un serveur, un modèle principal et un modèle de sous-agents. On passe à deux
notions :

- **Serveurs** : une liste (nom, type Ollama ou compatible OpenAI, URL, clé). Pour chacun, Willy
  détecte le contexte et le nombre de slots, comme aujourd'hui.
- **Rôles** : agent principal, sous-agent, orchestrateur, résumé, titre de session, embeddings. Chaque
  rôle choisit un serveur, un modèle et ses options : réflexion oui ou non, température, `max_tokens`.

Points d'attention :

- **Migration** des réglages actuels vers un serveur « Principal », sans rien perdre.
- **Avertissements** : deux rôles avec deux modèles différents sur un `llama-server` qui n'en charge
  qu'un, c'est une erreur. Sur Ollama, changer de modèle coûte un rechargement (`keep_alive`). Prendre
  en charge le mode routeur de `llama-server` (plusieurs modèles chargés à la demande).
- **Titres automatiques** des sessions avec le petit modèle.

**Fini quand :** le banc d'essai tourne avec un petit modèle pour les résumés et le gros pour le
reste, et le score ne baisse pas.

---

## Piste 3 : outils externes via MCP

- **Client MCP en Rust** avec le SDK officiel (`rmcp`), en stdio et en HTTP.
- **Configuration au format de Claude Code** (`mcpServers`) : un fichier global `~/.willy/mcp.json`
  et un `.mcp.json` par projet. Les configurations existantes se copient telles quelles.
- Les outils apparaissent sous le nom `mcp__serveur__outil`.
- **Permissions** : un outil MCP demande l'autorisation par défaut, sauf s'il se déclare en lecture
  seule (`readOnlyHint`). « Toujours » fonctionne par outil.
- **Budget d'outils** : c'est le point délicat avec un modèle local. 40 outils MCP noient un modèle
  de 30B et mangent le contexte. Les serveurs s'activent donc par projet, et au-delà d'un seuil, Willy
  remplace la liste complète par un outil `tool_search` qui charge les outils à la demande.
- **Cycle de vie** : serveurs lancés à la première utilisation, relancés s'ils plantent, journaux
  visibles dans les réglages.
- Plus tard : les ressources et prompts MCP, et l'OAuth des serveurs distants.

**Fini quand :** un serveur MCP courant (fichiers, GitHub, base de données) marche dans une session,
avec demande d'autorisation, sans dégrader le banc d'essai.

---

## Piste 4 : version installable

- **Build** : `pnpm tauri build` produit `Willy.app` et un `.dmg` (Apple Silicon). Il faut une vraie
  icône (aujourd'hui, celle de Tauri par défaut) et une politique de sécurité du contenu (la CSP est
  désactivée aujourd'hui).
- **Signature et notarisation** : sans compte Apple Developer (99 $/an), macOS affiche un
  avertissement au premier lancement. C'est contournable pour un usage personnel, gênant pour diffuser
  l'app.
- **Mises à jour automatiques** : `tauri-plugin-updater` avec des mises à jour signées, publiées dans
  les Releases GitHub.
- **CI GitHub Actions** :
  - à chaque push : tests unitaires Rust et vérification TypeScript ;
  - à chaque tag : build macOS et publication de la release.

  Le dépôt est public, donc les runners macOS sont gratuits.
- **Séparer dev et prod** : aujourd'hui, le mode développement et l'app installée partagent la même
  base de données (même identifiant). Il faut un identifiant distinct pour le dev.

---

## Ordre proposé

1. **Dépôt** : premier commit, et CI de base (tests unitaires et TypeScript).
2. **1.1** Banc d'essai, pour avoir une mesure de départ.
3. **1.2** Compaction sans boucle et **1.4** outils tolérants : les gains les plus sûrs.
4. **Piste 2**, modèle par rôle, nécessaire au point 1.5 (réflexion coupée, petit modèle pour les
   résumés).
5. **1.3** Orchestrateur et **1.5** réglages llama.cpp, mesurés avec le banc.
6. **Piste 3**, MCP, avec le budget d'outils.

La **piste 4** est indépendante du reste : elle peut se faire à tout moment, même en parallèle, et
elle donne vite une app utilisable au quotidien.

## Décisions à prendre

- **Signature** : prendre un compte Apple Developer, ou rester sur une app non signée pour usage
  personnel ?
- **Orchestrateur** : valider le plan avant exécution, ou exécuter directement ?
- **MCP** : garder le format de Claude Code (recommandé) ?
- **Dépôt public** : la clé d'API reste dans la base locale de l'app, jamais dans le code. Mais le
  plan et le code sont visibles de tous.
