import { invoke } from "@tauri-apps/api/core";

export interface ClientInfo {
  key: string;
  label: string;
  badge: string;
  installed: boolean;
  native_handoff: boolean;
  read_only: boolean;
  session_count: number;
}

export interface ProjectDto {
  index: number;
  name: string;
  path: string;
  short_path: string;
  session_count: number;
  total_bytes: number;
  total_size_label: string;
}

export interface SessionDto {
  key: string;
  id: string;
  short_id: string;
  client: string;
  client_label: string;
  project_index: number;
  project_path: string;
  title: string;
  model: string;
  branch: string;
  cwd: string;
  msgs: number;
  tools: number;
  last_ts: number;
  updated_label: string;
  size_bytes: number;
  size_label: string;
  storage_parts: string;
  arch: "current" | "stale" | "only" | "none" | string;
  ctx_pct: number;
  compactions: number;
  star: boolean;
  has_transcript: boolean;
  can_resume: boolean;
  read_only: boolean;
  subagent_count: number;
}

export interface WorkspaceDto {
  projects: ProjectDto[];
  sessions: SessionDto[];
  clients: ClientInfo[];
  archive_size_label: string;
  auto_discovered: number;
}

export interface MsgDto {
  role: string;
  role_label: string;
  kind: string;
  text: string;
  ts_label: string;
  is_handoff: boolean;
}

export interface ContextCatDto {
  label: string;
  tokens_label: string;
  pct: number;
}

export interface ContextToolDto {
  name: string;
  tokens_label: string;
  count: number;
}

export interface ContextTopDto {
  tokens_label: string;
  when: string;
  what: string;
  preview: string;
}

export interface ContextAnalysisDto {
  current_label: string;
  window_label: string;
  pct: number;
  measured: boolean;
  compactions: number;
  retained_count: number;
  cats: ContextCatDto[];
  tools: ContextToolDto[];
  top: ContextTopDto[];
  waste: string[];
  can_slim: boolean;
}

export interface HandoffPreviewDto {
  target: string;
  target_label: string;
  native_mode: boolean;
  tokens_label: string;
  turns: number;
  included: number;
  total: number;
  clipped: number;
  redactions: number;
  text: string;
}

export interface HandoffResultDto {
  target_label: string;
  summary: string;
  command: string;
  launch_error: string | null;
}

export interface SlimResultDto {
  new_id: string;
  saved_label: string;
}

export interface SearchHitDto {
  key: string;
  client: string;
  title: string;
  role_label: string;
  ts_label: string;
  snippet: string;
}

export interface EnvStatusDto {
  core_version: string;
  cli_installed: boolean;
  cli_path: string | null;
  cli_version: string | null;
  latest_version: string | null;
  needs_kernel_action: boolean;
  target_triple: string;
  clients: ClientInfo[];
}

export interface KernelInstallDto {
  version: string;
  path: string;
  path_updated: boolean;
}

export const api = {
  loadWorkspace: () => invoke<WorkspaceDto>("load_workspace"),
  discoverProjects: () => invoke<number>("discover_projects"),
  getEnvironmentStatus: (checkRemote: boolean) =>
    invoke<EnvStatusDto>("get_environment_status", { checkRemote }),
  installCliKernel: () => invoke<KernelInstallDto>("install_cli_kernel"),
  getPreview: (sessionKey: string, limit = 16) =>
    invoke<MsgDto[]>("get_preview", { sessionKey, limit }),
  getReader: (sessionKey: string, showTools: boolean) =>
    invoke<MsgDto[]>("get_reader", { sessionKey, showTools }),
  getContextAnalysis: (sessionKey: string) =>
    invoke<ContextAnalysisDto>("get_context_analysis", { sessionKey }),
  previewHandoff: (sessionKey: string, target: string) =>
    invoke<HandoffPreviewDto>("preview_handoff", { sessionKey, target }),
  executeHandoff: (sessionKey: string, target: string) =>
    invoke<HandoffResultDto>("execute_handoff", { sessionKey, target }),
  resumeSession: (sessionKey: string) =>
    invoke<string>("resume_session", { sessionKey }),
  slimSession: (sessionKey: string) =>
    invoke<SlimResultDto>("slim_session", { sessionKey }),
  toggleStar: (sessionKey: string) =>
    invoke<boolean>("toggle_star", { sessionKey }),
  renameSession: (sessionKey: string, title: string) =>
    invoke<void>("rename_session", { sessionKey, title }),
  archiveSession: (sessionKey: string) =>
    invoke<boolean>("archive_session", { sessionKey }),
  addProject: (path: string) => invoke<string>("add_project", { path }),
  searchSessions: (query: string, projectIndex: number | null) =>
    invoke<SearchHitDto[]>("search_sessions", { query, projectIndex }),
};
