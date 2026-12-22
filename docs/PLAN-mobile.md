# Willy à distance : l'app mobile (plan)

Plan du 16 décembre 2026. **État** : direction validée par l'utilisateur. Les étapes 1
et 2 sont faites. L'app de l'étape 3 est écrite et marche sur ce Mac, dans une fenêtre, reliée au vrai
Willy. Reste à la mettre sur un iPhone, ce qui demande Xcode ; l'essai entre deux réseaux se fera avec.

**L'idée.** Willy tourne en continu sur un Mac distant. Le téléphone est sa télécommande : donner un
objectif, répondre à une demande d'accord, voir ce qui a été fait, arrêter. C'est l'idée du Remote
Control de Claude Code, sans serveur d'éditeur au milieu. Tout le travail reste sur le Mac : boucle
d'agent, projets, machine de l'Assistant, secrets. Le modèle y tourne aussi, ou sur une machine que
le Mac peut joindre.

**Hypothèses, à corriger si besoin** : un iPhone, un usage personnel, un Mac distant Apple Silicon.

| # | Étape | Taille | Dépend de |
|---|-------|--------|-----------|
| 0 | Essai de la liaison, code jetable | S | — |
| 1 | Le cœur : plusieurs clients, reprise, Mac éveillé | M | — |
| 2 | La liaison : appairage, droits, commandes | M | 0, 1 |
| 3 | L'app iPhone | L | 2 |
| 4 | Notifications | M | 3, compte Apple payant |
| 5 | Plus agentique : partage, dictée, écran de la machine | L | 3 |

Premier jalon utilisable : étapes 0 à 3. L'étape 1 sert déjà seule, sans téléphone.

## Décisions

- **Liaison** : [iroh](https://docs.rs/iroh), bibliothèque Rust (1.7.0, MIT ou Apache 2.0), intégrée à
  Willy et à l'app mobile. Chaque appareil a une clé, et on joint une clé plutôt qu'une adresse.
  Liaison directe quand le réseau le permet, sinon par un relais, qui ne peut pas lire ce qui passe.
  Écartés : Tailscale (à installer et à régler sur chaque appareil, contraire à « pas de dépendance
  manuelle »), un port ouvert sur Internet (le Mac exposé), un serveur à nous pour tout faire passer.
- **App** : Tauri, dans un projet à part, avec des écrans conçus pour le téléphone. Elle reprend
  `blocks.ts`, les types d'`api.ts` et les composants du fil. Écartés : SwiftUI (le fil à réécrire) et
  une page web installable (iroh, dans un navigateur, passerait toujours par un relais).
- **Machine distante** : un Mac. Sous Linux ou Windows, seule la partie Code marcherait : la machine
  de l'Assistant dépend de Virtualization.framework.
- **Willy garde sa fenêtre** sur le Mac distant, ouverte dans une session connectée. Un
  `willy serve` sans fenêtre attendra : `screen.rs`, les terminaux et les états d'agent CLI passent
  encore par Tauri.

## Ce que le téléphone peut faire

Le téléphone peut faire agir le Mac : perdu ou volé, il ne doit pas suffire.

- **Liste fermée de commandes.** Le Mac n'accepte que celles-ci, sur la centaine de commandes de l'app :

  | Pour | Commandes |
  |---|---|
  | Voir | `list_projects`, `assistant_project`, `list_sessions`, `get_session_data`, `session_changes`, `session_diff`, `read_image`, `objectives_list`, `machine_status`, `mac_status`, `recent` |
  | Agir | `create_session`, `send_message`, `cancel_turn`, `respond_permission`, `objective_create`, `objective_set_state`, `objective_wake_now`, `objective_seen`, `stop_all` |

- **Jamais, au début** : terminal, réglages, connecteurs, secrets, écriture directe de fichiers,
  suppression, changement de mode d'autorisation. Une session en Yolo le reste, puisqu'elle a été mise
  dans ce mode sur le Mac. Un message du téléphone y agit donc sans rien demander.
- **Accords** : « autoriser » et « refuser », pas « toujours ». La carte montre la commande entière,
  jamais coupée sans le dire. Face ID avant d'autoriser quoi que ce soit, sauf la modification d'un
  fichier ordinaire du projet.
- **Appairage** : Réglages → **Téléphone** affiche un QR code valable deux minutes et une seule fois,
  avec la clé du Mac et un code. Le Mac affiche le nom du téléphone et demande confirmation, puis
  retient sa clé. Toute autre clé est refusée avant d'avoir pu envoyer une commande.
- **Révocation** : la liste des téléphones, leur dernière connexion, et « Retirer », qui coupe la
  liaison en cours.
- **Clés** : celle du Mac dans le trousseau (`secrets.rs`), celle du téléphone dans le sien.
- **Arrêt sans condition** : arrêter un tour ou tous les objectifs ne demande jamais Face ID.

## Étape 0 : l'essai (S), finie sur un Mac

La liaison est le plus gros inconnu : on la vérifie avant de bâtir dessus.

- D'abord sans Xcode : deux petits programmes, un sur le Mac distant, un sur le Mac habituel, derrière
  deux réseaux différents (par exemple la box et un partage de connexion 5G).
- Puis une app Tauri vide sur l'iPhone, qui affiche un compteur envoyé par le Mac.
- **Mesurer** : temps de connexion, part de liaisons directes, passage du Wi-Fi à la 5G, retour après
  dix minutes en arrière-plan.
- **Vérifier** : ce que l'annuaire d'iroh publie sur le Mac, et le débit réel par un relais public.
- **Fini quand** : l'iPhone, en 5G, rejoint le Mac en moins de trois secondes. Sinon, on revient sur
  le choix d'iroh avant l'étape 2.

**Premiers résultats (16 décembre 2026)**, avec un programme jetable (`essais/liaison`, retiré le 22 décembre 2026 : l'app
et `remote/examples/phone.rs` passent par la vraie liaison), les deux
programmes sur le même Mac. La colonne « relais » passe vraiment par Internet (relais public en
Europe) ; la colonne « directe » ne dit rien d'un vrai réseau.

| | Par le relais | Directe, même Mac |
|---|---|---|
| Première réponse, à froid (5 essais) | 292 ms, 317 au pire | 299 ms, 318 au pire |
| Aller-retour | environ 52 ms | moins de 1 ms |
| Débit | **1 Mbit/s** | environ 450 Mbit/s |
| Retour après un gel de 45 s, comme une app en arrière-plan | environ 0,5 s | environ 0,1 s |

- **Mac relancé** : le téléphone le retrouve seul, par la même clé, environ une seconde après son retour.
- **Gel de l'app** : l'ancienne liaison ne sert plus à rien au retour. L'app devra en ouvrir une neuve
  dès qu'elle revient à l'écran, sans attendre.
- **Annuaire** : iroh publie, sous la clé publique du Mac, l'adresse de son relais et rien d'autre. Pas
  d'adresse IP. Qui n'a pas la clé ne peut pas chercher le Mac.
- **Débit du relais** : large pour du texte et des diffs, trop juste pour l'écran de la machine
  (étape 5). Une image de 200 Ko y met près de deux secondes.

**Reste**, à faire avec l'iPhone au début de l'étape 3, faute de second Mac : deux réseaux différents
(part de liaisons directes, passage du Wi-Fi à la 5G). C'est là que se confirme le choix d'iroh.

## Étape 1 : le cœur (M), faite le 16 décembre 2026

Avant elle, le cœur supposait une seule interface, toujours ouverte.

| Constat | Changement |
|---|---|
| `UiSink` est posé une fois, pour la fenêtre (`state.rs`) | Plusieurs abonnés, qui s'ajoutent et se retirent |
| Les événements n'ont pas de numéro : une coupure en perd sans le savoir | Un numéro par événement et un identifiant de lancement. Les derniers sont gardés en mémoire ; au retour, on renvoie la suite, ou l'on fait relire la session |
| `SessionData` ne contient ni les demandes d'accord en attente, ni la réponse en cours d'écriture | Les deux y sont. `pending` garde aussi le titre, l'outil et le détail, pas seulement de quoi répondre |
| La file « message envoyé pendant un tour » vit dans `useAgentEvents.ts` | Elle passe dans le cœur, visible et annulable partout |
| Le message de l'utilisateur est ajouté au fil par la fenêtre qui l'envoie | Le cœur l'annonce aux autres clients, sans doublon chez celui qui l'a écrit |
| La fenêtre décide des notifications | Le cœur dit « attend ton accord », « a terminé », « a échoué » ; chaque client choisit comment le montrer |
| Rien n'empêche le Mac de dormir, et les réveils d'objectifs sont alors manqués | Réglage « Garder ce Mac éveillé », par `caffeinate`, déjà dans macOS |
| Rien ne relance Willy après un redémarrage | Réglage « Ouvrir Willy à la connexion » |

- **Côté interface** : `invoke` et `listen` ne sont plus appelés directement. Un seul fichier,
  `backend.ts`, choisit entre Tauri et la liaison. `docs/captures.html` suit.
- **Tests** : deux abonnés reçoivent la même suite ; un client coupé au milieu d'un texte retrouve le
  même fil ; une demande d'accord survit à une reconnexion ; deux réponses à la même demande, seule
  la première compte.
- **Fini quand** : la fenêtre de Willy se recharge en plein tour, demande d'accord affichée, et rien
  ne manque.

**Ce qui a été fait**

- `feed.rs` numérote et diffuse ; la fenêtre en est le premier abonné. Il garde 20 000 événements ou
  8 Mo : un téléphone coupé plus longtemps relit la session. `runner.rs` tient le message en attente.
- Vérifié par des tests sur le vrai cœur, et dans l'aperçu simulé (scène `#reprise`) pour l'affichage.
- Corrigé au passage : les événements arrivés pendant l'ouverture d'une session étaient perdus ; une
  session jamais ouverte n'indiquait ni qu'elle travaillait ni qu'elle attendait un accord ; avec
  plusieurs outils en route, la demande pouvait s'afficher sous le mauvais.

**Limite acceptée** : les notes de passage d'un tour (« contexte allégé », par exemple) ne sont pas
enregistrées ; une relecture complète ne les remontre pas.

**À ajouter avec le second client** : annoncer aussi les réglages enregistrés, le changement de moteur,
les épingles, et fermer une session supprimée depuis un autre écran.

**À régler sur le Mac distant, hors de Willy** : avec FileVault, un Mac peut attendre son mot de
passe après une coupure de courant, et Willy ne repart qu'après. Un portable doit rester ouvert.

## Étape 2 : la liaison (M), faite le 16 décembre 2026

- **`remote/`**, petite bibliothèque Rust commune au Mac et au téléphone : messages, appairage,
  connexion. L'app mobile ne dépend pas de `src-tauri`, qui embarque terminal, navigateur et index.
- **`src-tauri/src/remote/`** : accepte les liaisons, vérifie la clé, traduit les commandes permises.
  Elles appellent les mêmes fonctions que les commandes Tauri, sans copie de la logique.
- **Échanges** : du JSON, comme entre la fenêtre et le cœur. Un flux pour les demandes et leurs
  réponses, un flux pour les événements, un flux par image.
- **Économie** : les morceaux de texte sont regroupés (une dizaine d'envois par seconde au plus), et
  seule la session ouverte envoie tout ; des autres, on ne reçoit que l'état.
- **Versions** : la liaison commence par un numéro de protocole. Trop ancien, l'un des deux dit
  lequel mettre à jour.
- **Éteint par défaut** : rien n'écoute tant qu'aucun téléphone n'a été ajouté.
- **Tests** : clé inconnue, code périmé ou déjà servi, commande hors liste, téléphone retiré en pleine
  liaison. Puis `/security-review` avant toute fusion.

**Ce qui a été fait, et ce qui diffère du plan**

- **Un flux par demande**, pas un seul pour toutes : un diff long à calculer ne retarde pas un accord.
- **Le contenu d'une session passe par le suivi**, pas par une commande : le Mac envoie la session
  puis sa suite, dans l'ordre. Deux flux séparés auraient pu montrer deux fois un texte regroupé.
- **Les messages du Mac sont compressés** au-delà de 1 Ko. La plus longue conversation de ce Mac fait
  876 Ko : environ 7 secondes par un relais, moins de 2 une fois compressée.
- **Un message du téléphone n'a pas de pièce jointe** : c'est un chemin du Mac, lu sans demander.
- **Un nombre à comparer** s'affiche sur les deux écrans pendant la confirmation : le nom, seul, est
  choisi par celui qui appelle.
- **Une session créée du téléphone** prend le mode d'autorisation réglé sur le Mac. Jamais Yolo : il
  reste propre à la session où on l'a choisi.
- **Relecture de sécurité** : ni l'appairage, ni la liste de commandes, ni le retrait ne se contournent.
  Corrigé après elle : l'agent ne peut plus lire le fichier de secrets de Willy, qu'il aurait recopié
  dans la conversation. **À décider avant de l'ouvrir dans une version
  publiée** (reporté par l'utilisateur le 17 décembre 2026) : dans un projet, l'agent lit tout fichier du Mac
  sans demander, même hors du projet. Un téléphone volé et déverrouillé peut donc se faire lire une clé
  SSH sans que Face ID soit demandé.
- **Caché dans les versions publiées** tant que l'app mobile n'existe pas (`AVAILABLE`,
  `src-tauri/src/remote/mod.rs`) : pas de section Téléphone, et rien n'écoute. À ouvrir quand l'app
  tourne sur un iPhone.
- **Essayé** avec un faux téléphone (`remote/examples/phone.rs`) et la vraie app, par Internet, sur le
  même Mac : relié en 337 ms, tour complet avec accord, retour de veille en 18 ms, clé inconnue refusée.

## Étape 3 : l'app iPhone (L), écrite le 17 décembre 2026, pas encore sur un iPhone

Trois écrans.

- **Accueil** : ce qui **t'attend**, ce qui est **en cours**, ce qui est **fini** depuis ta dernière
  visite. En haut, l'état du Mac : joignable, modèle prêt, machine allumée. « Tout arrêter » y est
  toujours.
- **Une conversation** : le fil en direct, les outils repliés sur une ligne, la carte d'accord en bas
  avec deux gros boutons, la zone de saisie, « Arrêter ». Le diff se lit fichier par fichier.
- **Nouveau** : à l'Assistant (message ou objectif avec son budget), ou dans un projet.

Hors liaison, la dernière version connue reste lisible, avec son heure. Un message écrit sans réseau
part au retour, et reste marqué « pas encore envoyé » jusque-là.

Reprend les règles de Willy : grille de 4 px en rem, arrondis imbriqués, clair et sombre. Les zones à
toucher font au moins 44 points.

**Maquette** (validée le 17 décembre 2026) : [Willy sur iPhone](https://claude.ai/artifact/Pyt9sx58VUngVapDEVBwk2),
cliquable, en clair, en sombre et sur petit écran. Ce qu'elle précise :

- **Répondre dès l'accueil** : une demande d'accord y montre sa commande et ses deux boutons. Si la
  commande ne tient pas en entier, l'accueil ne propose que de l'ouvrir : on n'autorise pas ce qu'on
  n'a pas lu.
- **Un quatrième écran**, la liste de toutes les conversations, pour retrouver une ancienne.
- **Refuser** ouvre la conversation, prête à écrire ce qu'il faut faire à la place.
- **Hors liaison**, un message attend, un accord non : la demande a pu changer entre-temps.
- **« Tout arrêter »** demande une confirmation, sans Face ID.

**Ce qui a été fait**

- **`mobile/`** : l'app, en deux parties. `mobile/src-tauri` tient la liaison, la refait quand elle tombe
  et garde la clé ; `mobile/src` montre. La logique du fil, les types et les couleurs viennent de `src/`.
- **Ajouté à la liaison** : `mac_status` (modèle, prêt ou non, mode des nouvelles sessions, nom et visage des bots), `recent` (ce
  qui tourne, ce qui a fini et comment) et `stop_all`, qui arrête aussi les sessions des projets.
- **Un message ne part qu'une fois.** Coupé avant d'avoir la réponse, le téléphone le renvoie ; le Mac
  reconnaît son identifiant. Refusé par le Mac, il revient dans la saisie.
- **Accords** : le Mac dit si une demande n'est que la modification d'un fichier ordinaire du projet
  (`ordinary`) ; pour tout le reste, la partie Rust de l'app exige Face ID, quoi que dise la page. Une
  longue demande se lit jusqu'en bas avant de pouvoir dire oui, et les caractères invisibles s'affichent.
- **Relu pour la sécurité** (17 décembre 2026), trois failles corrigées : écrire `.mcp.json` ou
  `.git/config` faisait lancer une commande sans Face ID ; Claude Code pouvait écrire hors du projet de
  même ; une longue commande sur une ligne se coupait sans le dire.
- **La clé** ne se lit que téléphone déverrouillé et ne suit pas une sauvegarde ; les conversations
  gardées n'y partent pas non plus.
- **Corrigé au passage** : un message en attente relançait un tour après l'arrêt d'urgence, sur le Mac
  aussi. Un Mac qui disparaît se voit en 15 secondes au lieu de 30.
- **Essayé** avec le vrai Willy, par Internet, sur le même Mac : appairage, demande dans un projet,
  accord, refus, diff, message en attente, arrêt, objectif, « Tout arrêter », Mac fermé puis rouvert,
  Willy tué en plein tour, téléphone retiré. Message écrit hors liaison : parti une seule fois, une
  seconde après le retour du Mac.

**Reste, avec un iPhone** : Face ID, le trousseau et la lecture du QR code (leur code compile, sauf celui
du QR code, jamais compilé) ; le clavier et les bords de l'écran ; la mise en veille ; deux réseaux
différents.

- **Il faut** : Xcode (absent de `/Applications`), une trentaine de Go libres et les cibles iOS de Rust.
- **Fini quand** : depuis la 5G, tu lances un objectif, tu réponds à une demande, tu lis le résultat et
  tu arrêtes un tour, sans toucher au Mac.

## Étape 4 : les notifications (M)

- « Willy attend ton accord », « a terminé », « a échoué », « budget du jour atteint ». Ni nom de
  projet, ni commande, ni chemin dans le texte : il passe par Apple. Le détail se charge à l'ouverture.
- Le Mac les envoie lui-même à Apple, avec une clé gardée dans son trousseau. Cela ne vaut que pour un
  usage personnel : cette clé ne se distribue pas.
- **Répondre depuis l'écran verrouillé**, après déverrouillage, si la liaison s'ouvre assez vite en
  arrière-plan. À essayer ; sinon, toucher la notification ouvre la carte.
- Pas de module officiel de Tauri trouvé pour les notifications push : un module de la communauté, à
  relire avant de l'adopter, ou quelques lignes de Swift.

## Étape 5 : plus agentique (L)

Chaque point se fait séparément, dans l'ordre qui te servira.

- **Partager vers Willy** : un lien, une photo ou un PDF depuis n'importe quelle app devient un message
  ou un objectif. Les fichiers arrivent dans le dossier d'échange.
- **Dicter** un objectif, avec la dictée d'iOS.
- **Voir l'écran de la machine** : images prises par `willy-guest`, rafraîchies quand tu regardes, plus
  petites et plus rares par un relais public (1 Mbit/s mesuré). Puis prendre la main : un toucher
  devient un clic dans la machine.
- **Le Willy de ton Mac habituel** se branche au Mac distant par la même liaison, avec plus de droits.
- **Déclencheurs** : un objectif réveillé par un fichier déposé ou un message reçu, en plus de l'heure.

## Coûts et limites

- **Compte Apple Developer, 99 $ par an**, seulement à l'étape 4. Sans lui, l'app s'installe mais
  expire au bout de 7 jours, et les notifications push sont interdites. Il réglerait aussi la signature
  de Willy sur Mac (`TECH-DEBT.md`, point 14).
- **Relais publics d'iroh** : gratuits, mais prévus pour le développement et les essais, à débit limité
  (1 Mbit/s mesuré) et sans garantie. Ils suffisent pour commencer, surtout si la liaison est
  directe. Ensuite : notre propre relais (code ouvert, petit serveur à louer) ou leur offre payante.
- **Les projets doivent être sur le Mac distant.** Le code circule par git, comme aujourd'hui.
- **Distribuer l'app** à d'autres demanderait un petit serveur pour les notifications, et la validation
  de l'App Store.

## Questions ouvertes

1. iPhone, ou Android ? Android évite le compte Apple, mais change les étapes 3 et 4.
2. Quel Mac distant, et avec combien de mémoire ? Cela décide si le modèle y tourne aussi.
