import { invoke } from "@tauri-apps/api/core";

export type Provider = "ollama" | "openai";
export type PermissionMode = "manual" | "auto" | "full";

export interface Settings {
  provider: Provider;
  base_url: string;
  api_key: string;
  model: string;
  subagent_model: string;
  context_window: number;
  permission_mode: PermissionMode;
  parallel_agents: number;
  embed_model: string;
  embed_url: string;
  embed_api_key: string;
}

export interface ServerInfo {
  context_window: number | null;
  slots: number | null;
  kind: string | null;
}

export interface Project {
  id: string;
  name: string;
  path: string;
  created_at: number;
  is_git: boolean;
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
  attachments?: string[];
  is_summary?: boolean;
}

export interface StoredMessage {
  parent: string | null;
  message: Message;
}

export interface TodoItem {
  content: string;
  status: "pending" | "in_progress" | "completed";
}

export interface SessionData {
  messages: StoredMessage[];
  plan: TodoItem[];
  running: boolean;
}

export type AgentEvent =
  | { type: "turn_start" }
  | { type: "text_delta"; text: string }
  | { type: "reasoning_delta"; text: string }
  | { type: "clear_text" }
  | { type: "assistant_end" }
  | { type: "tool_call"; id: string; name: string; arguments: string }
  | { type: "tool_result"; id: string; content: string; is_error: boolean }
  | { type: "permission_request"; request_id: string; tool: string; title: string; detail: string }
  | { type: "permission_resolved"; request_id: string; allowed: boolean }
  | { type: "plan"; items: TodoItem[] }
  | { type: "usage"; prompt_tokens: number; context_window: number }
  | { type: "compacting" }
  | { type: "compacted"; summary: string; covered: number }
  | { type: "error"; message: string }
  | { type: "turn_end" };

export interface EventEnvelope {
  session_id: string;
  parent: string | null;
  event: AgentEvent;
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

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  listModels: (settings: Settings) => invoke<string[]>("list_models", { settings }),
  serverInfo: (settings: Settings) => invoke<ServerInfo>("server_info", { settings }),
  listProjects: () => invoke<Project[]>("list_projects"),
  addProject: (path: string) => invoke<Project>("add_project", { path }),
  removeProject: (id: string) => invoke<void>("remove_project", { id }),
  listSessions: (projectId: string) => invoke<Session[]>("list_sessions", { projectId }),
  createSession: (projectId: string, isolated: boolean) => invoke<Session>("create_session", { projectId, isolated }),
  compactSession: (sessionId: string) => invoke<void>("compact_session", { sessionId }),
  sessionChanges: (id: string) => invoke<Changes | null>("session_changes", { id }),
  sessionDiff: (id: string) => invoke<string>("session_diff", { id }),
  indexStatus: (projectId: string) => invoke<IndexStatus>("index_status", { projectId }),
  indexRunning: (projectId: string) => invoke<boolean>("index_running", { projectId }),
  indexProject: (projectId: string) => invoke<void>("index_project", { projectId }),
  addDocSource: (projectId: string, path: string) => invoke<void>("add_doc_source", { projectId, path }),
  removeDocSource: (projectId: string, path: string) => invoke<void>("remove_doc_source", { projectId, path }),
  searchDocs: (projectId: string, query: string) => invoke<DocHit[]>("search_docs", { projectId, query }),
  termOpen: (sessionId: string, cols: number, rows: number) => invoke<string>("term_open", { sessionId, cols, rows }),
  termWrite: (id: string, data: string) => invoke<void>("term_write", { id, data }),
  termResize: (id: string, cols: number, rows: number) => invoke<void>("term_resize", { id, cols, rows }),
  termClose: (id: string) => invoke<void>("term_close", { id }),
  deleteSession: (id: string) => invoke<void>("delete_session", { id }),
  renameSession: (id: string, title: string) => invoke<void>("rename_session", { id, title }),
  getSessionData: (id: string) => invoke<SessionData>("get_session_data", { id }),
  sendMessage: (sessionId: string, text: string, attachments: string[]) =>
    invoke<void>("send_message", { sessionId, text, attachments }),
  cancelTurn: (sessionId: string) => invoke<void>("cancel_turn", { sessionId }),
  respondPermission: (requestId: string, decision: "allow" | "always" | "deny") =>
    invoke<void>("respond_permission", { requestId, decision }),
  searchFiles: (sessionId: string, query: string) => invoke<string[]>("search_files", { sessionId, query }),
};
