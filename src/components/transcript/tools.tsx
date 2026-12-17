// Ce qu'on sait de chaque outil : libellé, icône, résumé d'une ligne de ses arguments.
import { Book, Bot, Eye, FileIcon, Folder, Globe, ListCheck, Pencil, Search, Terminal } from "../icons";

export function parseArgs(raw: string): Record<string, unknown> {
  try {
    const v = JSON.parse(raw);
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
}

export const str = (v: unknown) => (typeof v === "string" ? v : v == null ? "" : JSON.stringify(v));

export const TOOL_LABELS: Record<string, string> = {
  read_file: "Lecture",
  search_docs: "Documents",
  list_dir: "Dossier",
  find_files: "Recherche de fichiers",
  grep: "Recherche",
  write_file: "Écriture",
  edit_file: "Modification",
  bash: "Commande",
  todo_write: "Plan",
  task: "Sous-agent",
  skill: "Skill",
  browser_open: "Navigateur",
  browser_click: "Clic dans la page",
  browser_type: "Saisie dans la page",
  browser_look: "Regard sur la page",
  server_start: "Serveur",
  server_stop: "Arrêt du serveur",
  server_logs: "Sortie du serveur",
  canvas_frame: "Dessin d'un cadre",
  canvas_look: "Regard sur le canevas",
  canvas_remove: "Retrait d'un cadre",
  computer_look: "Regard sur l'écran",
  computer_click: "Clic à l'écran",
  computer_type: "Saisie à l'écran",
  computer_key: "Touches",
  computer_scroll: "Défilement",
  computer_drag: "Glisser à l'écran",
  objective_log: "Journal de l'objectif",
  objective_done: "Fin de l'objectif",
  schedule_wake: "Réveil programmé",
  tool_search: "Recherche d'outils",
  web_search: "Recherche sur le web",
  web_fetch: "Page web",
};

export function toolIcon(name: string) {
  switch (name) {
    case "read_file":
      return <FileIcon />;
    case "list_dir":
      return <Folder />;
    case "find_files":
    case "grep":
    case "search_docs":
      return <Search />;
    case "write_file":
    case "edit_file":
      return <Pencil />;
    case "bash":
      return <Terminal />;
    case "todo_write":
      return <ListCheck />;
    case "task":
      return <Bot />;
    case "skill":
      return <Book />;
    case "browser_open":
    case "browser_click":
    case "browser_type":
    case "browser_look":
    case "computer_look":
    case "canvas_look":
      return <Eye />;
    case "server_start":
    case "server_stop":
    case "server_logs":
    case "web_search":
    case "web_fetch":
      return <Globe />;
    default:
      return <Terminal />;
  }
}

export function toolSummary(name: string, a: Record<string, unknown>): string {
  switch (name) {
    case "read_file":
    case "write_file":
    case "edit_file":
      return str(a.path);
    case "list_dir":
      return str(a.path) || ".";
    case "find_files":
      return str(a.pattern);
    case "search_docs":
    case "tool_search":
    case "web_search":
      return str(a.query);
    case "web_fetch":
      return str(a.url);
    case "canvas_frame":
    case "canvas_look":
    case "canvas_remove":
      return str(a.id);
    case "computer_type":
      return str(a.text);
    case "computer_key":
      return str(a.keys);
    case "schedule_wake":
      return str(a.note);
    case "grep":
      return `${str(a.pattern)}${a.path ? `  dans ${str(a.path)}` : ""}`;
    case "bash":
      return str(a.command).split("\n")[0];
    case "task":
      return str(a.description);
    case "skill":
      return str(a.name);
    case "todo_write":
      return Array.isArray(a.todos) ? `${a.todos.length} tâches` : "";
    case "browser_open":
      return `${str(a.url)}${a.width ? `  en ${str(a.width)} px de large` : ""}`;
    case "browser_click":
      return str(a.target);
    case "browser_type":
      return `${str(a.target)} : ${str(a.text)}`;
    case "browser_look":
      return [a.width && `${str(a.width)} px de large`, a.scroll && `défilement ${str(a.scroll)}`, a.full_page && "page entière"].filter(Boolean).join(", ");
    case "server_start":
      return `${str(a.name) || "dev"} : ${str(a.command)}`;
    case "server_stop":
      return str(a.name);
    case "server_logs":
      return str(a.name) || "tous";
    default:
      return "";
  }
}

export function editDiff(a: Record<string, unknown>) {
  const old = str(a.old_string).split("\n").map((l) => `- ${l}`);
  const neu = str(a.new_string).split("\n").map((l) => `+ ${l}`);
  return [...old, ...neu].join("\n");
}

/** Outils dont l'argument `path` désigne un fichier ou un dossier qu'on peut ouvrir. */
export const PATH_TOOLS = new Set(["read_file", "write_file", "edit_file", "list_dir"]);

/** Outils de lecture : quand ils s'enchaînent, une seule ligne les résume. */
export const READ_TOOLS = new Set(["read_file", "list_dir", "find_files", "grep", "search_docs"]);
