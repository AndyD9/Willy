import { call } from "./backend";

export type Provider = "ollama" | "openai";
export type PermissionMode = "manual" | "auto" | "full" | "yolo";

export interface Server {
  id: string;
  name: string;
  provider: Provider;
  base_url: string;
  /** Saisie ici, jamais relue : Willy la range dans le trousseau et n'en rend que la référence (`key`). */
  api_key?: string;
  /** Où sa clé est rangée ; "" : il n'en a pas. */
  key: string;
  context_window: number;
  slots: number;
}

export interface Role {
  server: string;
  model: string;
  thinking: "" | "on" | "off";
  temperature: number | null;
  max_tokens: number | null;
  /** Contexte du modèle de ce rôle s'il diffère de celui du serveur : lu par Willy, pas un réglage. */
  context_window?: number | null;
  /** Images des outils envoyées au modèle : "" = selon ce que le serveur annonce (`vision`). */
  images: "" | "on" | "off";
  /** Le serveur annonce que ce modèle lit les images : lu par Willy, pas un réglage. */
  vision?: boolean | null;
  /** Ce modèle sait appeler des outils : le serveur le dit, sinon l'essai des réglages (`tryTools`). */
  tools?: boolean | null;
  /** Tokens que ce modèle peut écrire dans une réponse : lu par Willy, pas un réglage. */
  max_output?: number | null;
}

export type RoleName = "main" | "subagent" | "summary" | "title" | "embed";

export interface Settings {
  servers: Server[];
  roles: Record<RoleName, Role>;
  permission_mode: PermissionMode;
  parallel_agents: number;
  pin_slots: boolean;
  auto_split: boolean;
  /** Les images renvoyées par les outils (captures…) s'affichent dans le fil. */
  show_images: boolean;
  /** Finesse des images envoyées à un modèle qui les lit : "" = normale. */
  image_detail: "" | "low" | "high";
  /** Tokens ; 0 = toute la fenêtre du serveur. */
  useful_context: number;
  /** Serveur MCP local qui laisse un agent CLI piloter Willy. */
  supervise_enabled: boolean;
  /** Port de ce serveur ; DEFAULT_SUPERVISE_PORT (appId.ts) au départ. */
  supervise_port: number;
  /** Empêcher le Mac de s'endormir tant que Willy est ouvert. */
  keep_awake: boolean;
  /** Agents CLI : les préréglages, puis ceux ajoutés à la main. Un bot peut parler par l'un d'eux. */
  agents: ExternalAgent[];
  bots: Bot[];
  /** Réponses que les bots peuvent se demander entre eux après un message. */
  bot_replies: number;
  /** Superviseur d'un salon : sessions au travail en même temps, et lancements ou relances après un message. */
  overseer_sessions: number;
  overseer_launches: number;
  /** Le bot qui mène les nouvelles sessions (voir `defaultBot`, bots.ts). */
  default_bot: string;
}

/** Une voix nommée, reliée à une IA (voir src-tauri/src/bots.rs). */
export interface Bot {
  id: string;
  name: string;
  /** Couleur (`data-tint`, index.css) et pictogramme (speaker.tsx), par leur nom. */
  color: string;
  icon: string;
  /** Ce qu'il sait faire et comment il travaille, écrit pour lui. */
  card: string;
  engine: BotEngine;
  /** Retiré : il ne répond plus, mais ses réponses passées gardent son nom et son visage. */
  retired: boolean;
}

/** Un modèle (vide : celui de l'agent principal), par la boucle de Willy, ou un agent CLI des réglages. */
export type BotEngine = ({ kind: "model" } & Role) | { kind: "cli"; agent: string; model: string };

/** Un agent en ligne de commande : un bot parle par lui, ou il mène une session dans son terminal. */
export interface ExternalAgent {
  id: string;
  name: string;
  /** Programme lancé, tel qu'on le tape dans un terminal. */
  command: string;
  /** Arguments d'une nouvelle conversation ; `{session}` = id de la session Willy. */
  args: string[];
  /** Arguments pour reprendre la conversation de la session. */
  resume_args: string[];
  /** Laisser au CLI les clés d'API de l'environnement (sinon Willy les retire : abonnement, pas API). */
  keep_api_keys: boolean;
  /** Protocole de conversation dans le fil ("claude", "codex", "acp"), fixé par Willy ; vide = terminal seulement. */
  chat: string;
  /** Arguments qui lancent le CLI dans ce protocole, fixés par Willy. */
  chat_args: string[];
}

/** Un agent des réglages, et s'il est installé sur cette machine. */
export interface AgentInfo {
  id: string;
  name: string;
  found: boolean;
  /** Willy sait converser avec lui dans le fil ; sinon il n'a que son terminal. */
  chat: boolean;
  /** On peut lui choisir son modèle ; sinon il garde le sien. */
  models: boolean;
}

/** Ce que fait le CLI d'une session, deviné d'après sa sortie. */
export type AgentStatus = "working" | "waiting" | "exited";

/** Le serveur d'un rôle (vide = celui de l'agent principal). */
export function serverOf(s: Settings, role: RoleName): Server {
  const id = s.roles[role].server || s.roles.main.server;
  return s.servers.find((x) => x.id === id) ?? s.servers[0];
}

export interface McpServerStatus {
  name: string;
  scope: string;
  source: string;
  transport: string;
  /** Ce que son lancement fait (commande ou adresse, variables), à montrer avant de l'autoriser. */
  runs: string;
  state: "à autoriser" | "arrêté" | "démarrage" | "prêt" | "à connecter" | "secret manquant" | "erreur";
  /** Secrets que la configuration désigne et que ce poste n'a pas : à ressaisir. */
  missing_secrets: { id: string; label: string }[];
  /** Nombre de secrets écrits en clair dans le fichier de configuration. */
  clear_secrets: number;
  /** Willy a une connexion (OAuth) enregistrée pour ce serveur. */
  signed_in: boolean;
  /** Serveur distant : on peut s'y connecter depuis les réglages. */
  remote: boolean;
  error: string | null;
  tools: string[];
  log: string[];
}

/** Un serveur MCP tel qu'il s'écrit dans `mcpServers` : distant (adresse) ou local (commande). */
export type McpServerConfig =
  | {
      type: "http";
      url: string;
      headers?: Record<string, string>;
      /** Client OAuth créé à la main chez le service, s'il n'enregistre pas ses clients tout seul. */
      oauth?: { clientId: string; callbackPort?: number };
    }
  | { command: string; args?: string[] };

/** Secrets saisis avec un connecteur : rangés dans le trousseau, jamais dans le fichier de configuration. */
export interface McpSecrets {
  /** Jeton d'accès, envoyé dans l'en-tête Authorization. */
  token?: string;
  /** Secret du client OAuth créé à la main. */
  clientSecret?: string;
}

/** Des instructions prêtes à l'emploi (un dossier avec un `SKILL.md`) que le modèle charge à la demande. */
export interface Skill {
  /** Nom donné au modèle, et tapé après « / » dans la zone de saisie. */
  name: string;
  description: string;
  scope: "global" | "projet";
  dir: string;
}

export interface SkillsOverview {
  skills: Skill[];
  global_dir: string;
  /** Absent sans projet ouvert. */
  project_dir: string | null;
}

export interface McpOverview {
  servers: McpServerStatus[];
  /** La réponse de l'utilisateur pour les connecteurs que le projet apporte, demandée une fois par projet. */
  trust: "unanswered" | "allowed" | "refused";
  errors: string[];
  global_config: string;
  project_config: string;
  /** Adresse de retour à déclarer au service pour un client OAuth créé à la main. */
  oauth_callback: string;
}

export interface Stats {
  prompt_tokens: number | null;
  cached_tokens: number | null;
  prompt_ms: number | null;
  gen_tokens: number | null;
  gen_ms: number | null;
}

export interface ServerInfo {
  context_window: number | null;
  /** Contexte maximal du modèle, quand c'est Willy qui fixe le contexte (Ollama). */
  max_context: number | null;
  slots: number | null;
  kind: string | null;
  /** Ce modèle lit les images, et sait appeler des outils ; null : le serveur n'en dit rien. */
  vision: boolean | null;
  tools: boolean | null;
  /** Tokens qu'il peut écrire dans une réponse, au plus. */
  max_output: number | null;
  /** Dollars par million de tokens, si le serveur annonce ses prix. */
  price: { input: number; output: number } | null;
}

/** Ce qu'un bot a consommé d'un modèle dans une session, en tokens (`cached` : la part de `read` déjà en cache). */
export interface Spent {
  bot: string;
  server: string;
  model: string;
  read: number;
  cached: number;
  written: number;
}

/** Id du projet caché qui porte les conversations de l'Assistant. */
export const ASSISTANT_PROJECT = "assistant";

/** Les deux parties de Willy : l'Assistant (un chat, sa machine) et Code (tes dossiers). */
export type Space = "assistant" | "code";

export interface Project {
  id: string;
  name: string;
  path: string;
  created_at: number;
  is_git: boolean;
  /** Dossier créé par Willy pour une session commencée sans dossier : elle seule y travaille, hors de Dossiers. */
  loose: boolean;
}

/** La copie de travail d'une session isolée, restée sur le disque au retrait de son projet. */
export interface KeptCopy {
  /** Titre de la session. */
  title: string;
  path: string;
}

export interface Session {
  id: string;
  project_id: string;
  title: string;
  created_at: number;
  updated_at: number;
  worktree: string | null;
  branch: string | null;
  base: string | null;
  /** Mode d'autorisation propre à la session (sinon celui des réglages). */
  permission_mode: PermissionMode | null;
  /** Qui a piloté la session : un agent CLI, ou le superviseur du salon. */
  supervisor: string | null;
  /** L'utilisateur a repris la main sur la session. */
  supervision_off: boolean;
  /** Temps de travail de l'agent (durée des tours, sans l'attente des autorisations), en ms. */
  work_ms: number;
  /** Bot qui répond quand personne n'est cité ; null : un agent CLI mène la session dans son terminal. */
  lead: string | null;
  /** Les bots présents, celui qui la mène compris, dans l'ordre de leur arrivée. */
  bots: string[];
  /** Agent CLI sans chat qui mène la session dans son terminal, à la place des bots. */
  agent: string | null;
  /** Cet agent a déjà été lancé dans la session : le relancer reprend sa conversation. */
  agent_started: boolean;
  /** Lot de la session : les sessions lancées ensemble sur la même demande portent le même. */
  batch: string | null;
  /** Session dont celle-ci est la suite. */
  continued_from: string | null;
  /** C'est le salon du projet : on y discute avec ses bots, personne n'y modifie de fichier. */
  room: boolean;
  /** Dans un salon, le bot qui y lance des sessions sans t'attendre. */
  overseer: Overseer | null;
  /** Le salon d'où elle a été lancée, tant qu'il n'a pas été vidé. */
  asked_in: string | null;
  /** Le modèle choisi pour un bot dans cette session seulement, par id de bot. */
  models: Record<string, SessionModel>;
}

/** Le modèle d'un bot dans une session : `server` vide pour un bot qui passe par un agent CLI. */
export interface SessionModel {
  server: string;
  model: string;
}

/** Le superviseur d'un salon. */
export interface Overseer {
  bot: string;
  /** Il répond aux demandes d'accord de ses sessions à la place de l'utilisateur. */
  answers: boolean;
}

/** Une session à lancer : ce qu'il faut faire, le bot qui écrit, ceux qui relisent ensuite. */
export interface SessionPlan {
  title: string;
  task: string;
  lead: string;
  reviewers: string[];
}

/** Une session qu'un bot propose dans le salon. */
export interface Proposal extends SessionPlan {
  id: string;
  room: string;
  /** Le bot qui la propose. */
  bot: string;
  state: "open" | "launched" | "ignored";
  /** La session lancée ; null avant, et une fois supprimée. */
  session: string | null;
  /** Comment elle a fini la dernière fois ; null tant qu'elle n'a pas fini. */
  outcome: Outcome | null;
  /** Fichiers modifiés à ce moment-là, si le projet est sous git. */
  files: number | null;
}

/** Fichier ouvert dans l'éditeur. */
export interface OpenedFile {
  /** Chemin relatif au dossier de la session. */
  path: string;
  abs: string;
  text: string;
  /** Empreinte du contenu lu, à rendre à l'enregistrement. */
  version: string;
}

/** Ce que « Garder celle-ci » a fait. */
export interface Kept {
  /** Branche de la session, fusionnée… */
  branch: string;
  /** …dans cette branche du projet. */
  into: string;
  /** Les autres sessions de la comparaison. */
  others: Session[];
}

export interface ToolCall {
  id: string;
  name: string;
  arguments: string;
}

export interface Message {
  role: "system" | "user" | "assistant" | "tool";
  content: string;
  tool_calls?: ToolCall[];
  tool_call_id?: string;
  name?: string;
  is_error?: boolean;
  /** Images renvoyées par l'outil : leurs noms, à lire avec `readImage`. */
  images?: string[];
  attachments?: string[];
  is_summary?: boolean;
  /** Message du superviseur (nom de l'agent CLI). */
  origin?: string;
  /** Bot qui l'a écrit ; absent pour l'utilisateur. */
  bot?: string;
  /** Dans le salon, des nouvelles de la session lancée depuis cette proposition (voir `Block`, « report »). */
  report?: string;
}

export interface StoredMessage {
  parent: string | null;
  message: Message;
}

export interface TodoItem {
  content: string;
  status: "pending" | "in_progress" | "completed" | "skipped";
  independent?: boolean;
}

/** Fichiers d'instructions lus pour une session. */
export interface Instructions {
  /** Fichier du projet (WILLY.md, AGENTS.md ou CLAUDE.md), s'il y en a un. */
  name: string | null;
  /** Ce fichier est trop long : le modèle n'en reçoit que le début et la fin. */
  clipped: boolean;
  /** Caractères de ce fichier envoyés au modèle à chaque tour. */
  sent: number;
  /** Le fichier commun à tous les projets (~/.willy/WILLY.md) existe. */
  global: boolean;
  global_clipped: boolean;
  global_sent: number;
}

/** Un message à envoyer, ou écrit pendant un tour. */
export interface Draft {
  text: string;
  attachments: string[];
  /** Donné par l'écran qui l'affiche déjà : il le reconnaît quand le cœur l'annonce à tous. */
  sent_id?: string;
}

/** Ce que Willy règle sur le poste. */
export interface SystemStatus {
  /** Willy s'ouvre à la connexion ; null pour une version de développement. */
  open_at_login: boolean | null;
  can_keep_awake: boolean;
}

/** Un téléphone relié à ce Mac (Réglages → Téléphone). `key` : sa clé publique. */
export interface Phone {
  key: string;
  name: string;
  /** Secondes depuis 1970. */
  added: number;
  seen: number;
  linked: boolean;
}

export interface PhonesInfo {
  /** Faux tant que l'app mobile n'existe pas, sauf dans une version de développement. */
  available: boolean;
  /** Ce Mac est joignable par Internet. */
  online: boolean;
  error: string | null;
  phones: Phone[];
  /** Un QR code est valable en ce moment. */
  inviting: boolean;
  /** Un téléphone a lu le QR code et attend la réponse. `number` : celui qu'il affiche aussi. */
  asking: { key: string; name: string; number: string } | null;
}

/** De quoi ajouter un téléphone : ce que dit le QR code, son côté en carrés, et son tracé SVG. */
export interface PhoneInvite {
  link: string;
  size: number;
  path: string;
  seconds: number;
}

export interface SessionData {
  messages: StoredMessage[];
  /** Ce qui n'est pas encore en base (réponse en cours, demande d'accord…), à rejouer après `messages`. */
  live: AgentEnvelope[];
  /** Dernier événement compris dans cette lecture : seuls les suivants s'y ajoutent. */
  seq: number;
  /** Message écrit pendant le tour : le modèle local le lit à son étape suivante, un agent CLI à la fin du tour. */
  queued: Draft | null;
  plan: TodoItem[];
  /** Passages épinglés par l'utilisateur : recopiés tels quels dans chaque résumé du contexte. */
  pins: string[];
  /** Fichiers modifiés dans la session dont celle-ci est la suite. */
  carried_files: string[];
  running: boolean;
  /** Le bot dont c'est le tour. */
  bot: string | null;
  instructions: Instructions;
  usage: ContextUsage | null;
  /** Tokens consommés, bot par bot. */
  spent: Spent[];
  supervision: Supervision | null;
  /** Les sessions proposées, dans le salon. */
  proposals: Proposal[];
}

/** Agent CLI qui pilote une session ; `active` = false quand l'utilisateur a repris la main. */
export interface Supervision {
  by: string;
  active: boolean;
}

/** Serveur MCP du superviseur, tel que le montrent les réglages. */
export interface SuperviseInfo {
  enabled: boolean;
  port: number;
  running: boolean;
  error: string | null;
  token: string;
  url: string;
  /** Le programme de l'app, que les clients MCP lancent avec `mcp`. */
  exe: string;
}

export interface ContextUsage {
  prompt_tokens: number;
  context_window: number;
  system: number;
  tools: number;
  messages: number;
  summary: number;
  threshold: number;
  estimated: boolean;
}

export type AgentEvent =
  | { type: "turn_start" }
  /** Les bots qui répondront après celui-ci, et combien de réponses ils se sont demandées (au plus `max`). */
  | { type: "round"; queue: string[]; used: number; max: number }
  | { type: "text_delta"; text: string }
  | { type: "reasoning_delta"; text: string }
  | { type: "clear_text" }
  | { type: "assistant_end" }
  | { type: "tool_call"; id: string; name: string; arguments: string }
  | { type: "tool_result"; id: string; content: string; is_error: boolean; images?: string[] }
  /**
   * `call` : l'appel d'outil sous lequel la montrer. `ordinary` : la modification d'un fichier ordinaire du
   * projet ; le téléphone demande Face ID pour tout le reste.
   */
  | { type: "permission_request"; request_id: string; call?: string; tool: string; title: string; detail: string; ordinary?: boolean }
  | { type: "permission_resolved"; request_id: string; allowed: boolean }
  /** Un message vient d'être enregistré ; `origin` : d'un superviseur ou d'un réveil, pas de l'utilisateur. */
  | { type: "user_message"; text: string; attachments?: string[]; images?: string[]; origin?: string; sent_id?: string }
  | { type: "queued"; message: Draft | null }
  | { type: "supervision"; by: string; active: boolean }
  /** Une session proposée dans le salon est nouvelle, ou a changé. */
  | { type: "proposal"; proposal: Proposal }
  /** Des nouvelles de la session lancée depuis cette proposition. */
  | { type: "report"; proposal: string; text: string }
  | { type: "plan"; items: TodoItem[] }
  | { type: "usage"; usage: ContextUsage }
  | { type: "stats"; stats: Stats }
  | { type: "spent"; spent: Spent[] }
  | { type: "prompt_progress"; processed: number; total: number; cache: number }
  | { type: "title"; title: string }
  | { type: "compacting" }
  | { type: "compacted"; summary: string; covered: number }
  | { type: "error"; message: string }
  | { type: "notice"; message: string }
  /** `next` : un autre tour suit aussitôt. */
  | { type: "turn_end"; outcome: Outcome; next: boolean };

/** Comment un tour s'est terminé. */
export type Outcome = "done" | "failed" | "stopped";

export interface AgentEnvelope {
  session_id: string;
  parent: string | null;
  /** Bot dont c'est le tour ; absent hors d'un tour. */
  bot?: string;
  event: AgentEvent;
}

/** Un événement diffusé par le cœur, avec son numéro (croissant, toutes sessions confondues). */
export interface EventEnvelope extends AgentEnvelope {
  seq: number;
}

export interface IndexStatus {
  files: number;
  chunks: number;
  embedded: number;
  errors: number;
  indexed_at: number | null;
  sources: string[];
  embed_error: string | null;
}

export interface IndexProgress {
  project_id: string;
  phase: string; // scan | read | embed | done | error:…
  done: number;
  total: number;
  current: string | null;
}

export interface DocHit {
  path: string;
  chunk: number;
  text: string;
  via: string;
}

export interface FileChange {
  path: string;
  status: string;
  added: number;
  removed: number;
}

export interface Changes {
  branch: string;
  base: string;
  commits: number;
  files: FileChange[];
}

/** Un serveur lancé par l'agent (`server_start`), qui tourne à côté de la session. */
export interface DevServer {
  name: string;
  command: string;
  /** Adresse qu'il sert ; null tant qu'elle n'est pas trouvée. */
  url: string | null;
  /** Comment il s'est arrêté ; null s'il tourne. */
  exit: string | null;
}

/** Un cadre d'un canevas de design : une page HTML posée sur le plan. */
export interface CanvasFrame {
  id: string;
  title: string;
  x: number;
  y: number;
  width: number;
  height: number;
  /** Date de modification de son fichier (ms) : la page se recharge quand elle change. */
  version: number;
}

export interface CanvasOverview {
  /** Les cadres de la session sont servis à `<base_url>/<canevas>/<cadre>.html`. */
  base_url: string;
  /** `error` : sa description ne se lit pas, ses cadres manquent. */
  canvases: { name: string; frames: CanvasFrame[]; error: string | null }[];
}

export const api = {
  getSettings: () => call<Settings>("get_settings"),
  saveSettings: (settings: Settings) => call<void>("save_settings", { settings }),
  listModels: (server: Server) => call<string[]>("list_models", { server }),
  /** `model` : le modèle dont on veut le contexte (LM Studio, Ollama) ; sans lui, le modèle chargé. */
  serverInfo: (server: Server, model?: string) => call<ServerInfo>("server_info", { server, model }),
  /** Pose une vraie question à ce modèle, pour savoir s'il appelle des outils. */
  tryTools: (server: Server, model: string) => call<boolean>("try_tools", { server, model }),
  listProjects: () => call<Project[]>("list_projects"),
  /** Projet caché des conversations de l'Assistant, créé au premier appel. */
  assistantProject: () => call<Project>("assistant_project"),
  addProject: (path: string) => call<Project>("add_project", { path }),
  /** Renvoie les copies de sessions isolées restées sur le disque : elles ont encore du travail à elles. */
  removeProject: (id: string) => call<KeptCopy[]>("remove_project", { id }),
  /** Range une session sans dossier dans Dossiers, sous son titre : son dossier ne bouge pas. */
  keepLooseProject: (id: string) => call<Project>("keep_loose_project", { id }),
  listSessions: (projectId: string) => call<Session[]>("list_sessions", { projectId }),
  /** `bot` : la session est menée par ce bot au lieu du bot par défaut. */
  createSession: (projectId: string, isolated: boolean, bot: string | null = null) =>
    call<Session>("create_session", { projectId, isolated, bot }),
  /** Une session sans dossier : Willy lui en crée un dans ~/Willy/Sessions. `bot` : comme pour `createSession`. */
  createLooseSession: (bot: string | null = null) => call<Session>("create_loose_session", { bot }),
  /** Le salon du projet, créé à sa première ouverture avec tous les bots prêts à répondre. */
  openRoom: (projectId: string) => call<Session>("open_room", { projectId }),
  /** Lance la session proposée ; `plan` : telle qu'on l'a retouchée. */
  launchProposal: (id: string, plan: SessionPlan | null) => call<Session>("launch_proposal", { id, plan }),
  ignoreProposal: (id: string) => call<Proposal>("ignore_proposal", { id }),
  /** Nomme le superviseur du salon ; null : plus aucun. Ses sessions en cours ne sont plus pilotées. */
  setOverseer: (roomId: string, overseer: Overseer | null) => call<Session>("set_overseer", { roomId, overseer }),
  listAgents: () => call<AgentInfo[]>("list_agents"),
  /** Ce bot mène désormais la session, entre deux tours ; il y entre s'il n'y était pas. */
  setSessionLead: (id: string, bot: string) => call<Session>("set_session_lead", { id, bot }),
  /** Ce bot entre dans la session (même pendant un tour) ; il la quitte, entre deux tours. */
  inviteBot: (id: string, bot: string) => call<Session>("invite_bot", { id, bot }),
  dismissBot: (id: string, bot: string) => call<Session>("dismiss_bot", { id, bot }),
  /** Le modèle de ce bot dans cette session seulement ; null : celui de ses réglages. Entre deux tours. */
  setSessionModel: (id: string, bot: string, model: SessionModel | null) => call<Session>("set_session_model", { id, bot, model }),
  /** Les modèles qu'on peut demander à cet agent CLI ; vide s'il ne laisse pas choisir. */
  agentModels: (agent: string) => call<string[]>("agent_models", { agent }),
  /** Confie une session encore vide à un agent CLI qui n'a que son terminal. */
  setSessionAgent: (id: string, agent: string) => call<Session>("set_session_agent", { id, agent }),
  /** Le CLI en route dans la session : son terminal et sa sortie récente (base64), ou null. */
  agentAttach: (sessionId: string) =>
    call<{ id: string; replay: string; status: AgentStatus } | null>("agent_attach", { sessionId }),
  /**
   * Lance le CLI de ce bot (ou l'agent en terminal de la session : null) et renvoie l'id de son
   * terminal. `resume` : reprendre sa conversation.
   */
  agentOpen: (sessionId: string, bot: string | null, cols: number, rows: number, resume: boolean) =>
    call<string>("agent_open", { sessionId, bot, cols, rows, resume }),
  /** Arrête le CLI qui tourne dans le terminal de la session. */
  agentClose: (sessionId: string) => call<void>("agent_close", { sessionId }),
  compactSession: (sessionId: string) => call<void>("compact_session", { sessionId }),
  planTask: (sessionId: string, message: Draft) => call<void>("plan_task", { sessionId, message }),
  skipStep: (sessionId: string, index: number) => call<void>("skip_step", { sessionId, index }),
  mcpStatus: (projectId: string, start: boolean) => call<McpOverview>("mcp_status", { projectId, start }),
  /** Autorise (et lance) ou refuse (et arrête) les connecteurs que le projet apporte. */
  mcpTrust: (projectId: string, allow: boolean) => call<McpOverview>("mcp_trust", { projectId, allow }),
  mcpRestart: (projectId: string) => call<McpOverview>("mcp_restart", { projectId }),
  mcpConfigFile: (projectId: string | null) => call<string>("mcp_config_file", { projectId }),
  /** Ajoute un connecteur : pour tous les projets (`global`), ou dans le `.mcp.json` de celui-ci. */
  mcpAdd: (projectId: string, global: boolean, name: string, server: McpServerConfig, secrets: McpSecrets = {}) =>
    call<McpOverview>("mcp_add", { projectId, global, name, server, ...secrets }),
  mcpRemove: (projectId: string, name: string) => call<McpOverview>("mcp_remove", { projectId, name }),
  /** Ouvre le navigateur et attend que la connexion aboutisse, soit refusée ou annulée. */
  mcpLogin: (projectId: string, name: string) => call<McpOverview>("mcp_login", { projectId, name }),
  mcpLoginCancel: () => call<void>("mcp_login_cancel"),
  mcpLogout: (projectId: string, name: string) => call<McpOverview>("mcp_logout", { projectId, name }),
  /** Saisit sur ce poste un secret que la configuration du connecteur désigne. */
  mcpSetSecret: (projectId: string, name: string, id: string, value: string) =>
    call<McpOverview>("mcp_set_secret", { projectId, name, id, value }),
  /** Déplace dans le trousseau les secrets écrits en clair dans la configuration du connecteur. */
  mcpProtect: (projectId: string, name: string) => call<McpOverview>("mcp_protect", { projectId, name }),
  skillsList: (projectId: string | null) => call<SkillsOverview>("skills_list", { projectId }),
  /** Crée un skill à compléter ; renvoie le chemin de son `SKILL.md`. */
  skillCreate: (projectId: string | null, global: boolean, name: string, description: string) =>
    call<string>("skill_create", { projectId, global, name, description }),
  /** Copie un skill existant ; renvoie le dossier créé. */
  skillImport: (projectId: string | null, global: boolean, path: string) =>
    call<string>("skill_import", { projectId, global, path }),
  skillRemove: (projectId: string | null, dir: string) => call<void>("skill_remove", { projectId, dir }),
  sessionChanges: (id: string) => call<Changes | null>("session_changes", { id }),
  /** Lance la même demande chez plusieurs bots, une session isolée par bot. */
  launchBatch: (projectId: string, bots: string[], message: Draft) =>
    call<Session[]>("launch_batch", { projectId, bots, message }),
  /** Fusionne la branche d'une session isolée dans la branche courante du projet. */
  keepSession: (id: string) => call<Kept>("keep_session", { id }),
  sessionDiff: (id: string) => call<string>("session_diff", { id }),
  indexStatus: (projectId: string) => call<IndexStatus>("index_status", { projectId }),
  indexRunning: (projectId: string) => call<boolean>("index_running", { projectId }),
  indexProject: (projectId: string) => call<void>("index_project", { projectId }),
  addDocSource: (projectId: string, path: string) => call<void>("add_doc_source", { projectId, path }),
  removeDocSource: (projectId: string, path: string) => call<void>("remove_doc_source", { projectId, path }),
  searchDocs: (projectId: string, query: string) => call<DocHit[]>("search_docs", { projectId, query }),
  canvasList: (sessionId: string) => call<CanvasOverview>("canvas_list", { sessionId }),
  /** Enregistre un cadre retouché, s'il est encore à la version `base` ; renvoie sa nouvelle version. */
  canvasSave: (sessionId: string, canvas: string, id: string, html: string, base: number) =>
    call<number>("canvas_save", { sessionId, canvas, id, html, base }),
  /** Enregistre la place d'un cadre que l'utilisateur a déplacé ou redimensionné. */
  canvasPlace: (sessionId: string, canvas: string, id: string, place: { x: number; y: number; width: number; height: number }) =>
    call<void>("canvas_place", { sessionId, canvas, id, place }),
  listServers: (sessionId: string) => call<DevServer[]>("list_servers", { sessionId }),
  /** Arrête un serveur de la session (ou retire de la liste un serveur déjà arrêté). */
  stopServer: (sessionId: string, name: string) => call<void>("stop_server", { sessionId, name }),
  termOpen: (sessionId: string, cols: number, rows: number) => call<string>("term_open", { sessionId, cols, rows }),
  termWrite: (id: string, data: string) => call<void>("term_write", { id, data }),
  termResize: (id: string, cols: number, rows: number) => call<void>("term_resize", { id, cols, rows }),
  termClose: (id: string) => call<void>("term_close", { id }),
  deleteSession: (id: string) => call<void>("delete_session", { id }),
  /** Octets d'une image renvoyée par un outil de la session. */
  readImage: (sessionId: string, name: string) => call<ArrayBuffer>("read_image", { sessionId, name }),
  renameSession: (id: string, title: string) => call<void>("rename_session", { id, title }),
  /** Change le mode d'une session ; il devient aussi celui des prochaines. */
  setSessionMode: (id: string, mode: PermissionMode) => call<void>("set_session_mode", { id, mode }),
  getSessionData: (id: string) => call<SessionData>("get_session_data", { id }),
  /** Sessions où un tour est en cours, ouvertes ici ou non. */
  runningSessions: () => call<string[]>("running_sessions"),
  /** Envoie un message. false : un tour est en cours, le message attend (voir `SessionData.queued`). */
  sendMessage: (sessionId: string, message: Draft) => call<boolean>("send_message", { sessionId, message }),
  /** Retire le message en attente. */
  cancelQueued: (sessionId: string) => call<void>("cancel_queued", { sessionId }),
  /**
   * Retire un message de l'utilisateur et la suite, s'il a bien le texte `expected`.
   * `back` : combien de messages de l'utilisateur sauter en partant du dernier (0 = le dernier).
   * `restore` : les fichiers écrits par l'agent depuis reviennent à leur état d'avant.
   */
  rewindSession: (sessionId: string, expected: string, back = 0, restore = false) =>
    call<{ text: string; attachments: string[]; restored: string[]; not_restored: string[] } | null>("rewind_session", {
      sessionId,
      expected,
      back,
      restore,
    }),
  /** Ce que restaurer les fichiers changerait : un diff unifié, de l'état actuel vers l'état restauré. */
  restorePreview: (sessionId: string, expected: string, back: number) =>
    call<string>("restore_preview", { sessionId, expected, back }),
  /** Session neuve qui reprend la conversation jusqu'à ce message, lui non compris ; l'original reste entier. */
  forkSession: (sessionId: string, expected: string, back: number) =>
    call<{ session: Session; text: string; attachments: string[] }>("fork_session", { sessionId, expected, back }),
  /** Texte du dernier résumé de la session, sans ce que Willy y ajoute. */
  summaryText: (sessionId: string) => call<string | null>("summary_text", { sessionId }),
  editSummary: (sessionId: string, text: string) => call<void>("edit_summary", { sessionId, text }),
  /** Sessions dont un message contient tous les mots cherchés, avec le passage trouvé. */
  searchMessages: (query: string) =>
    call<{ session_id: string; snippet: string; by_user: boolean }[]>("search_messages", { query }),
  /** Fichiers que Willy peut remettre dans leur état d'avant si la conversation reprend à ce message. */
  restorableFiles: (sessionId: string, expected: string, back: number) =>
    call<string[]>("restorable_files", { sessionId, expected, back }),
  /** Résume la session et ouvre sa suite dans une session neuve (null : le résumé a échoué, l'erreur est dans le fil). */
  continueSession: (sessionId: string) => call<Session | null>("continue_session", { sessionId }),
  /** Épingle un passage ; renvoie la liste à jour. */
  addPin: (sessionId: string, text: string) => call<string[]>("add_pin", { sessionId, text }),
  removePin: (sessionId: string, index: number) => call<string[]>("remove_pin", { sessionId, index }),
  cancelTurn: (sessionId: string) => call<void>("cancel_turn", { sessionId }),
  respondPermission: (requestId: string, decision: "allow" | "always" | "deny") =>
    call<void>("respond_permission", { requestId, decision }),
  searchFiles: (sessionId: string, query: string) => call<string[]>("search_files", { sessionId, query }),
  /** Fichiers à ouvrir dans l'éditeur : comme `searchFiles`, sans les dossiers, avec les fichiers que git ignore (.env). */
  findFiles: (sessionId: string, query: string) => call<string[]>("find_files", { sessionId, query }),
  /** Ouvre un fichier texte du dossier de la session (chemin relatif ou absolu). */
  openFile: (sessionId: string, path: string) => call<OpenedFile>("open_file", { sessionId, path }),
  /** Enregistre et renvoie la nouvelle empreinte ; null, sans rien écrire, si le fichier a changé depuis sa lecture (sauf `force`). */
  saveFile: (sessionId: string, path: string, text: string, version: string, force: boolean) =>
    call<string | null>("save_file", { sessionId, path, text, version, force }),
  /**
   * Ouvre le fichier d'instructions de la session, ou celui de tous les projets (`global`), créé
   * s'il manque. Renvoie l'état des deux fichiers.
   */
  openInstructions: (sessionId: string, global: boolean) => call<Instructions>("open_instructions", { sessionId, global }),
  instructionsState: (sessionId: string) => call<Instructions>("instructions_state", { sessionId }),
  superviseInfo: () => call<SuperviseInfo>("supervise_info"),
  /** Nouveau jeton : les agents CLI déjà configurés devront reprendre la commande. */
  superviseNewToken: () => call<SuperviseInfo>("supervise_new_token"),
  /** `active` = false : reprendre la main sur la session ; true : la rendre au superviseur. */
  setSupervision: (sessionId: string, active: boolean) => call<void>("set_supervision", { sessionId, active }),
  systemStatus: () => call<SystemStatus>("system_status"),
  setOpenAtLogin: (on: boolean) => call<void>("set_open_at_login", { on }),
  phonesInfo: () => call<PhonesInfo>("phones_info"),
  phoneInvite: () => call<PhoneInvite>("phone_invite"),
  phoneInviteCancel: () => call<void>("phone_invite_cancel"),
  phoneAnswer: (key: string, accept: boolean) => call<void>("phone_answer", { key, accept }),
  phoneRemove: (key: string) => call<void>("phone_remove", { key }),
};
