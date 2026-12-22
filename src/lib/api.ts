import { invoke } from "@tauri-apps/api/core";
import type {
  ApiCredit,
  ApiProbe,
  ApiProfile,
  AppInfo,
  Attachment,
  BackupInfo,
  Config,
  FilePreview,
  McpAuthStatus,
  McpPrompts,
  McpResources,
  McpServer,
  McpTool,
  MemoryEntry,
  ModelCandidate,
  ModelPrice,
  PathInfo,
  ScheduledTask,
  SearchHit,
  ServerStatus,
  Session,
  SessionCost,
  SessionSummary,
  Plugin,
  InstalledPlugin,
  Skill,
  TaskRun,
  ToolInfo,
  UsageSummary,
  WorkspaceTreeEntry,
} from "./types";

export const api = {
  getConfig: () => invoke<Config>("get_config"),
  /** Brings the window back, minimised or put away while a scheduled task waits. */
  showWindow: () => invoke<void>("show_window"),
  /** Version downloaded and waiting to be installed. */
  updateReady: () => invoke<string | null>("update_ready"),
  /** Closes Agion, installs that version and opens it again. */
  installUpdate: () => invoke<void>("install_update"),
  saveConfig: (config: Config) => invoke<Config>("save_config", { config }),
  getAppInfo: () => invoke<AppInfo>("get_app_info"),
  listModels: () => invoke<ModelCandidate[]>("list_models"),
  localPathInfo: (path: string, sessionId: string | null) =>
    invoke<PathInfo>("local_path_info", { path, sessionId }),
  openLocalPath: (path: string, sessionId: string | null, force = false) =>
    invoke<void>("open_local_path", { path, force, sessionId }),
  readPreview: (path: string) => invoke<string>("read_preview", { path }),
  undoLast: () => invoke<string>("undo_last"),
  listBackups: () => invoke<BackupInfo[]>("list_backups"),
  undoBackup: (id: string) => invoke<string>("undo_backup", { id }),
  /** Last start of each scheduled task, by task id. */
  getTaskRuns: () => invoke<Record<string, TaskRun>>("get_task_runs"),
  /** Starts the task now, as the form has it; gives the id of its conversation. */
  runTaskNow: (task: ScheduledTask) => invoke<string>("run_task_now", { task }),
  workspaceTree: (sessionId: string | null, path?: string, depth = 2) =>
    invoke<WorkspaceTreeEntry[]>("workspace_tree", { path, depth, sessionId }),
  testApiConnection: ({ base_url, api_key, headers }: ApiProfile) =>
    invoke<ApiProbe>("test_api_connection", {
      baseUrl: base_url,
      apiKey: api_key,
      headers: headers ?? {},
    }),
  listTools: () => invoke<ToolInfo[]>("list_tools"),
  mcpListTools: (server: McpServer) => invoke<McpTool[]>("mcp_list_tools", { server }),
  /** Starts the MCP servers not running yet. */
  mcpListPrompts: () => invoke<McpPrompts>("mcp_list_prompts"),
  mcpGetPrompt: (server: string, name: string, args: Record<string, string>) =>
    invoke<string>("mcp_get_prompt", { server, name, arguments: args }),
  mcpListResources: () => invoke<McpResources>("mcp_list_resources"),
  /** A resource as a file: its name, and its content in base64. */
  mcpReadResource: (server: string, uri: string, title: string) =>
    invoke<{ name: string; data: string }>("mcp_read_resource", { server, uri, title }),
  mcpConnect: (server: McpServer) => invoke<McpAuthStatus>("mcp_connect", { server }),
  mcpDisconnect: (server: McpServer) => invoke<void>("mcp_disconnect", { server }),
  mcpAuthStatus: (servers: McpServer[]) =>
    invoke<Record<string, McpAuthStatus>>("mcp_auth_status", { servers }),
  listSkills: () => invoke<Skill[]>("list_skills"),
  saveSkill: (skill: Skill) => invoke<Skill>("save_skill", { skill }),
  deleteSkill: (id: string) => invoke<void>("delete_skill", { id }),
  listPlugins: () => invoke<Plugin[]>("list_plugins"),
  installPlugin: (source: string) => invoke<InstalledPlugin>("install_plugin", { source }),
  deletePlugin: (name: string) => invoke<void>("delete_plugin", { name }),
  importModel: (path: string) => invoke<Config>("import_model", { path }),

  serverStatus: () => invoke<ServerStatus>("server_status"),
  serverLogs: (limit = 200) => invoke<string>("server_logs", { limit }),
  serverStart: () => invoke<ServerStatus>("server_start"),
  serverStop: () => invoke<ServerStatus>("server_stop"),
  serverRestart: () => invoke<ServerStatus>("server_restart"),

  listSessions: () => invoke<SessionSummary[]>("list_sessions"),
  createSession: () => invoke<Session>("create_session"),
  getSession: (id: string) => invoke<Session>("get_session", { id }),
  deleteSession: (id: string) => invoke<void>("delete_session", { id }),
  renameSession: (id: string, title: string) => invoke<Session>("rename_session", { id, title }),
  setSessionWorkspace: (id: string, workspace: string | null) =>
    invoke<Session>("set_session_workspace", { id, workspace }),
  setSessionPinned: (id: string, pinned: boolean) =>
    invoke<Session>("set_session_pinned", { id, pinned }),
  setSessionCollection: (id: string, collection: string | null) =>
    invoke<Session>("set_session_collection", { id, collection }),
  /** A null name dissolves the collection; its conversations stay. */
  renameCollection: (from: string, to: string | null) =>
    invoke<void>("rename_collection", { from, to }),

  /** True when the conversation was generating: the message waits for its run's next step. */
  sendMessage: (sessionId: string, content: string, attachments: Attachment[] = []) =>
    invoke<boolean>("send_message", { sessionId, content, attachments }),
  addAttachments: (sessionId: string, paths: string[]) =>
    invoke<Attachment[]>("add_attachments", { sessionId, paths }),
  /** `data`: the file's bytes in base64. */
  addAttachmentData: (sessionId: string, name: string, data: string) =>
    invoke<Attachment>("add_attachment_data", { sessionId, name, data }),
  searchSessions: (query: string) => invoke<SearchHit[]>("search_sessions", { query }),
  previewFile: (path: string, sessionId: string | null) =>
    invoke<FilePreview>("preview_file", { path, sessionId }),

  listMemories: () => invoke<MemoryEntry[]>("list_memories"),
  readMemory: (name: string) => invoke<string>("read_memory", { name }),
  saveMemory: (name: string, content: string) =>
    invoke<MemoryEntry>("save_memory", { name, content }),
  deleteMemory: (name: string) => invoke<void>("delete_memory", { name }),
  regenerate: (sessionId: string) => invoke<void>("regenerate", { sessionId }),
  cancelRun: (sessionId: string) => invoke<void>("cancel_run", { sessionId }),
  /** `choice`: the value of the server's answer picked, when it offered some. */
  resolveApproval: (callId: string, allow: boolean, choice?: string) =>
    invoke<void>("resolve_approval", { callId, allow, choice }),

  getAuditTail: (limit = 100) => invoke<string>("get_audit_tail", { limit }),

  getApiUsage: (profileId: string) => invoke<UsageSummary>("get_api_usage", { profileId }),
  /** `spent`: what the service says was spent so far, when it tells. */
  setCreditReference: (profileId: string, amount: number, currency: string, spent: number | null) =>
    invoke<UsageSummary>("set_credit_reference", { profileId, amount, currency, spent }),
  clearCreditReference: (profileId: string) =>
    invoke<UsageSummary>("clear_credit_reference", { profileId }),
  /** A null price forgets the one of this model. `currency`: the one the prices are in. */
  setModelPrice: (profileId: string, model: string, price: ModelPrice | null, currency: string) =>
    invoke<UsageSummary>("set_model_price", { profileId, model, price, currency }),
  /** A null amount goes back to the default threshold. */
  setCreditAlert: (profileId: string, amount: number | null) =>
    invoke<UsageSummary>("set_credit_alert", { profileId, amount }),
  getSessionCost: (sessionId: string) => invoke<SessionCost>("get_session_cost", { sessionId }),
  /** Null when the service has no address that tells its credit. */
  fetchApiCredit: (baseUrl: string, apiKey: string) =>
    invoke<ApiCredit | null>("fetch_api_credit", { baseUrl, apiKey }),
};

export function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  if (error && typeof error === "object" && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}
