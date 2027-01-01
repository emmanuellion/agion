import { invoke, type Channel } from "@tauri-apps/api/core";
import { told } from "./i18n";
import type {
  AgentCommand,
  AgentFound,
  AgentStatus,
  ApiCredit,
  ApiProbe,
  ApiProfile,
  AppInfo,
  Attachment,
  BackupInfo,
  Compacted,
  Comparison,
  Config,
  FilePreview,
  InstalledPlugin,
  LocalAgent,
  McpAuthStatus,
  McpPrompts,
  McpResources,
  McpServer,
  McpTool,
  MeaningStatus,
  MemoryEntry,
  ModelCandidate,
  ModelPrice,
  PassageStatus,
  PathInfo,
  Plugin,
  PullDetail,
  PullList,
  PullNote,
  PullVerdict,
  ResumeAdvice,
  ScheduledTask,
  SearchHit,
  ServerStatus,
  Session,
  SessionCost,
  SessionModel,
  SessionSummary,
  Skill,
  SkillSource,
  Storage,
  SyncRoom,
  SyncSettings,
  SyncStatus,
  SyncTest,
  TaskRun,
  ToolInfo,
  UsageReport,
  UsageSummary,
  VoiceResult,
  VoiceStatus,
  WorkspaceTreeEntry,
  Quote,
} from "./types";
import { programUrl, type Program } from "./models";

export const api = {
  getConfig: () => invoke<Config>("get_config"),
  /** Brings the window back, minimised or put away while a scheduled task waits. */
  showWindow: () => invoke<void>("show_window"),
  /** A system notification, whose click opens its conversation. */
  notifyUser: (title: string, body: string, session: string) =>
    invoke<void>("notify_user", { title, body, session }),
  /** What to do when Agion is quit while conversations work. */
  answerQuit: (answer: "now" | "when_done" | "cancel") => invoke<void>("answer_quit", { answer }),
  /** Version downloaded and waiting to be installed. */
  updateReady: () => invoke<string | null>("update_ready"),
  /** Closes Agion, installs that version and opens it again. */
  installUpdate: () => invoke<void>("install_update"),
  saveConfig: (config: Config) => invoke<Config>("save_config", { config }),
  getAppInfo: () => invoke<AppInfo>("get_app_info"),
  /** `everywhere` also reads Downloads, Desktop and Documents, which macOS asks about. */
  listModels: (everywhere = false) => invoke<ModelCandidate[]>("list_models", { everywhere }),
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
  /** One folder of the workspace, the root without `path`. */
  workspaceTree: (sessionId: string | null, path?: string) =>
    invoke<WorkspaceTreeEntry[]>("workspace_tree", { path, sessionId }),
  /** Changes when the file does; null once it is gone. */
  fileStamp: (path: string, sessionId: string | null) =>
    invoke<string | null>("file_stamp", { path, sessionId }),
  /** Its text before the conversation: empty when it created it, null when unknown. */
  fileBefore: (path: string, sessionId: string) =>
    invoke<string | null>("file_before", { path, sessionId }),
  /** Files the agent changed in the conversation, the last one first. */
  changedFiles: (sessionId: string) =>
    invoke<{ path: string; at: number }[]>("changed_files", { sessionId }),
  /** Branch of the conversation's folder; null outside a git repository. */
  gitState: (sessionId: string) =>
    invoke<{ branch: string; changed: number | null } | null>("git_state", { sessionId }),
  /** `output` receives what the shell writes, then an empty block at its end. */
  terminalOpen: (sessionId: string, cols: number, rows: number, output: Channel<ArrayBuffer>) =>
    invoke<void>("terminal_open", { sessionId, cols, rows, output }),
  terminalWrite: (sessionId: string, text: string) =>
    invoke<void>("terminal_write", { sessionId, text }),
  terminalResize: (sessionId: string, cols: number, rows: number) =>
    invoke<void>("terminal_resize", { sessionId, cols, rows }),
  terminalClose: (sessionId: string) => invoke<void>("terminal_close", { sessionId }),
  agentCommands: (sessionId: string) => invoke<AgentCommand[]>("agent_commands", { sessionId }),
  stopAgentCommand: (jobId: number) => invoke<void>("stop_agent_command", { jobId }),
  voiceStatus: () => invoke<VoiceStatus>("voice_status"),
  voiceStart: () => invoke<VoiceStatus>("voice_start"),
  voiceInstall: () => invoke<void>("voice_install"),
  voiceRemove: () => invoke<void>("voice_remove"),
  /** Adds a chunk of recorded audio (base64 f32le, 16 kHz mono); `last` transcribes all of it. */
  voiceTranscribe: (session: number, chunk: string, language: string, last: boolean) =>
    invoke<VoiceResult>("voice_transcribe", { session, chunk, language, last }),
  /** A line for the journal of Agion. */
  logError: (text: string) => invoke<void>("log_error", { text }),
  voiceCancel: (session: number) => invoke<void>("voice_cancel", { session }),
  /** The agents installed on this computer, with their accounts. */
  localAgents: () => invoke<LocalAgent[]>("agent_accounts"),
  /** The account of a folder; null when the agent is not installed. */
  agentStatus: (program: Program, configDir: string) =>
    invoke<AgentStatus | null>("agent_status", { program, configDir }),
  /** The conversations started in the agents of this computer, the latest first. */
  listAgentSessions: () => invoke<AgentFound[]>("list_agent_sessions"),
  /** Goes on with one of them in Agion; the original stays as it is. */
  importAgentSession: ({ program, id, config_dir }: AgentFound) =>
    invoke<Session>("import_agent_session", { program, id, configDir: config_dir }),
  agentModels: (program: Program, configDir: string) =>
    invoke<ApiProbe>("test_api_connection", {
      baseUrl: programUrl(program),
      apiKey: "",
      headers: {},
      configDir,
    }),
  /** `refresh`: the sub-agents read the list again too. */
  testApiConnection: ({ base_url, api_key, headers, config_dir }: ApiProfile, refresh = false) =>
    invoke<ApiProbe>("test_api_connection", {
      baseUrl: base_url,
      apiKey: api_key,
      headers: headers ?? {},
      configDir: config_dir,
      refresh,
    }),
  /** Has the model of the connection answer one word; gives the time it took, in ms. */
  testApiModel: (profile: ApiProfile) => invoke<number>("test_api_model", { profile }),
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
  listOtherSkills: () => invoke<SkillSource[]>("list_other_skills"),
  importSkill: (path: string) => invoke<Skill>("import_skill", { path }),
  listPlugins: () => invoke<Plugin[]>("list_plugins"),
  installPlugin: (source: string) => invoke<InstalledPlugin>("install_plugin", { source }),
  deletePlugin: (name: string) => invoke<void>("delete_plugin", { name }),
  /** The local model offered to who has none, picked for the memory of the computer. */
  starterModel: () => invoke<{ name: string; size: number }>("starter_model"),
  /** Downloads it and gives its path; `agion://starter` tells the bytes received. */
  installStarterModel: () => invoke<string>("install_starter_model"),
  cancelStarterModel: () => invoke<void>("cancel_starter_model"),
  importModel: (path: string) => invoke<Config>("import_model", { path }),
  /** The native folder picker: the chosen folder, or null when closed. */
  pickFolder: () => invoke<string | null>("pick_folder"),
  /** The native file picker: the chosen files, empty when closed. */
  pickFile: (extensions: string[] | null = null, multiple = false) =>
    invoke<string[]>("pick_file", { extensions, multiple }),

  serverStatus: () => invoke<ServerStatus>("server_status"),
  serverLogs: (limit = 200) => invoke<string>("server_logs", { limit }),
  serverStart: () => invoke<ServerStatus>("server_start"),
  serverStop: () => invoke<ServerStatus>("server_stop"),
  serverRestart: () => invoke<ServerStatus>("server_restart"),

  /** A conversation without a title yet has the backend's: « Nouvelle conversation ». */
  listSessions: () =>
    invoke<SessionSummary[]>("list_sessions").then((sessions) =>
      sessions.map((session) => ({ ...session, title: told(session.title) })),
    ),
  createSession: (chat = false) => invoke<Session>("create_session", { chat }),
  getSession: (id: string) => invoke<Session>("get_session", { id }),
  /** With `before`, only what came before this message of the user. */
  duplicateSession: (id: string, before?: string) =>
    invoke<Session>("duplicate_session", { id, before }),
  startWorktree: (id: string) => invoke<Session>("start_worktree", { id }),
  leaveWorktree: (id: string) => invoke<Session>("leave_worktree", { id }),
  /** With `write`, each model works in its own git copy; otherwise they only answer. */
  startComparison: (
    sessionId: string | null,
    prompt: string,
    models: SessionModel[],
    write: boolean,
  ) =>
    invoke<{ id: string; errors: string[] }>("start_comparison", {
      sessionId,
      prompt,
      models,
      write,
    }),
  getComparison: (id: string) => invoke<Comparison>("get_comparison", { id }),
  /** Brings back the changes of the kept conversation and deletes the others. */
  endComparison: (id: string, keep: string | null) => invoke<void>("end_comparison", { id, keep }),
  canCompareChanges: (sessionId: string | null) =>
    invoke<boolean>("can_compare_changes", { sessionId }),
  /** Files of the project whose path holds the text. */
  findFiles: (sessionId: string, query: string) =>
    invoke<string[]>("find_files", { sessionId, query }),
  listPulls: (sessionId: string) => invoke<PullList>("list_pulls", { sessionId }),
  readPull: (sessionId: string, number: number) =>
    invoke<PullDetail>("read_pull", { sessionId, number }),
  /** Sends the branch, then gives the address of the new pull request. */
  createPull: (sessionId: string, title: string, body: string, base: string, draft: boolean) =>
    invoke<string>("create_pull", { sessionId, title, body, base, draft }),
  reviewPull: (
    sessionId: string,
    number: number,
    event: PullVerdict,
    body: string,
    notes: PullNote[],
  ) => invoke<void>("review_pull", { sessionId, number, event, body, notes }),
  deleteSession: (id: string) => invoke<void>("delete_session", { id }),
  renameSession: (id: string, title: string) => invoke<Session>("rename_session", { id, title }),
  rewindSession: (id: string, messageId: string) =>
    invoke<Session>("rewind_session", { id, messageId }),
  setSessionWorkspace: (id: string, workspace: string | null) =>
    invoke<Session>("set_session_workspace", { id, workspace }),
  setSessionModel: (id: string, choice: SessionModel) =>
    invoke<Session>("set_session_model", { id, choice }),
  setSessionGoal: (id: string, goal: string | null) =>
    invoke<Session>("set_session_goal", { id, goal }),
  /** The interface is alive: the backend reloads the window when it stops answering. */
  uiSeen: () => invoke<void>("ui_seen"),
  /** Conversations generating now, read again after the window was reloaded. */
  runningSessions: () => invoke<string[]>("running_sessions"),
  setSessionPinned: (id: string, pinned: boolean) =>
    invoke<Session>("set_session_pinned", { id, pinned }),
  setSessionKeepWarm: (id: string, keepWarm: boolean) =>
    invoke<Session>("set_session_keep_warm", { id, keepWarm }),
  setSessionColor: (id: string, color: string | null) =>
    invoke<Session>("set_session_color", { id, color }),
  setSessionCollection: (id: string, collection: string | null) =>
    invoke<Session>("set_session_collection", { id, collection }),
  /** A null name dissolves the collection; its conversations stay. */
  renameCollection: (from: string, to: string | null) =>
    invoke<void>("rename_collection", { from, to }),

  /** True when the conversation was generating: the message waits for its run's next step. */
  /** Gives the id of the message when it waits for the run in progress. */
  sendMessage: (
    sessionId: string,
    content: string,
    attachments: Attachment[] = [],
    quotes: Quote[] = [],
  ) => invoke<string | null>("send_message", { sessionId, content, attachments, quotes }),
  /** Takes back a message the run did not read yet; false when it is too late. */
  withdrawMessage: (sessionId: string, messageId: string) =>
    invoke<boolean>("withdraw_message", { sessionId, messageId }),
  addAttachments: (sessionId: string, paths: string[]) =>
    invoke<Attachment[]>("add_attachments", { sessionId, paths }),
  /** `data`: the file's bytes in base64. */
  addAttachmentData: (sessionId: string, name: string, data: string) =>
    invoke<Attachment>("add_attachment_data", { sessionId, name, data }),
  searchSessions: (query: string) => invoke<SearchHit[]>("search_sessions", { query }),
  /** The closest conversations first. None while its model is not installed. */
  searchByMeaning: (query: string) => invoke<SearchHit[]>("search_by_meaning", { query }),
  meaningStatus: () => invoke<MeaningStatus>("meaning_status"),
  meaningInstall: () => invoke<void>("meaning_install"),
  meaningRemove: () => invoke<void>("meaning_remove"),
  previewFile: (path: string, sessionId: string | null) =>
    invoke<FilePreview>("preview_file", { path, sessionId }),
  /** Asks where to put a copy of a file. Its path, or null when the user gave up. */
  saveCopy: (path: string, sessionId: string | null) =>
    invoke<string | null>("save_copy", { path, sessionId }),

  /** Address of a page to show beside the conversation: one of its files, or a site it runs. */
  livePage: (page: string, sessionId: string | null) =>
    invoke<string>("live_page", { page, sessionId }),

  listMemories: () => invoke<MemoryEntry[]>("list_memories"),
  readMemory: (name: string) => invoke<string>("read_memory", { name }),
  saveMemory: (name: string, content: string) =>
    invoke<MemoryEntry>("save_memory", { name, content }),
  deleteMemory: (name: string) => invoke<void>("delete_memory", { name }),
  regenerate: (sessionId: string) => invoke<void>("regenerate", { sessionId }),
  /** Has `model` summarise the conversation, before it takes it over. */
  compactSession: (
    sessionId: string,
    model: Config["model"],
    focus?: string,
    withoutModel?: boolean,
  ) => invoke<Compacted>("compact_session", { sessionId, model, focus, withoutModel }),
  /** None: nothing to ask, the message can go. */
  resumeAdvice: (sessionId: string) => invoke<ResumeAdvice | null>("resume_advice", { sessionId }),
  resumeDecided: (sessionId: string) => invoke<void>("resume_decided", { sessionId }),

  getPassage: () => invoke<PassageStatus>("get_passage"),
  openPassage: (sessionId: string, minutes: number, passphrase: string) =>
    invoke<PassageStatus>("open_passage", { sessionId, minutes, passphrase }),
  closePassage: () => invoke<PassageStatus>("close_passage"),

  syncStatus: () => invoke<SyncStatus>("sync_status"),
  syncKey: () => invoke<string>("sync_key"),
  syncTest: (settings: SyncSettings) => invoke<SyncTest>("sync_test", { settings }),
  /** Takes the next identity the server shows as the right one. */
  syncForget: (settings: SyncSettings) => invoke<void>("sync_forget", { settings }),
  syncNow: () => invoke<SyncStatus>("sync_now"),
  syncRoom: () => invoke<SyncRoom>("sync_room"),
  syncRestore: (id: string) => invoke<SyncRoom>("sync_restore", { id }),

  cancelRun: (sessionId: string) => invoke<void>("cancel_run", { sessionId }),
  /** `choice`: the value of the server's answer picked, when it offered some. */
  resolveApproval: (callId: string, allow: boolean, choice?: string) =>
    invoke<void>("resolve_approval", { callId, allow, choice }),

  getAuditTail: (limit = 100) => invoke<string>("get_audit_tail", { limit }),

  getStorage: () => invoke<Storage>("get_storage"),
  /** Both answer what is left on the disk. */
  emptyStorage: (part: string) => invoke<Storage>("empty_storage", { part }),
  /** macOS only: quits Agion, then everything goes to the Trash. */
  uninstall: (everything: boolean, english: boolean) =>
    invoke<void>("uninstall", { everything, english }),
  deleteModel: (path: string) => invoke<Storage>("delete_model", { path }),

  getApiUsage: (profileId: string) => invoke<UsageSummary>("get_api_usage", { profileId }),
  getUsageReport: () => invoke<UsageReport>("get_usage_report"),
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
  if (typeof error === "string") return told(error);
  if (error instanceof Error) return told(error.message);
  if (error && typeof error === "object" && "message" in error) {
    return told(String((error as { message: unknown }).message));
  }
  return told(String(error));
}
