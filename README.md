# Willy

**Un assistant IA qui travaille sur ton ordinateur, avec un modèle qui tourne chez toi.**

Tu lui donnes un dossier et une tâche, il s'y met : il lit tes fichiers, cherche, modifie, lance des
commandes, et te montre ce qu'il a fait. Le modèle d'IA tourne sur ta machine : tes fichiers ne
partent nulle part.

![Une session de Willy : les dossiers et leurs sessions, puis le fil de l'agent avec ses étapes, les fichiers modifiés et son plan](docs/images/session.png)

## Ce que Willy sait faire

- **Travailler dans tes projets.** Décris ce que tu veux, Willy fait un plan, s'en charge étape par
  étape et répartit le travail entre plusieurs petits agents. Tu peux le reprendre en route : un
  message envoyé pendant qu'il travaille est lu dès son étape suivante. Pas encore de dossier ?
  Pars de zéro : Willy en crée un pour la session.
- **Te demander avant de toucher à quoi que ce soit.** En mode Manuel, chaque modification te montre
  ce qui va changer avant d'être appliquée. Tu autorises ou tu refuses, d'une touche.
- **Te montrer ce qu'il a fait.** Sous chaque réponse : un résumé en tête, les fichiers modifiés et
  ceux qu'il a lus. Tout se relit avant d'être gardé.
- **Travailler à part.** Sur un projet git, une session peut avancer sur sa propre branche, sans
  toucher à ton travail en cours.
- **Naviguer et dessiner.** Il ouvre des pages web, teste ton site, et dessine des maquettes que tu
  retouches à la souris.
- **Se brancher sur tes outils.** Figma, Notion, Linear et d'autres s'ajoutent en un clic, et se
  citent avec `@` au fil de ta phrase.
- **Réunir plusieurs IA.** Tes bots, chacun avec l'IA que tu lui choisis (modèle local, serveur en
  ligne, Claude ou ChatGPT sur ton abonnement), parlent dans la même session : tu les cites avec `@`,
  ils se relisent, et un seul modifie les fichiers à la fois. Dans le salon d'un projet, ils en
  discutent avec toi et te proposent le travail à lancer, ou l'un d'eux s'en charge et te fait le
  bilan. Tu peux aussi donner la même tâche à plusieurs et garder le meilleur travail, ou changer
  le modèle d'un bot le temps d'une conversation (Opus ou Sonnet pour Claude, par exemple).

### L'Assistant (Mac Apple Silicon, macOS 14 et plus)

Un chat pour le quotidien, où Willy a **son propre ordinateur** : une machine Linux avec un bureau,
lancée par l'app. Il y installe, navigue et clique sans jamais toucher à ton Mac. Il garde une
mémoire et peut mener seul des objectifs sur plusieurs jours.

## En images

<table>
  <tr>
    <td width="50%"><img src="docs/images/permission.png" alt="Demande d'autorisation avant une modification, avec le changement proposé"></td>
    <td width="50%"><img src="docs/images/changes.png" alt="Fenêtre des modifications d'une session : fichiers changés et détail"></td>
  </tr>
  <tr>
    <td><b>Ton accord d'abord</b> : chaque modification se montre avant d'être appliquée.</td>
    <td><b>Tout se relit</b> : les fichiers changés et le détail, avant de garder le travail.</td>
  </tr>
  <tr>
    <td colspan="2" align="center"><img src="docs/images/settings.png" width="70%" alt="Réglages des modèles"><br><b>Tes modèles</b> : choisis le serveur et le modèle de chaque tâche.</td>
  </tr>
</table>

## Installer

1. Télécharge la [dernière version](https://github.com/AndyD9/Willy/releases/latest) :
   `Willy_…_aarch64.dmg` pour Mac (Apple Silicon), `Willy_…_x64-setup.exe` pour Windows,
   `Willy_…_amd64.deb` (Debian, Ubuntu) ou `Willy_…_amd64.AppImage` pour Linux.
2. Au premier lancement, ton système te prévient (l'app n'est pas signée) :
   - **Mac** : clic droit sur Willy → **Ouvrir**.
   - **Windows** : « Informations complémentaires » → **Exécuter quand même**.
   - **Linux** : rien à faire pour le `.deb` ; l'AppImage se rend d'abord exécutable
     (`chmod +x Willy_*.AppImage`).
3. Il te faut un logiciel qui fait tourner le modèle : [Ollama](https://ollama.com) ou
   [LM Studio](https://lmstudio.ai) sont les plus simples (llama.cpp et vLLM marchent aussi).
   Ouvre ensuite Willy, **Réglages → Modèles**, et choisis-le.

Willy se met à jour tout seul : quand une nouvelle version sort, il te propose de l'installer.

## Tes données restent chez toi

- Le modèle tourne sur ta machine : tes fichiers et tes conversations ne sortent pas.
- Tu choisis ce que Willy peut faire seul : tout te demander, ou le laisser modifier tes fichiers.
- Un projet récupéré ailleurs ne lance pas ses connecteurs sans ton accord, demandé une fois.
- Les agents en ligne (Claude Code, Codex…) ne travaillent que si tu les choisis. Quand l'un
  reprend une conversation du modèle local, ou qu'un bot passe sur un modèle en ligne, Willy te
  demande avant de la lui envoyer.

## Pour aller plus loin

Installation depuis les sources, réglages avancés, lancement depuis un script, pilotage depuis
Claude ou ChatGPT, fonctionnement interne et tests : voir la
[documentation complète](docs/DOCUMENTATION.md).
