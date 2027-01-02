import type { Program } from "./models";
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
export type ReasoningEffort = "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max";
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
  /** Keeps on the disk what the local model has read of the conversations. */
  disk_cache: boolean;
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
  sandbox_agents?: boolean;
  structured_tools: boolean;
  plan_mode: boolean;
  python_enabled: boolean;
  /** Mouse and keyboard of this computer. */
  computer_enabled: boolean;
  restrict_to_workspace: boolean;
  extra_allowed_paths: string[];
  subagents_enabled: boolean;
  /** Models allowed to the sub-agents, or not, against the default. */
  subagent_models: Array<{ profile: string; model: string; allowed: boolean }>;
  custom_agents: CustomAgent[];
  hooks: Hook[];
  /** Takes over at a usage limit; null: Agion waits. */
  fallback: SessionModel | null;
  /** Reads the changes before the agent ends; null: nobody. */
  reviewer: SessionModel | null;
  /** Under an answer that claims a check: what shows it. Without it, it is sent back, once. */
  check_claims?: boolean;
  enabled_skills: string[];
  preserve_reasoning: boolean;
  max_tool_output_chars: number;
  /** Tokens a conversation may hold before its start is summarised; 0 for the whole window. */
  context_limit: number;
  /** The start gives way to a record Agion makes, not to a summary of the model. */
  compact_without_model: boolean;
  /** Added to every conversation: who the user is, how to answer. */
  custom_instructions: string;
}

/** A sub-agent the user prepared: the model picks it by its name. */
export interface CustomAgent {
  name: string;
  /** When to use it, read by the model. */
  description: string;
  /** Its role, given before each mission. */
  prompt: string;
  /** Connection and name of its model; empty: the agent chooses. */
  profile: string;
  model: string;
  effort: ReasoningEffort | "";
  write: boolean;
}

/** A command of the user, run by Agion around what the agent does. */
export interface Hook {
  /**
   * `{file}` stands for the file changed. Before an action, `{tool}` is the
   * name of the tool and `{args}` a JSON file with its arguments.
   */
  command: string;
  /** Glob filters. Empty: every file. */
  files: string[];
  /** After each change, before the final answer, or before each action. */
  when: "edit" | "end" | "before";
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

/** A passage of an earlier message, which a message refers to. */
export interface Quote {
  /** The message it comes from. */
  id: string;
  role: "user" | "assistant";
  /** Empty when it refers to another conversation as a whole. */
  text: string;
  /** The other conversation it comes from, with the title it had then. */
  session?: { id: string; title: string };
}

export interface SearchHit {
  id: string;
  snippet: string;
}

/** The model of the search by meaning, and the reading of the conversations. */
export interface MeaningStatus {
  state: "absent" | "downloading" | "reading" | "ready";
  /** Bytes while downloading, conversations while reading. */
  done: number;
  total: number;
  error: string | null;
  size: number;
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

/** The last 90 days of every connection. */
export interface UsageReport {
  /** As the days of the lines: « 2027-01-31 », in local time. */
  today: string;
  lines: Array<
    UsageCounters & {
      day: string;
      profile: string;
      model: string;
      /** Empty for a free talk, null when its conversation is not known. */
      project: string | null;
    }
  >;
  prices: Array<{ profile: string; model: string; price: ModelPrice; currency: string }>;
  /** What keeping conversations in the cache took (`read`) and spared (`saved`), in tokens. */
  warm: Array<{ day: string; pings: number; read: number; resumed: number; saved: number }>;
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
  /** How full its windows of usage are, by the name the service gives them. */
  windows?: Record<string, UsageWindow>;
}

/** A window a service counts usage in, as it last told. */
export interface UsageWindow {
  /** Share used, from 0 to 1. */
  used: number | null;
  left: number | null;
  limit: number | null;
  /** Seconds since the epoch. */
  resets_at: number | null;
  /** When the service said so, in milliseconds. */
  at: number;
}

/** One file operation of the agent that was saved before it ran. */
export interface BackupInfo {
  id: string;
  label: string;
  created_at: number;
  /** Already undone. */
  restored: boolean;
  /** Conversation it was made for. Empty in the older ones. */
  session: string;
  /** A command: the whole folder was saved, not only what it changed. */
  command: boolean;
  /** False when its files were too large to save: nothing to go back to. */
  undoable: boolean;
  paths: string[];
  /** Later operations, not undone, on the same files. */
  later: string[];
}

/** What a conversation cost, at the prices set for its connections. */
export interface SessionCost {
  /** Every model it used online, sub-agents and summaries included. */
  models: Array<UsageCounters & { model: string }>;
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
  kind: "text" | "markdown" | "image" | "audio" | "video" | "pdf" | "other";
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
  /** The one of the computer, French or English. */
  language: "system" | "fr" | "en";
  theme: Theme;
  expert_mode: boolean;
  chat_width: ChatWidth;
  starters: Starter[];
  /** Closing the window leaves Agion running while a scheduled task is on. */
  keep_running: boolean;
  /** Looks for new versions and downloads them; installing stays a click. */
  auto_update: boolean;
  /** Built-in plugin: the tokens of the conversation, in its top bar. */
  token_counter: boolean;
  cache_meter: boolean;
  palette: Palette;
  /** Main colour, "#rrggbb". Empty: the one of Agion. */
  accent: string;
  /** A short sound when an answer ends or waits for a decision. */
  sounds: boolean;
  /** Dictation: the microphone's voice becomes text with Whisper. */
  voice: boolean;
  /** Language Whisper listens for: "fr", "en" or "auto". */
  voice_language: string;
  /** Voice that reads the answers. Empty: one of the language of the text. */
  speech_voice: string;
  /** Speed of the reading, 1 for the usual one. */
  speech_rate: number;
  /** Agion appears as an activity on the Discord profile. */
  discord: boolean;
  /** The activity says whether the agent works. */
  discord_status: boolean;
  /** The activity names the project the agent works on. */
  discord_project: boolean;
  /** Discord application the activity is shown under. */
  discord_app: string;
}

/** State of the dictation engine. `idle`: installed, loaded by the next dictation. */
export interface VoiceStatus {
  state: "off" | "missing" | "downloading" | "idle" | "loading" | "ready" | "error";
  model: string;
  device: string | null;
  compute_type: string | null;
  error: string | null;
  /** Where the engine comes from: "Agion" or "Swarm". */
  source: string | null;
  /** Bytes of the model Agion downloads itself; null where the engine is installed by hand. */
  size: number | null;
  /** Bytes received, while downloading. */
  done: number;
}

export interface VoiceResult {
  text: string;
  language: string;
  elapsed_ms: number;
}

/** Shades of the interface, each in light and in dark. */
export type Palette =
  "sable" | "ardoise" | "mousse" | "encre" | "lagon" | "lavande" | "pivoine" | "miel";

type ModelProvider = "local" | "api";

/** What the user set for one model of a provider, over what its list says. */
export interface ProviderModel {
  name: string;
  context_window: number;
}

export interface ApiProfile {
  id: string;
  name: string;
  base_url: string;
  api_key: string;
  model: string;
  context_window: number;
  /** False is also what an untouched connection holds: see `keepsReasoning`. */
  keep_reasoning: boolean;
  /** The user turned that off, whatever the model asks for. */
  drop_reasoning: boolean;
  /** The service publishes that the model in use reads no images. Else they are sent, and left out if refused. */
  text_only: boolean;
  /** Steps per message for this profile; 0 follows the Agent tab. */
  max_steps: number;
  /** Answer length for this profile; 0 follows the Agent tab. */
  max_tokens: number;
  /** Extra headers. `{conversation}` and `{key}` are replaced when sent; an empty value is not sent. */
  headers: Record<string, string>;
  /** The model in use is served on /messages, the format of Anthropic, and not on /chat/completions. */
  messages_api: boolean;
  /** It is served on /responses only, the newer format of OpenAI. */
  responses_api?: boolean;
  /** A provider, and the models the user changed something of there. Null for an API. */
  models: ProviderModel[] | null;
  /** An agent of this computer: the folder of the account. Empty: its default one. */
  config_dir: string;
}

/** A conversation started in an agent of this computer, outside Agion. */
export interface AgentFound {
  program: Program;
  id: string;
  /** Folder of its account, empty for the default one. */
  config_dir: string;
  title: string;
  folder: string;
  updated_at: number;
}

/** An account of an agent of this computer. */
export interface AgentStatus {
  /** Its folder, empty for the default one. */
  config_dir: string;
  signed_in: boolean;
  /** What pays for it, in words: a plan or a key. */
  account: string;
}

export interface LocalAgent {
  program: Program;
  accounts: AgentStatus[];
  /** Why its accounts could not be read. */
  error: string | null;
}

interface ModelConfig {
  provider: ModelProvider;
  profiles: ApiProfile[];
  active_profile: string;
}

/** What a compaction asked by the user did, in estimated tokens. */
export interface Compacted {
  /** Zero when the conversation was already short. */
  summarized_messages: number;
  before: number;
  after: number;
}

export interface ApiProbe {
  models: string[];
  context_windows: Record<string, number>;
  /** Those published as reading no images. */
  text_only: string[];
  /** Those served on /messages and not on /chat/completions. */
  messages_only: string[];
  /** Those served on /responses only. */
  responses_only?: string[];
  /** Those Agion cannot talk to: a format of their own, or no conversation. */
  left_out?: string[];
  /** Levels of effort per model, where they are known; empty for one that does not think. */
  efforts?: Record<string, ReasoningEffort[]>;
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
  /** One per scope: a scope without one has no limit. */
  limits: SpendLimit[];
  plugins: PluginSettings[];
  sync: SyncSettings;
  passage: { host: string; key: string };
}

/** The conversations kept on the user's server, for their other computers. */
export interface SyncSettings {
  enabled: boolean;
  host: string;
  port: number;
  user: string;
  folder: string;
  /** What the other computers call this one. */
  device: string;
}

export interface SyncStatus {
  phase: "off" | "idle" | "working" | "offline" | "error";
  last: number | null;
  error: string | null;
  /** Conversations that wait to be sent. */
  waiting: number;
}

export interface SyncTest {
  ok: boolean;
  error: string | null;
  fingerprint: string | null;
  free: number;
  total: number;
}

export interface SyncKept {
  id: string;
  title: string;
  size: number;
  device: string;
  at: number;
}

export interface SyncRoom {
  used: number;
  free: number;
  total: number;
  sessions: SyncKept[];
  trash: SyncKept[];
}

/** The way to the whole server, open for one conversation and a limited time. */
export interface PassageStatus {
  open: { session_id: string; until: number } | null;
  key: { found: boolean; encrypted: boolean; in_agent: boolean; in_keychain: boolean };
}

/** A heavy conversation that comes from another computer. */
export interface ResumeAdvice {
  device: string;
  tokens: number;
  shortened: number;
  cost: number | null;
  currency: string;
  summary_tokens: number;
}

/** What the agent may use before it is told, then before it stops. 0 for none. */
export interface SpendLimit {
  scope: "conversation" | "day" | "subagent" | "goal" | "task";
  /** cost: in the currency of the connection. tokens: read and written. */
  unit: "cost" | "tokens" | "minutes";
  alert: number;
  stop: number;
}

/** A request the agent runs by itself, in a new conversation, at set times. */
export interface ScheduledTask {
  id: string;
  /** Title of the conversations it starts. */
  name: string;
  prompt: string;
  enabled: boolean;
  /** days: at `time` on `days`. hours: every `hours`, counted from its last start.
   * file: one dropped in `folder`. pull, ci: in the repository of `folder`. */
  repeat: "days" | "hours" | "file" | "pull" | "ci";
  /** HH:MM, local time. */
  time: string;
  /** 1 = Monday to 7 = Sunday. */
  days: number[];
  hours: number;
  /** What a trigger looks at. */
  folder: string;
  /** Names a dropped file must have, like « *.pdf, *.jpg ». Empty for all. */
  pattern: string;
  /** Set by the backend: times before this moment are not owed. */
  since: number;
  /** Project its conversations start in, with its folder and instructions. Empty for none. */
  project: string;
  /** Approval mode of the run it starts. Null follows the settings. */
  approval: ApprovalMode | null;
  /** Model and effort of its conversations. Null follows the settings. */
  choice: SessionModel | null;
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

export interface Usage {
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

/** A check an answer claims, and what the journal shows of it. */
export interface Proof {
  kind: "tests" | "build" | "analysis" | "page" | "look" | "tried";
  /** unclear: it ran, and what came of it cannot be read. */
  state: "held" | "stale" | "failed" | "unclear" | "missing";
  claim: string;
  command?: string;
  /** The line of its output that sums it up. */
  said?: string;
  /** Files changed since. */
  changed?: string[];
  /** Numbers of the claim that no output holds. */
  unseen?: string[];
  /** Another check of the same kind, which failed. */
  failed?: string;
}

export interface MessageMeta {
  tool?: string;
  risk?: Risk;
  summary?: string;
  args?: unknown;
  duration_ms?: number;
  is_error?: boolean;
  /** What a sub-agent did, on the result of the call that started it. */
  agent?: {
    started_at?: number;
    /** Of one that worked in the background: it ended after its call. */
    ended_at?: number;
    answer?: string;
    error?: string;
    tokens?: number;
    model?: string;
    effort?: string;
    usage?: SubAgentUsage;
    steps: Array<{
      summary: string;
      risk: Risk;
      at: number;
      duration_ms: number;
      is_error: boolean;
    }>;
  };
  /** Files the user joined to the message. */
  attachments?: Attachment[];
  /** Passages of earlier messages the user refers to. */
  quotes?: Quote[];
  /** Name of the skill this message of the user called, when it was sent. */
  skill_name?: string;
  /** Where that call starts and ends in the text. */
  skill_call?: [number, number];
  /** On an answer that says it checked. */
  proofs?: Proof[];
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

/** The model a conversation runs on and its effort, its own from the first message. */
export interface SessionModel {
  /** Id of its connection, or LOCAL. */
  profile: string;
  model: string;
  context_window: number;
  text_only: boolean;
  messages_api: boolean;
  responses_api?: boolean;
  effort: ReasoningEffort;
}

/** What a sub-agent added to the conversation. */
export interface SubAgentUsage {
  prompt_tokens: number;
  completion_tokens: number;
  cached_tokens: number;
  cache_write_tokens: number;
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
  /** A free talk, without a project folder. */
  chat?: boolean;
  collection?: string | null;
  /** The copy the agent it works with keeps, and the tokens it holds. */
  claude?: { tokens?: number } | null;
  /** Null, until the first message, follows the settings. */
  choice?: SessionModel | null;
  /** What the conversation aims at, set with `/goal`. */
  goal?: string | null;
  /** Its own copy of the repository, on its own branch. */
  worktree?: { repo: string; path: string; branch: string; origin: string | null } | null;
  /** The same request was given to other models. */
  comparison?: { id: string; base?: string } | null;
  /** Kept in the cache of its service during the pauses. */
  keep_warm?: boolean;
  /** When it was last read again for that. */
  warmed_at?: number;
}

/** The same request given to several models. */
export interface Comparison {
  prompt: string;
  /** Whether each model works in its own copy of the project. */
  copies: boolean;
  entries: Array<{
    session_id: string;
    choice: SessionModel | null;
    running: boolean;
    answer: string;
    duration_ms: number;
    cost: SessionCost;
    /** Null without a copy, or while it works. */
    diff: string | null;
    cut: boolean;
    /** Why the changes could not be read. */
    error: string | null;
  }>;
}

export interface SessionSummary {
  id: string;
  title: string;
  created_at: number;
  updated_at: number;
  message_count: number;
  preview: string;
  /** Start of the last answer. */
  result?: string;
  /** Last picture of its work, read with `readPreview`. */
  image?: string | null;
  workspace?: string | null;
  chat?: boolean;
  collection?: string | null;
  /** Kept at the top of the list, whatever its date. */
  pinned?: boolean;
  /** Colour of its row, "#rrggbb". */
  color?: string | null;
  choice?: SessionModel | null;
}

/** A command the agent left running for a conversation. */
export interface AgentCommand {
  job_id: number;
  command: string;
  running: boolean;
  exit_code: number | null;
  output: string;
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
    | "user"
    | "computer";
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
  /** When it reached this window. */
  asked_at?: number;
  /** What « Toujours autoriser » would cover; absent when it is not offered. */
  always?: AllowRule;
  /** How long the run waits for the answer; absent: until it comes. */
  patience_ms?: number;
}

type BaseEvent = { session_id: string };

export type AgentEvent =
  | ({ type: "run_started"; messages: Message[]; choice?: SessionModel | null } & BaseEvent)
  | ({ type: "restarted" } & BaseEvent)
  | ({ type: "activity"; text: string } & BaseEvent)
  | ({ type: "goal"; goal: string | null } & BaseEvent)
  | ({ type: "warmed"; warmed_at: number } & BaseEvent)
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
  | ({ type: "sub_agent"; call_id: string; event: AgentEvent } & BaseEvent)
  | ({
      type: "sub_agent_ended";
      call_id: string;
      ok: boolean;
      answer: string;
      model?: string | null;
      effort?: string | null;
      usage?: SubAgentUsage | null;
    } & BaseEvent)
  | ({ type: "context_trimmed"; dropped: number } & BaseEvent)
  | ({
      type: "run_finished";
      usage: Usage;
      steps: number;
      tokens_per_second: number | null;
      prefill_tokens_per_second: number | null;
      prefill_estimated: boolean;
      stop: "answer" | "length" | "step_limit" | "limit" | "loop" | "text_call" | "empty";
    } & BaseEvent)
  | ({ type: "error"; message: string; cancelled: boolean } & BaseEvent)
  | ({ type: "warning"; message: string } & BaseEvent);

export type ToastKind = "info" | "success" | "error" | "warning";

export interface Toast {
  id: string;
  kind: ToastKind;
  message: string;
  action?: ToastAction;
}

/** What a toast offers, "Annuler" for example. */
export interface ToastAction {
  label: string;
  run: () => void;
  /** Called when the toast goes away without the offer being taken. */
  onLapse?: () => void;
}

/** A local model kept in Agion's own folder. */
export interface StoredModel {
  path: string;
  name: string;
  size: number;
  /** The local model of the settings. */
  current: boolean;
  /** The same file is also elsewhere on the disk: deleting it here frees nothing. */
  shared: boolean;
}

/** What Agion takes on the disk. */
export interface Storage {
  total: number;
  models: StoredModel[];
  /** Those that hold something, the largest first. */
  parts: Array<{ id: string; size: number; can_empty: boolean }>;
  /** Path of the journal of errors. */
  journal: string;
}

export type SettingsTab =
  | "models"
  | "providers"
  | "agent"
  | "limits"
  | "tasks"
  | "tools"
  | "toollist"
  | "web"
  | "skills"
  | "plugins"
  | "memory"
  | "permissions"
  | "rules"
  | "audit"
  | "general"
  | "appearance"
  | "instructions"
  | "subagents"
  | "mcp"
  | "voice"
  | "storage"
  | "server"
  | "usage"
  | "hooks";

export interface WorkspaceTreeEntry {
  name: string;
  path: string;
  is_dir: boolean;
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

/** An agent of this computer, or one account of it, and the skills it has. */
export interface SkillSource {
  name: string;
  folder: string;
  skills: Array<{ name: string; description: string; path: string; imported: boolean }>;
}

/** An open pull request, as `gh` tells it. */
export interface Pull {
  number: number;
  title: string;
  author: { login: string } | null;
  headRefName: string;
  baseRefName: string;
  isDraft: boolean;
  /** APPROVED, CHANGES_REQUESTED, REVIEW_REQUIRED, or empty. */
  reviewDecision?: string;
  url: string;
}

export interface PullList {
  pulls: Pull[];
  /** Branch of the conversation; empty when it is on none. */
  branch: string;
  base: string;
}

export interface PullDetail extends Pull {
  body: string;
  comments: Array<{ author: { login: string } | null; body: string }>;
  reviews: Array<{ author: { login: string } | null; body: string; state: string }>;
  /** A check has a conclusion, a status only a state. */
  statusCheckRollup: Array<{
    name?: string;
    context?: string;
    conclusion?: string;
    state?: string;
  }> | null;
  diff: string;
  /** The diff was too long to be shown whole. */
  cut: boolean;
}

export type PullVerdict = "COMMENT" | "APPROVE" | "REQUEST_CHANGES";

/** A remark on a line of a pull request, `old` when the line was removed. */
export interface PullNote {
  path: string;
  line: number;
  old: boolean;
  text: string;
}
