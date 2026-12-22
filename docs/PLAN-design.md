# Design : la qualité dans Willy, pas dans le modèle (plan)

Plan du 16 décembre 2026, troisième version. **État** : étape 0
faite, **preuve non tenue**. **En attente** depuis le 17 décembre, à la demande de l'utilisateur : trop long
pour le moment. Reprise proposée : une deuxième preuve, plus courte (voir le résultat de l'étape 0).

**L'idée.** Un troisième espace, à côté des Sessions et de l'Assistant, qui sort des designs soignés
**quel que soit le modèle branché**. Le savoir-faire est écrit une fois, par Claude, avec la méthode
qui a servi au redesign de Willy. Il est rangé dans Willy, et n'importe quel modèle s'en sert.

**Versions écartées par l'utilisateur.** La première livrait douze styles à choisir. La deuxième
laissait le modèle local s'entraîner seul : la qualité serait restée celle du modèle.

## Ce qui a marché pour le redesign de Willy

| Dans le redesign | Dans l'espace Design |
|---|---|
| Une image de référence mêlée à l'existant | Les références servent à fabriquer la bibliothèque |
| Une maquette à valider avant de coder | Une direction montrée avant de dessiner les écrans |
| Un socle unique : couleurs, typo, rayons, par rôle | Le socle est calculé, aucune couleur écrite à la main |
| Des règles strictes : grille de 4 px, arrondis imbriqués, une couleur d'accent rare | Les mêmes règles, vérifiées par du code |
| Un rendu regardé et mesuré de nombreuses fois | Un contrôle automatique après chaque écran |
| Ton avis : « pas ouf », puis « applique-la » | Garder, refaire, retoucher |

Rien de tout ça n'est propre à un modèle, sauf le goût et le dessin des morceaux. C'est cette
part-là que Claude écrit d'avance.

## Qui fait quoi

| | Fait par | Quand |
|---|---|---|
| Dessiner les morceaux, les écrans, les directions | **Claude**, trié par toi | Avant, une fois pour toutes |
| Assembler, calculer, aligner, contrôler | **Willy**, du code | À chaque demande |
| Comprendre la demande, choisir, écrire les textes | **Le modèle branché** | À chaque demande |

**Le modèle n'écrit pas de CSS.** Il répond à des petites questions fermées : quel genre d'app, quels
écrans, lequel de ces trois morceaux, quel titre, quelles données. Willy vérifie la réponse, la
redemande si elle est fausse, et prend un choix sûr par défaut si elle l'est encore.

## La bibliothèque

- **Morceaux** : carte d'objet, barre de recherche, filtres, calendrier, prix, avis, carte
  géographique, barre d'onglets… Du HTML/CSS avec des emplacements, plusieurs variantes, tous leurs
  états.
- **Écrans** : comment ces morceaux se composent. Une liste avec filtres, une fiche, un paiement.
- **Parcours** : les écrans qu'attend une famille d'apps. Louer une voiture, une chambre ou un bateau,
  c'est la famille « réservation ».
- **Directions** : couleurs, polices, densité, rayons, ombres. Les morceaux les suivent tous, donc la
  même fiche change de visage sans être redessinée.
- **Matière** : polices et icônes libres, photos (les tiennes ou une banque libre avec le crédit),
  détourage par macOS.

Ce ne sont pas des styles à choisir dans un menu : Willy compose, et tu demandes ce que tu veux.

## « Fais-moi une app de location de voitures »

1. Le modèle reconnaît la famille « réservation » et l'objet « voiture ».
2. Willy propose les écrans : recherche, liste, fiche, dates, paiement, confirmation.
3. Willy montre une direction sur un premier écran, avec deux autres possibles. Tu valides.
4. Pour chaque écran, le modèle choisit parmi les morceaux qui conviennent et écrit le contenu :
   modèles, prix, équipements, avis.
5. Willy assemble, contrôle et corrige : texte trop long, contraste, débordement, arrondis, grille.
6. Tu gardes, tu demandes un changement, ou tu retouches sur le canevas.

**Un modèle plus fort va plus loin.** Il peut modifier librement un écran assemblé, ou dessiner un
morceau qui manque. Le contrôle repasse derrière, et la version assemblée reste disponible.

## La bibliothèque grandit

C'est ton idée d'entraînement et de mémoire, avec Claude comme professeur :

1. Quand une demande n'est pas couverte, Willy le dit et note **ce qui lui manque**.
2. Claude Code, déjà branchable dans Willy, fabrique les morceaux manquants à partir de références.
3. Ils passent le contrôle, puis **ta revue** : garder ou jeter.
4. Ce que tu gardes, retouches comprises, entre dans ta mémoire (`~/Willy/Design/memoire/`) et passe
   avant la bibliothèque livrée.

**Les références** : de vrais sites et apps, où l'on mesure les valeurs exactes, et les images que tu
apportes. Pas de collecte automatique sur Dribbble : ses conditions (section 7) l'interdisent, et son
API ne rend que tes propres shots.

Les mesures publiées vont dans ce sens : des fiches triées par des humains aident nettement les
modèles, et [un petit modèle bien équipé peut en égaler un plus gros](https://arxiv.org/abs/2602.12670).
Celles qu'un modèle écrit seul [n'apportent rien en moyenne](https://arxiv.org/abs/2605.22148).

## Ce qu'on peut promettre, et ce qu'on ne peut pas

- **Oui** : une base propre et cohérente avec n'importe quel modèle, sur ce que la bibliothèque couvre.
- **Non** : l'invention de Claude sur une demande jamais vue. Hors de la bibliothèque, on retombe au
  niveau du modèle ; Willy doit alors le dire, pas le cacher.
- **Un petit modèle** choisira moins bien et écrira des textes plus plats. Le dessin, lui, tiendra.

## Étapes

| # | Étape | Taille | Dépend de |
|---|-------|--------|-----------|
| 0 | La preuve : la famille « réservation », avec deux modèles très différents | M | — |
| 1 | La fabrique : questions fermées, assemblage, socle calculé | L | 0 |
| 2 | Le contrôle : les règles vérifiées dans la page | M | 0 |
| 3 | L'espace Design : entrée, dossier, grand canevas, conversation à côté | M | 1 |
| 4 | La matière : polices, icônes, photos, détourage | M | 1 |
| 5 | La bibliothèque : les autres familles, une par une | L | 1, 2 |
| 6 | La mémoire et le professeur : manques, Claude Code, revue | M | 3, 5 |
| 7 | Mise en scène façon Dribbble, export PNG, envoi vers Code | M | 3 |

**Premier jalon utilisable : étapes 0 à 4**, avec la seule famille « réservation ». Ensuite, chaque
famille ajoutée se livre seule : boutique, finance, suivi et santé, contenu, messagerie, productivité,
tableau de bord, site vitrine.

### Étape 0 : la preuve (M)

Claude dessine la famille « réservation » : cinq écrans mobiles, une quinzaine de morceaux, trois
directions. L'assemblage est un simple script, sans interface.

- **Trois demandes** : location de voitures, chambres d'hôtes, rendez-vous chez le coiffeur.
- **Deux modèles** : Qwen4 35B, et llama3.2, bien plus petit, déjà sur ton Mac.
- **Deux repères** : Willy tel qu'il est, et Claude à qui on fait la même demande sans bibliothèque.

Tu classes les captures sans étiquette. **On continue si** les deux modèles passent nettement devant
Willy d'aujourd'hui, si llama3.2 reste présentable, et si les trois apps n'ont pas l'air d'être la
même repeinte. Ce dernier point est le plus risqué.

#### Résultat (17 décembre 2026) : non tenu

Classement à l'aveugle par l'utilisateur, 1 = la plus réussie ; * = « présentable ».

| Série | Voitures | Chambres | Coiffeur | Rang moyen | Temps par app |
|---|---|---|---|---|---|
| Claude sans bibliothèque | 1* | 1* | 4 | 2,0 | non mesuré |
| Willy tel qu'il est (Qwen4 35B) | 2 | 2 | 3 | 2,3 | 1 h 13 à 1 h 34 |
| Bibliothèque + Qwen4 35B | 3 | 4 | 1* | 2,7 | 28 à 37 s |
| Bibliothèque + llama3.2 3B | 4 | 3 | 2 | 3,0 | 19 à 23 s |

- **Devant Willy d'aujourd'hui ?** Non : les deux séries passent devant sur le coiffeur, derrière sur
  les deux autres.
- **llama3.2 présentable ?** Jamais.
- **Trois apps différentes ?** Pas demandé à l'utilisateur ; à l'œil, la fiche et la réservation
  gardent la même construction d'une app à l'autre.

**Ce que ça apprend.**
- La vitesse et la propreté sont acquises : 0 défaut mesuré, contre 239 pour Willy et 13 pour Claude.
  Mais **le contrôle ne mesure pas la beauté** : la série la plus propre n'est pas la mieux classée.
- Hypothèse, à vérifier : il manque une **idée propre au sujet**. Les deux apps de Claude classées
  premières en ont une (panneaux de route, fenêtre à volets et carte postale). La bibliothèque réussit
  là où l'accueil est franc, aplat de couleur et sujet détouré, et perd quand il est neutre. Contre
  l'hypothèse : l'app de coiffeur de Claude a aussi une idée forte, et elle est dernière.

**Limites.** Un seul juge, trois demandes, un seul tirage par série. Willy tournait sans personne pour
approuver ses commandes. Ses chambres ont été capturées pendant ses dernières vérifications.

**Pour reprendre.** Remplacer les accueils sages par des idées fortes liées au sujet, puis refaire le
même classement sur trois sujets nouveaux. Si ça échoue aussi, abandonner cette piste. À demander
d'abord à l'utilisateur : pourquoi le coiffeur de Claude est dernier.

Le banc d'essai est dans `lab/design`, branche `design-preuve`, non commité : il n'existe que dans le
dossier `.claude/worktrees/design-preuve`.

### Ce qui existe déjà

- **Canevas, retouche à la main, captures** : inchangés, les écrans assemblés sont des cadres.
- **L'espace** : la recette de l'Assistant (projet caché, pas de changement de schéma).
- **Vérification des arguments** (`tools/args.rs`) : à compléter par un schéma imposé au serveur. Willy
  ne l'envoie pas aujourd'hui ; à vérifier sur llama.cpp et Ollama.
- **Contrôle** : il tourne dans la page, par la voie d'`inspect.js`. Ni Chrome ni modèle qui lit les
  images ne sont nécessaires, sinon « quel que soit le modèle » serait faux. La critique sur capture
  reste un plus quand le modèle voit.

## Risques

- **L'air de famille.** Trop peu de variantes, et tout se ressemble. On mise sur les directions, les
  variantes et la matière, et on le mesure dès l'étape 0.
- **Le travail de contenu est le gros du projet.** Mieux vaut une famille excellente que huit moyennes.
- **Les emplacements cassent** quand un texte est deux fois trop long : chaque morceau est essayé avec
  du contenu court, long et absent avant d'entrer.

## À trancher

1. **Première famille** : « réservation » (proposé), puisque c'est ton exemple ?
2. **Mobile d'abord** (proposé), ou web en même temps ?
