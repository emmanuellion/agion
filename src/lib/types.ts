export type Risk = "read" | "network" | "write" | "destructive" | "shell";
export type ApprovalMode = "always_ask" | "auto_safe" | "auto_all";
/** A call the user no longer wants to be asked about, as the backend words it. */
export interface AllowRule {
  tool: string;
  target: string;
  /** Folder it holds in; empty for anywhere. */
  folder: string;
  label: string;
}
export type ReasoningEffort = "none" | "low" | "medium" | "high";
export type WebProvider = "duckduckgo" | "brave" | "tavily" | "searxng";
export type Theme = "system" | "dark" | "light";

export interface ServerConfig {
  port: number;
  ctx: number;
  gpu_layers: number;
  threads: number;
  parallel: number;
  flash_attn: boolean;
  no_repack: boolean;
  lazy_mode: boolean;
  kv_cache_type: string;
  auto_start: boolean;
  extra_args: string[];
  /** Vision projector (.gguf): lets the local model read images. */
  mmproj: string;
  startup_timeout_secs: number;
  /** Minutes without use after which the model is unloaded; 0 keeps it loaded. */
  idle_unload_minutes: number;
  /** Steps per message for the bundled model; 0 = 100, as any local model. */
  max_steps: number;
  /** Answer length for the bundled model; 0 = a quarter of the context. */
  max_tokens: number;
}

interface AgentConfig {
  workspace: string;
  approval_mode: ApprovalMode;
  /** Answers « Toujours autoriser ». */
  always_allow: AllowRule[];
  max_steps: number;
  temperature: number;
  top_p: number;
  max_tokens: number;
  reasoning_effort: ReasoningEffort;
  shell_enabled: boolean;
  sandbox_enabled: boolean;
  structured_tools: boolean;
  plan_mode: boolean;
  python_enabled: boolean;
  allow_outside_workspace: boolean;
  extra_allowed_paths: string[];
  subagents_enabled: boolean;
  enabled_skills: string[];
  preserve_reasoning: boolean;
  max_tool_output_chars: number;
  /** Added to every conversation: who the user is, how to answer. */
  custom_instructions: string;
}

/** Settings of a collection used as a project, keyed by its name. */
export interface ProjectConfig {
  name: string;
  instructions: string;
  /** Default folder of its conversations; empty uses the settings' workspace. */
  workspace: string;
}

/** A file joined to a message, copied next to the conversation. */
export interface Attachment {
  name: string;
  path: string;
  size: number;
  image: boolean;
}

export interface SearchHit {
  id: string;
  snippet: string;
}

/** Tokens of the calls an API connection made with one model. */
export interface UsageCounters {
  requests: number;
  /** Prompt tokens the service processed. */
  input: number;
  /** Prompt tokens it read from its cache, usually billed less. */
  cached: number;
  output: number;
}

/** Price of a model per million tokens, in the currency of the credit. */
export interface ModelPrice {
  input: number;
  /** Null: cached tokens cost the same as the others. */
  cached: number | null;
  output: number;
}

/** A balance the user read at the service, and when. */
interface CreditReference {
  amount: number;
  currency: string;
  at: number;
  /** What the service itself said was spent at that moment, when it tells. */
  spent: number | null;
}

export interface ModelUsage {
  model: string;
  today: UsageCounters;
  /** The last 30 days, today included. */
  month: UsageCounters;
  total: UsageCounters;
  /** Since the balance was entered; null without one. */
  since_reference: UsageCounters | null;
  price: ModelPrice | null;
}

export interface UsageSummary {
  models: ModelUsage[];
  reference: CreditReference | null;
  /** Credit under which the user is warned; null uses the default. */
  alert_below?: number | null;
}

/** One file operation of the agent that was saved before it ran. */
export interface BackupInfo {
  id: string;
  label: string;
  created_at: number;
  /** Already undone. */
  restored: boolean;
  /** False when its files were too large to save: nothing to go back to. */
  undoable: boolean;
  paths: string[];
  /** Later operations, not undone, on the same files. */
  later: string[];
}

/** What a conversation cost, at the prices set for its connections. */
export interface SessionCost {
  /** One sum per currency: connections may be billed in different ones. */
  amounts: Array<{ currency: string; amount: number }>;
  /** Models it used that have no price: left out of the sums. */
  unpriced: string[];
  /** False when no call of this conversation was counted. */
  counted: boolean;
}

/** What a service says about the account behind a key. */
export interface ApiCredit {
  /** Money left; null when the service only tells what was spent. */
  remaining: number | null;
  currency: string;
  spent: number | null;
  source: string;
}

export interface MemoryEntry {
  name: string;
  title: string;
  size: number;
  updated_at: number;
}

export interface FilePreview {
  name: string;
  path: string;
  kind: "text" | "markdown" | "image" | "other";
  content: string;
  size: number;
  truncated: boolean;
}

interface ToolsConfig {
  web_provider: WebProvider;
  brave_api_key: string;
  tavily_api_key: string;
  searxng_url: string;
  allowed_domains: string[];
  max_results: number;
  search_enabled: boolean;
  fetch_enabled: boolean;
  disabled: string[];
  mcp_servers: McpServer[];
}

export interface McpServer {
  name: string;
  /** "stdio" (or empty): a command Agion starts. "http": a web address. */
  transport: string;
  command: string;
  args: string[];
  env: Record<string, string>;
  url: string;
  headers: Record<string, string>;
  auth: McpAuth;
  /** Ready-made entry it comes from (github, gmail...). */
  preset: string;
  enabled: boolean;
}

export interface McpAuth {
  /** "none" (or empty), "bearer" or "oauth". */
  kind: string;
  token: string;
  client_id: string;
  client_secret: string;
  scopes: string[];
  issuer: string;
}

export interface McpAuthStatus {
  connected: boolean;
  renewable: boolean;
}

export interface McpTool {
  server: string;
  tool: string;
  name: string;
  description: string;
  read_only: boolean;
}

/** A message an MCP server writes for the user, from a few arguments. */
export interface McpPrompt {
  server: string;
  /** Name on the server. */
  name: string;
  /** Name shown to the user. */
  title: string;
  description: string;
  arguments: Array<{ name: string; description: string; required: boolean }>;
}

/** Prompts of the MCP servers, and why a server gave none. */
export interface McpPrompts {
  prompts: McpPrompt[];
  errors: string[];
}

/** A document an MCP server offers, which the user can join to a message. */
export interface McpResource {
  server: string;
  uri: string;
  /** Name shown to the user. */
  title: string;
  description: string;
}

/** Resources of the MCP servers, and why a server gave none. */
export interface McpResources {
  resources: McpResource[];
  errors: string[];
}

export type ChatWidth = "narrow" | "medium" | "large";

/** A ready-made request, offered under the composer of an empty conversation. */
export interface Starter {
  /** Text of its button. */
  label: string;
  /** What it writes in the composer. */
  text: string;
}

interface UiConfig {
  theme: Theme;
  expert_mode: boolean;
  chat_width: ChatWidth;
  starters: Starter[];
  /** Closing the window leaves Agion running while a scheduled task is on. */
  keep_running: boolean;
  /** Looks for new versions and downloads them; installing stays a click. */
  auto_update: boolean;
}

type ModelProvider = "local" | "api";

export interface ApiProfile {
  id: string;
  name: string;
  base_url: string;
  api_key: string;
  model: string;
  context_window: number;
  keep_reasoning: boolean;
  vision: boolean;
  /** Steps per message for this profile; 0 follows the Agent tab. */
  max_steps: number;
  /** Answer length for this profile; 0 follows the Agent tab. */
  max_tokens: number;
  /** Extra headers. `{conversation}` and `{key}` are replaced when sent; an empty value is not sent. */
  headers: Record<string, string>;
}

interface ModelConfig {
  provider: ModelProvider;
  profiles: ApiProfile[];
  active_profile: string;
}

export interface ApiProbe {
  models: string[];
  context_windows: Record<string, number>;
  latency_ms: number;
}

export interface Config {
  model_path: string | null;
  model: ModelConfig;
  server: ServerConfig;
  agent: AgentConfig;
  tools: ToolsConfig;
  ui: UiConfig;
  projects: ProjectConfig[];
  scheduled_tasks: ScheduledTask[];
  plugins: PluginSettings[];
}

/** A request the agent runs by itself, in a new conversation, at set times. */
export interface ScheduledTask {
  id: string;
  /** Title of the conversations it starts. */
  name: string;
  prompt: string;
  enabled: boolean;
  /** days: at `time` on `days`. hours: every `hours`, counted from its last start. */
  repeat: "days" | "hours";
  /** HH:MM, local time. */
  time: string;
  /** 1 = Monday to 7 = Sunday. */
  days: number[];
  hours: number;
  /** Set by the backend: times before this moment are not owed. */
  since: number;
  /** Project its conversations start in, with its folder and instructions. Empty for none. */
  project: string;
  /** Approval mode of the run it starts. Null follows the settings. */
  approval: ApprovalMode | null;
}

/** How the last start of a scheduled task went. */
export interface TaskRun {
  at: number;
  session_id: string | null;
  /** unknown: filed by a version that did not follow the runs to their end. */
  state: "unknown" | "running" | "done" | "blocked" | "failed";
  /** Why it could not start or finish; for `blocked`, what waits for approval. */
  error: string | null;
}

interface Usage {
  prompt_tokens: number;
  completion_tokens: number;
  total_tokens: number;
  /** Prompt tokens read from the service's cache. Absent in older sessions. */
  cached_tokens?: number;
}

interface ToolCall {
  id: string;
  type?: string;
  function: { name: string; arguments: string };
}

export interface MessageMeta {
  tool?: string;
  risk?: Risk;
  summary?: string;
  args?: unknown;
  duration_ms?: number;
  is_error?: boolean;
  /** Files the user joined to the message. */
  attachments?: Attachment[];
}

export interface Message {
  id: string;
  role: "system" | "user" | "assistant" | "tool";
  content: string | null;
  reasoning_content?: string | null;
  tool_calls?: ToolCall[] | null;
  tool_call_id?: string | null;
  name?: string | null;
  created_at: number;
  meta?: MessageMeta | null;
}

export interface Session {
  id: string;
  title: string;
  created_at: number;
  updated_at: number;
  model?: string | null;
  messages: Message[];
  usage: Usage;
  /** Folder of this conversation. Null uses the workspace of the settings. */
  workspace?: string | null;
  collection?: string | null;
}

export interface SessionSummary {
  id: string;
  title: string;
  created_at: number;
  updated_at: number;
  message_count: number;
  preview: string;
  workspace?: string | null;
  collection?: string | null;
  /** Kept at the top of the list, whatever its date. */
  pinned?: boolean;
}

export interface ServerStatus {
  state: "stopped" | "starting" | "running" | "error" | string;
  port: number;
  model: string | null;
  pid: number | null;
  error: string | null;
  started_at: number | null;
  ctx: number;
  binary: string | null;
  log_path: string | null;
  /** Stopped after a while without use: the next message starts it again. */
  unloaded?: boolean;
}

export interface ModelCandidate {
  path: string;
  name: string;
  size: number;
  source: string;
}

export type ToolGroup = "files" | "search" | "web" | "code" | "documents" | "memory" | "agent";

export interface ToolInfo {
  name: string;
  group: ToolGroup;
  risk: Risk;
  title: string;
  description: string;
  requires:
    | "nothing"
    | "web_search"
    | "web_fetch"
    | "python"
    | "shell"
    | "subagents"
    | "vision"
    | "browser"
    | "skills"
    | "user";
}

export interface PlanItem {
  text: string;
  status: "pending" | "in_progress" | "done";
}

export interface PathInfo {
  path: string;
  resolved: string;
  name: string;
  is_dir: boolean;
  dangerous: boolean;
}

interface ModelInfo {
  path: string;
  exists: boolean;
  size: number;
  name: string;
  error: string | null;
}

export interface AppInfo {
  version: string;
  os: string;
  arch: string;
  data_dir: string;
  workspace: string;
  settings_file: string;
  sessions_dir: string;
  logs_dir: string;
  models_dir: string;
  audit_log: string;
  model_path: string | null;
  model: ModelInfo | null;
  server_binary: string | null;
  session_count: number;
  server: ServerStatus;
}

export interface ApprovalRequest {
  session_id: string;
  call_id: string;
  name: string;
  args: unknown;
  risk: Risk;
  summary: string;
  reason: string;
  /** Answers an MCP server offers, shown as buttons in place of Autoriser. */
  choices?: { value: string; label: string }[];
  /** What « Toujours autoriser » would cover; absent when it is not offered. */
  always?: AllowRule;
}

type BaseEvent = { session_id: string };

export type AgentEvent =
  | ({ type: "run_started"; messages: Message[] } & BaseEvent)
  | ({ type: "restarted" } & BaseEvent)
  | ({ type: "activity"; text: string } & BaseEvent)
  | ({ type: "step"; step: number; max_steps: number } & BaseEvent)
  | ({ type: "context"; tokens: number; budget: number } & BaseEvent)
  | ({
      type: "context_compacted";
      summarized_messages: number;
      tokens: number;
      budget: number;
    } & BaseEvent)
  | ({
      type: "delta";
      kind: "content" | "reasoning" | "tool_call";
      text: string;
    } & BaseEvent)
  | ({ type: "message"; message: Message } & BaseEvent)
  | ({
      type: "tool_started";
      call_id: string;
      name: string;
      args: unknown;
      risk: Risk;
      summary: string;
      needs_approval: boolean;
    } & BaseEvent)
  | ({ type: "approval_request" } & ApprovalRequest)
  | ({ type: "approval_resolved"; call_id: string; allowed: boolean } & BaseEvent)
  | ({
      type: "tool_finished";
      call_id: string;
      name: string;
      ok: boolean;
      duration_ms: number;
      output: string;
      summary: string;
    } & BaseEvent)
  | ({ type: "context_trimmed"; dropped: number } & BaseEvent)
  | ({
      type: "run_finished";
      usage: Usage;
      steps: number;
      tokens_per_second: number | null;
      prefill_tokens_per_second: number | null;
      prefill_estimated: boolean;
      stop: "answer" | "length" | "step_limit" | "loop" | "text_call";
    } & BaseEvent)
  | ({ type: "error"; message: string; cancelled: boolean } & BaseEvent)
  | ({ type: "warning"; message: string } & BaseEvent);

export type ToastKind = "info" | "success" | "error" | "warning";

export interface Toast {
  id: string;
  kind: ToastKind;
  message: string;
}

export type SettingsTab =
  | "models"
  | "agent"
  | "tasks"
  | "tools"
  | "web"
  | "skills"
  | "plugins"
  | "memory"
  | "permissions"
  | "general";

export interface WorkspaceTreeEntry {
  name: string;
  path: string;
  is_dir: boolean;
  children: WorkspaceTreeEntry[];
}

/** What the user decided about an installed plugin. */
export interface PluginSettings {
  name: string;
  enabled: boolean;
  variables: Record<string, string>;
}

/** An installed plugin: what it brings, as read from its folder. */
export interface Plugin {
  name: string;
  version: string;
  description: string;
  source: string;
  skills: Array<{ name: string; description: string }>;
  servers: Array<{ name: string; runs: string }>;
  variables: string[];
  ignored: string[];
}

export interface FoundPlugin {
  name: string;
  description: string;
  source: string;
}

/** A repository may hold several plugins: the user then picks one. */
export type InstalledPlugin = { plugin: Plugin } | { choose: FoundPlugin[] };

export interface Skill {
  id: string;
  name: string;
  description: string;
  instructions: string;
  builtin: boolean;
}
