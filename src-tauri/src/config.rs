use serde::{Deserialize, Serialize};
use std::path::PathBuf;

mod models;
mod normalize;
pub use models::*;

/// Longest user or project instructions kept, so they cannot crowd out the context.
const INSTRUCTIONS_CHARS: usize = 8_000;

/// Config persisted in the app data directory (`config.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Absolute path to the .gguf file used by llama-server.
    pub model_path: Option<String>,
    pub server: ServerConfig,
    pub agent: AgentConfig,
    pub tools: ToolsConfig,
    pub ui: UiConfig,
    pub model: ModelConfig,
    /// Settings of the collections used as projects, keyed by collection name.
    pub projects: Vec<ProjectConfig>,
    /// Requests the agent runs by itself at set times.
    pub scheduled_tasks: Vec<ScheduledTask>,
    /// What the agent may spend, and when to tell the user: one entry per scope.
    pub limits: Vec<SpendLimit>,
    /// What the user decided about the installed plugins.
    pub plugins: Vec<crate::plugins::PluginSettings>,
    /// The conversations kept on the user's server, for their other computers.
    pub sync: SyncConfig,
    /// The way to the whole server, closed by default: see `passage`.
    pub passage: PassageConfig,
    /// Project of the conversation being run, set for one run and never saved.
    #[serde(skip)]
    pub run_project: Option<ProjectConfig>,
    /// The conversation being run is a free talk. Never saved either.
    #[serde(skip)]
    pub run_chat: bool,
    /// A read-only run that wants an answer, not a plan. Never saved either.
    #[serde(skip)]
    pub run_question: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub user: String,
    /// Folder of the conversations, as this user sees it.
    pub folder: String,
    /// What the other computers call this one.
    pub device: String,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: 22,
            user: "agion-sync".into(),
            folder: "/sessions".into(),
            device: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PassageConfig {
    /// Name of the server in the SSH settings of the user.
    pub host: String,
    /// File of its private key, protected by a passphrase.
    pub key: String,
}

/// A ceiling on what the agent uses, and an amount that only warns. 0 for none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpendLimit {
    /// conversation | day | subagent | goal | task
    pub scope: String,
    /// cost: in the currency of the connection. tokens: read and written. minutes: of work.
    pub unit: String,
    pub alert: f64,
    pub stop: f64,
}

/// A request the agent runs by itself, in a new conversation, at set times.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduledTask {
    /// Its last start is filed under it.
    pub id: String,
    /// Title of the conversations it starts.
    pub name: String,
    /// What the agent is asked each time.
    pub prompt: String,
    pub enabled: bool,
    /// days: at `time` on `days`. hours: every `hours`, counted from its last start.
    /// file: a file dropped in `folder`. pull, ci: a pull request opened, a failed run of
    /// GitHub Actions, in the repository of `folder`.
    pub repeat: String,
    /// HH:MM, local time.
    pub time: String,
    /// 1 = Monday to 7 = Sunday.
    pub days: Vec<u8>,
    pub hours: u32,
    /// Folder a trigger looks at.
    pub folder: String,
    /// Names a file must have to count, like « *.pdf, *.jpg ». Empty for all.
    pub pattern: String,
    /// Times before this moment (ms) are not owed: its creation, or the last
    /// change of its times. Set when the settings are saved.
    pub since: i64,
    /// Project its conversations are filed under: they work in its folder,
    /// with its instructions. Empty for none.
    pub project: String,
    /// Approval mode of the run it starts. None follows the settings.
    pub approval: Option<ApprovalMode>,
    /// Model and effort of its conversations. None follows the settings.
    pub choice: Option<crate::sessions::SessionModel>,
}

impl Default for ScheduledTask {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            prompt: String::new(),
            enabled: true,
            repeat: "days".into(),
            time: "09:00".into(),
            days: (1..=7).collect(),
            hours: 24,
            folder: String::new(),
            pattern: String::new(),
            since: 0,
            project: String::new(),
            approval: None,
            choice: None,
        }
    }
}

/// Most scheduled tasks kept: each one may spend credit on its own.
const MAX_TASKS: usize = 20;

/// Highest step count per message: long local runs edit many files one at a time.
pub const MAX_STEPS_LIMIT: u32 = 500;

/// Steps of a local profile left at 0: a site or a refactor takes dozens of tool calls.
pub const LOCAL_STEPS: u32 = 100;

/// A collection of conversations that shares instructions and a folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectConfig {
    /// Name of the collection it applies to.
    pub name: String,
    /// Added to the system prompt of its conversations.
    pub instructions: String,
    /// Default folder of its conversations; empty uses the settings' workspace.
    pub workspace: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ModelProvider {
    #[default]
    Local,
    Api,
}

/// What the user set for one model of a provider, over what its list says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderModel {
    pub name: String,
    pub context_window: u32,
}

/// Providers a connection could be made to before they had a place of their own.
const PROVIDER_HOSTS: [&str; 6] = [
    "openrouter.ai",
    "api.commandcode.ai",
    "api.fireworks.ai",
    "router.huggingface.co",
    "api.cloudflare.com",
    "opencode.ai",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiProfile {
    pub id: String,
    pub name: String,
    /// OpenAI-compatible base URL, without `/chat/completions`.
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    /// Context window of the remote model, in tokens. Drives compaction.
    pub context_window: u32,
    /// Sends earlier reasoning back with the history. False is also what an
    /// untouched connection holds: the model then decides, see `preserve_reasoning`.
    pub keep_reasoning: bool,
    /// The user turned that off, whatever the model asks for.
    pub drop_reasoning: bool,
    /// The service publishes that the model in use reads no images. Else they are
    /// sent, and left out if it refuses them.
    pub text_only: bool,
    /// Steps per message for this profile; 0 follows the agent setting.
    pub max_steps: u32,
    /// Answer length for this profile; 0 follows the agent setting.
    pub max_tokens: u32,
    /// Extra headers the service asks for. `{conversation}` and `{key}` are
    /// replaced when sent; an empty value is not sent.
    pub headers: std::collections::BTreeMap<String, String>,
    /// The model in use is served on `/messages`, the format of Anthropic, and
    /// not on `/chat/completions`.
    pub messages_api: bool,
    /// It is served on `/responses` only, the newer format of OpenAI.
    pub responses_api: bool,
    /// A provider, and the models the user changed something of there. The
    /// fields above are those of the one in use. None: an API.
    pub models: Option<Vec<ProviderModel>>,
    /// An agent of this computer: the folder of the account, its
    /// `CLAUDE_CONFIG_DIR` or `CODEX_HOME`. Empty: its default one.
    pub config_dir: String,
}

/// An agent the user installed and signed in to, which holds a conversation in
/// place of Agion's own loop. Its id stands for an address in its connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Program {
    ClaudeCode,
    Codex,
    CommandCode,
    Gemini,
    #[serde(rename = "opencode")]
    OpenCode,
    Cursor,
}

impl Program {
    pub const ALL: [Program; 6] = [
        Program::ClaudeCode,
        Program::Codex,
        Program::CommandCode,
        Program::Gemini,
        Program::OpenCode,
        Program::Cursor,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Program::ClaudeCode => "claude-code",
            Program::Codex => "codex",
            Program::CommandCode => "command-code",
            Program::Gemini => "gemini",
            Program::OpenCode => "opencode",
            Program::Cursor => "cursor",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Program::ClaudeCode => "Claude Code",
            Program::Codex => "Codex",
            Program::CommandCode => "Command Code",
            Program::Gemini => "Gemini CLI",
            Program::OpenCode => "OpenCode",
            Program::Cursor => "Cursor",
        }
    }

    /// The one a connection names in place of an address: `codex:`.
    pub fn of(base_url: &str) -> Option<Program> {
        let id = base_url.trim().strip_suffix(':')?;
        Program::ALL.into_iter().find(|program| program.id() == id)
    }
}

/// Whether a URL points at this computer.
pub fn is_loopback(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split('/').next().unwrap_or("");
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

impl ApiProfile {
    /// The server runs on this computer (ds4, llama.cpp, LM Studio, Ollama…).
    pub fn is_local(&self) -> bool {
        is_loopback(&self.base_url)
    }

    /// Its requests go to `/messages`. Anthropic also takes chat completions, but
    /// keeps nothing in its cache there.
    pub fn speaks_messages(&self) -> bool {
        self.messages_api || self.base_url.contains("//api.anthropic.com")
    }

    /// Its cache only holds what the requests mark with `cache_control`: Claude
    /// everywhere, and the other models of the services that ask for it. Elsewhere
    /// the cache works by itself, and a strict service could refuse the marks.
    pub fn marks_cache(&self) -> bool {
        let model = self.model.to_lowercase();
        let at = |host: &str| self.base_url.contains(host);
        let asked = model.contains("claude")
            || at("aliyuncs.com")
            || at("openrouter.ai") && model.contains("qwen")
            || at("ai-gateway.vercel.sh") && (model.contains("qwen") || model.contains("minimax"));
        asked && !self.is_local()
    }

    /// The agent of this computer that holds its conversations. None: a service.
    pub fn program(&self) -> Option<Program> {
        Program::of(&self.base_url)
    }

    /// Cleans the models set at a provider, and takes on the one in use.
    fn normalize_models(&mut self) {
        let known = PROVIDER_HOSTS
            .iter()
            .any(|host| self.base_url.contains(&format!("//{host}/")));
        if self.models.is_none() && known {
            self.models = Some(vec![ProviderModel {
                name: self.model.clone(),
                context_window: self.context_window,
            }]);
        }
        let Some(models) = &mut self.models else {
            return;
        };
        let mut names = std::collections::HashSet::new();
        models.retain_mut(|model| {
            model.name = model.name.trim().to_string();
            if model.context_window == 0 {
                model.context_window = ApiProfile::default().context_window;
            }
            model.context_window = model.context_window.clamp(2_048, 2_000_000);
            !model.name.is_empty() && names.insert(model.name.clone())
        });
        if let Some(used) = models.iter().find(|model| model.name == self.model) {
            self.context_window = used.context_window;
        }
    }
}

impl Default for ApiProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            base_url: DEFAULT_API_BASE_URL.to_string(),
            api_key: String::new(),
            model: String::new(),
            context_window: 128_000,
            keep_reasoning: false,
            drop_reasoning: false,
            text_only: false,
            max_steps: 0,
            max_tokens: 0,
            headers: Default::default(),
            messages_api: false,
            responses_api: false,
            models: None,
            config_dir: String::new(),
        }
    }
}

const DEFAULT_API_BASE_URL: &str = "https://api.openai.com/v1";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelConfig {
    pub provider: ModelProvider,
    /// API endpoints, each with its own token and model.
    pub profiles: Vec<ApiProfile>,
    pub active_profile: String,
    // Single-endpoint fields from configs written before profiles existed.
    // Read once by `normalize`, never written back.
    #[serde(skip_serializing)]
    api_base_url: String,
    #[serde(skip_serializing)]
    api_key: String,
    #[serde(skip_serializing)]
    api_model: String,
}

impl ModelConfig {
    pub fn active(&self) -> Option<&ApiProfile> {
        self.profiles
            .iter()
            .find(|profile| profile.id == self.active_profile)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    /// Local port tried first. If busy, Agion picks the next free port.
    pub port: u16,
    /// Context per slot.
    pub ctx: u32,
    /// `-ngl`: 99 on Apple Silicon, 0 by default elsewhere.
    pub gpu_layers: i32,
    /// `-t`: 0 lets llama-server decide.
    pub threads: u32,
    /// `-np`.
    pub parallel: u32,
    /// `-fa 1` (always recommended for Olala).
    pub flash_attn: bool,
    /// `-nr`: disables the x86 repack kernels (recommended on CPU).
    pub no_repack: bool,
    /// `--lazy-mode on`: keeps the routed experts on disk (CPU only).
    pub lazy_mode: bool,
    /// `f16` (default) or `q8_0` for the KV cache.
    pub kv_cache_type: String,
    /// Start the server automatically when the app launches.
    pub auto_start: bool,
    /// Extra raw arguments appended to llama-server.
    pub extra_args: Vec<String>,
    /// Vision projector (.gguf) of a multimodal model: `--mmproj`. Empty: none.
    pub mmproj: String,
    /// How long to wait for /health before giving up.
    pub startup_timeout_secs: u64,
    /// Minutes without use after which the model is unloaded; 0 keeps it loaded.
    pub idle_unload_minutes: u32,
    /// Keeps on the disk what the model has read of the conversations, see `kv.rs`.
    pub disk_cache: bool,
    /// Steps per message for this model; 0 = LOCAL_STEPS, as a local profile.
    pub max_steps: u32,
    /// Answer length for this model; 0 = automatic, a quarter of `ctx`.
    pub max_tokens: u32,
}

impl Default for ServerConfig {
    fn default() -> Self {
        let is_mac = cfg!(target_os = "macos");
        Self {
            port: 18080,
            ctx: 16384,
            gpu_layers: if is_mac { 99 } else { 0 },
            threads: 0,
            parallel: 1,
            flash_attn: true,
            no_repack: !is_mac,
            lazy_mode: false,
            kv_cache_type: "f16".to_string(),
            auto_start: true,
            extra_args: Vec::new(),
            mmproj: String::new(),
            startup_timeout_secs: 300,
            idle_unload_minutes: 0,
            disk_cache: false,
            max_steps: 0,
            max_tokens: 0,
        }
    }
}

/// A call the user no longer wants to be asked about.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AllowRule {
    pub tool: String,
    /// The exact command, the site, or the action of the tool; empty for every call.
    pub target: String,
    /// Folder it holds in, for what runs code of the project; empty for anywhere.
    pub folder: String,
    /// What the user reads on the button and in the settings.
    pub label: String,
}

impl AllowRule {
    /// Whether this rule was given for the same thing, however it is worded.
    pub fn covers(&self, other: &Self) -> bool {
        (&self.tool, &self.target) == (&other.tool, &other.target)
            && (self.folder.is_empty() || self.folder == other.folder)
    }
}

/// Every level of `reasoning_effort`, from the least. A model takes some of them.
pub const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// Connection the local model goes by in `SubagentModel` and `SessionModel`.
pub const LOCAL_CONNECTION: &str = "local";

/// The user's word on a model for the sub-agents, where it is not the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubagentModel {
    /// Id of its connection, or LOCAL_CONNECTION.
    pub profile: String,
    /// Its name there; the path of the file for a local one.
    pub model: String,
    pub allowed: bool,
}

/// When a hook runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookWhen {
    /// After each change of a file.
    #[default]
    Edit,
    /// Before the final answer, when files changed.
    End,
    /// Before each action that changes something: a failure blocks it.
    Before,
}

/// A sub-agent the user prepared: the model picks it by its name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomAgent {
    pub name: String,
    /// When to use it, read by the model.
    pub description: String,
    /// Its role, given before each mission.
    pub prompt: String,
    /// Connection and name of its model, as in SubagentModel. Empty: free.
    pub profile: String,
    pub model: String,
    pub effort: String,
    pub write: bool,
}

/// A command of the user, run by Agion around what the agent does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hook {
    /// `{file}` stands for the file changed. Before an action, `{tool}` is the
    /// name of the tool and `{args}` a JSON file with its arguments.
    pub command: String,
    /// Glob filters. Empty: every file.
    pub files: Vec<String>,
    pub when: HookWhen,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentConfig {
    /// Folder where the agent starts. Relative paths are relative to it.
    pub workspace: String,
    pub approval_mode: ApprovalMode,
    /// Answers « Toujours autoriser », read in the auto_safe mode only.
    pub always_allow: Vec<AllowRule>,
    pub max_steps: u32,
    pub temperature: f32,
    pub top_p: f32,
    pub max_tokens: u32,
    /// `reasoning_effort` sent to the model, one of EFFORTS. That of the new
    /// conversations: each one then keeps its own.
    pub reasoning_effort: String,
    /// Enables the `run_command` tool.
    pub shell_enabled: bool,
    /// Runs Python and shell in the sandbox of the system (network denied).
    pub sandbox_enabled: bool,
    /// Claude Code and Codex keep their commands in their own sandbox, on macOS.
    pub sandbox_agents: bool,
    /// Uses a JSON envelope + GBNF grammar instead of native tool calls (local only).
    pub structured_tools: bool,
    /// Read-only planning mode: mutating tools are refused.
    pub plan_mode: bool,
    /// Enables the `run_python` and `python_setup` tools.
    pub python_enabled: bool,
    /// The agent may use the mouse and the keyboard.
    pub computer_enabled: bool,
    /// Keeps the file tools in the workspace. Off, it is only where the work starts.
    pub restrict_to_workspace: bool,
    /// Other folders open to them in that mode.
    pub extra_allowed_paths: Vec<String>,
    /// Lets the model hand read-only research to a sub-agent (`delegate`).
    pub subagents_enabled: bool,
    /// Models allowed to them, or not, against the default.
    pub subagent_models: Vec<SubagentModel>,
    pub custom_agents: Vec<CustomAgent>,
    pub hooks: Vec<Hook>,
    /// Skill ids injected into the system prompt.
    pub enabled_skills: Vec<String>,
    /// Sends the assistant's previous reasoning traces back to the model.
    pub preserve_reasoning: bool,
    /// Hard cap on a single tool output returned to the model.
    pub max_tool_output_chars: usize,
    /// Tokens a conversation may hold before its start is summarised, however
    /// large the window of the model: each step reads all of it again. 0: the
    /// whole window.
    pub context_limit: u32,
    /// The start of a long conversation gives way to a record Agion makes of it,
    /// rather than to a summary written by the model.
    pub compact_without_model: bool,
    /// Takes over a conversation whose model reached its usage limit. None: it waits.
    pub fallback: Option<crate::sessions::SessionModel>,
    /// Reads the changes of a request before the agent ends. None: nobody does.
    pub reviewer: Option<crate::sessions::SessionModel>,
    /// Sends the agent back once when its answer says « tested » and the journal does
    /// not show it, then tells so under the answer if the doubt remains.
    pub check_claims: bool,
    /// What the user wants every conversation to know: who they are, how to answer.
    pub custom_instructions: String,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            workspace: default_workspace().to_string_lossy().to_string(),
            approval_mode: ApprovalMode::AutoSafe,
            always_allow: Vec::new(),
            max_steps: 200,
            // Tool calls need precision more than variety.
            temperature: 0.3,
            top_p: 0.95,
            // Room for a whole file in one write_file call.
            max_tokens: 0,
            reasoning_effort: "medium".to_string(),
            shell_enabled: false,
            // Seatbelt and bubblewrap are validated. Windows AppContainer is experimental:
            // GitHub runners expose no usable backend, so do not enable it by
            // default and break Python/shell on unsupported Windows hosts.
            sandbox_enabled: cfg!(any(target_os = "macos", target_os = "linux")),
            sandbox_agents: true,
            structured_tools: false,
            plan_mode: false,
            python_enabled: true,
            computer_enabled: false,
            restrict_to_workspace: false,
            extra_allowed_paths: Vec::new(),
            subagents_enabled: true,
            subagent_models: Vec::new(),
            custom_agents: Vec::new(),
            hooks: Vec::new(),
            enabled_skills: Vec::new(),
            preserve_reasoning: false,
            max_tool_output_chars: 16_000,
            context_limit: 300_000,
            compact_without_model: false,
            fallback: None,
            reviewer: None,
            check_claims: true,
            custom_instructions: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolsConfig {
    /// duckduckgo | brave | tavily | searxng
    pub web_provider: String,
    pub brave_api_key: String,
    pub tavily_api_key: String,
    pub searxng_url: String,
    /// Empty = all domains. Otherwise only these hosts (and subdomains).
    pub allowed_domains: Vec<String>,
    pub max_results: u32,
    pub search_enabled: bool,
    pub fetch_enabled: bool,
    /// Tool names hidden from the model, on top of the capability switches.
    pub disabled: Vec<String>,
    /// MCP servers whose tools are offered to the model.
    pub mcp_servers: Vec<McpServer>,
}

/// An MCP server: a command Agion starts (stdio) or a web address (http).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpServer {
    /// Short name, used in the tool names (mcp__<name>__<tool>).
    pub name: String,
    /// "stdio" (empty counts as stdio) or "http" (Streamable HTTP).
    pub transport: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: std::collections::BTreeMap<String, String>,
    /// Folder it starts in: set for the servers of plugins, never saved.
    #[serde(skip)]
    pub cwd: String,
    /// Address of an http server.
    pub url: String,
    /// Extra headers sent to an http server (X-MCP-Toolsets...).
    pub headers: std::collections::BTreeMap<String, String>,
    pub auth: McpAuth,
    /// Ready-made entry it was created from (github, gmail...), for the form.
    pub preset: String,
    pub enabled: bool,
}

impl McpServer {
    pub fn is_http(&self) -> bool {
        self.transport == "http"
    }
}

/// How Agion proves who it is to an http server. Tokens obtained by OAuth
/// are kept apart, in mcp-tokens.json.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpAuth {
    /// "none" (or empty), "bearer" (a fixed token) or "oauth".
    pub kind: String,
    /// The fixed token of "bearer".
    pub token: String,
    /// OAuth client. Empty: registered automatically when the server allows it.
    pub client_id: String,
    pub client_secret: String,
    pub scopes: Vec<String>,
    /// Authorization server. Empty: found from the server's metadata.
    pub issuer: String,
}

/// A ready-made request, offered under the composer of an empty conversation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Starter {
    /// Text of its button.
    pub label: String,
    /// What it writes in the composer.
    pub text: String,
}

/// Most starters the welcome screen shows on one line.
const MAX_STARTERS: usize = 6;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    /// system | fr | en. The settings written before this choice were read in French.
    #[serde(default = "french")]
    pub language: String,
    /// system | dark | light
    pub theme: String,
    /// Shows advanced model, server and agent controls.
    pub expert_mode: bool,
    /// narrow | medium | large: maximum width of the conversation column.
    pub chat_width: String,
    /// Requests offered on the welcome screen. Empty: none is shown.
    pub starters: Vec<Starter>,
    /// Closing the window leaves Agion running while a scheduled task is on.
    pub keep_running: bool,
    /// Looks for new versions and downloads them. Installing stays a click.
    pub auto_update: bool,
    /// Built-in plugin: the tokens of the conversation, in its top bar.
    pub token_counter: bool,
    /// Built-in plugin: what the provider keeps in cache, and for how long.
    pub cache_meter: bool,
    /// Shades of the interface: sable | ardoise | mousse | encre | lagon | lavande |
    /// pivoine | miel.
    pub palette: String,
    /// Main colour, "#rrggbb". Empty: the one of the palette.
    pub accent: String,
    /// A short sound when an answer ends or waits for a decision.
    pub sounds: bool,
    /// Dictation: the microphone's voice becomes text with Whisper.
    pub voice: bool,
    /// Language Whisper listens for: "fr", "en" or "auto".
    pub voice_language: String,
    /// Voice that reads the answers aloud. Empty: one of the language of the text.
    pub speech_voice: String,
    /// Speed of the reading, from 0.5 to 2.
    pub speech_rate: f64,
    /// Agion appears as an activity on the Discord profile.
    pub discord: bool,
    /// The activity says whether the agent works.
    pub discord_status: bool,
    /// The activity names the project the agent works on.
    pub discord_project: bool,
    /// Discord application the activity is shown under: it gives its name and its picture.
    pub discord_app: String,
}

fn french() -> String {
    "fr".to_string()
}

impl Default for UiConfig {
    fn default() -> Self {
        let starter = |label: &str, text: &str| Starter {
            label: label.into(),
            text: text.into(),
        };
        Self {
            language: "system".to_string(),
            theme: "system".to_string(),
            expert_mode: false,
            chat_width: "medium".to_string(),
            keep_running: false,
            auto_update: true,
            token_counter: true,
            cache_meter: true,
            palette: "sable".to_string(),
            accent: String::new(),
            sounds: false,
            voice: true,
            voice_language: "auto".to_string(),
            speech_voice: String::new(),
            speech_rate: 1.0,
            discord: false,
            discord_status: true,
            discord_project: false,
            discord_app: String::new(),
            starters: vec![
                starter(
                    "Ranger mes fichiers",
                    "Liste les fichiers de mon espace de travail et propose un rangement par thème.",
                ),
                starter(
                    "Résumer un document",
                    "Résume le document le plus récent de mon espace de travail en dix lignes.",
                ),
                starter(
                    "Faire une veille",
                    "Cherche les nouveautés de llama.cpp de ce mois-ci et cite tes sources.",
                ),
            ],
        }
    }
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self {
            web_provider: "duckduckgo".to_string(),
            brave_api_key: String::new(),
            tavily_api_key: String::new(),
            searxng_url: String::new(),
            allowed_domains: Vec::new(),
            max_results: 6,
            search_enabled: true,
            fetch_enabled: true,
            disabled: Vec::new(),
            mcp_servers: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    /// Ask before every tool call, including reads.
    AlwaysAsk,
    /// Reads and web searches are automatic; writes, deletions and commands require approval.
    #[default]
    AutoSafe,
    /// Never ask. Only use when you fully trust the model and the workspace.
    AutoAll,
}

/// Not in Documents on macOS: creating it there asks for a permission at the first launch.
pub fn default_workspace() -> PathBuf {
    let documents = if cfg!(target_os = "macos") {
        None
    } else {
        dirs::document_dir()
    };
    documents
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Agion")
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from("~"));
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(trimmed)
}

impl Config {
    /// Whether Claude Code and Codex are asked to keep to their own sandbox.
    pub fn holds_agents(&self) -> bool {
        cfg!(target_os = "macos") && self.agent.sandbox_agents
    }

    /// Tokens the active model accepts in one request.
    pub fn context_window(&self) -> usize {
        match self.model.provider {
            ModelProvider::Local => self.server.ctx as usize,
            ModelProvider::Api => self
                .model
                .active()
                .map(|profile| profile.context_window as usize)
                .unwrap_or(self.server.ctx as usize),
        }
    }

    /// The same, held to what the user lets a conversation grow to.
    pub fn context_room(&self) -> usize {
        match self.agent.context_limit {
            0 => self.context_window(),
            limit => self.context_window().min(limit as usize),
        }
    }

    /// Whether images may be sent to the active model.
    pub fn vision(&self) -> bool {
        match self.model.provider {
            ModelProvider::Local => {
                !self.server.mmproj.trim().is_empty()
                    || self.server.extra_args.iter().any(|arg| {
                        matches!(arg.trim(), "--mmproj" | "-mm" | "--mmproj-url" | "-mmu")
                    })
            }
            ModelProvider::Api => self
                .model
                .active()
                .is_some_and(|profile| !profile.text_only),
        }
    }

    /// Whether earlier reasoning goes back to the model with the history.
    /// A local profile decides alone: old reasoning can quote instructions that
    /// no longer apply (plan mode), and it breaks the server's prompt cache.
    /// DeepSeek asks for it as soon as there are tools. Its own API refuses the
    /// request without it; resellers say nothing, and the model plans in circles.
    pub fn preserve_reasoning(&self) -> bool {
        match self.active_api_profile() {
            Some(profile) if profile.is_local() => profile.keep_reasoning,
            Some(profile) => {
                let asked = profile.model.to_lowercase().contains("deepseek");
                !profile.drop_reasoning
                    && (self.agent.preserve_reasoning || profile.keep_reasoning || asked)
            }
            None => self.agent.preserve_reasoning,
        }
    }

    /// How long the service keeps a conversation in its cache once nothing reads
    /// it, in milliseconds. None for a model of this computer: reading costs nothing.
    // shortcut: documented durations, by family of models; a setting per provider if one differs.
    pub fn cache_life(&self) -> Option<i64> {
        const MINUTE: i64 = 60_000;
        let profile = self
            .active_api_profile()
            .filter(|profile| !profile.is_local())?;
        let model = profile.model.to_lowercase();
        Some(if profile.speaks_messages() || profile.marks_cache() {
            // What `cache_control: ephemeral` asks for.
            5 * MINUTE
        } else if model.contains("deepseek") {
            // "A few hours to a few days".
            24 * 60 * MINUTE
        } else {
            // The longest usual one; OpenRouter also changes server after that.
            60 * MINUTE
        })
    }

    /// The model that takes over at a usage limit, unless it is the one in use.
    pub fn takes_over(&self) -> Option<&crate::sessions::SessionModel> {
        let current = crate::sessions::SessionModel::of(self);
        self.agent
            .fallback
            .as_ref()
            .filter(|other| (&other.profile, &other.model) != (&current.profile, &current.model))
    }

    /// Steps per message. A local model has its own (0 = LOCAL_STEPS);
    /// a remote one may override the agent setting.
    pub fn max_steps(&self) -> u32 {
        if self.model.provider == ModelProvider::Local {
            return if self.server.max_steps == 0 {
                LOCAL_STEPS
            } else {
                self.server.max_steps
            };
        }
        match self.active_api_profile() {
            Some(profile) if profile.is_local() && profile.max_steps == 0 => LOCAL_STEPS,
            Some(profile) if profile.max_steps > 0 => profile.max_steps,
            _ => self.agent.max_steps,
        }
        .max(1)
    }

    /// Answer length setting, 0 = automatic. A local profile has its own
    /// (0 stays automatic); a remote one may override the agent setting.
    pub fn max_tokens(&self) -> u32 {
        if self.model.provider == ModelProvider::Local {
            return self.server.max_tokens;
        }
        match self.active_api_profile() {
            Some(profile) if profile.is_local() || profile.max_tokens > 0 => profile.max_tokens,
            _ => self.agent.max_tokens,
        }
    }

    /// The model runs on this computer: the bundled llama.cpp or a local API server.
    pub fn local_model(&self) -> bool {
        self.model.provider == ModelProvider::Local
            || self.active_api_profile().is_some_and(ApiProfile::is_local)
    }

    /// Every value that may be a key or a token: closed in the file (vault.rs).
    fn secrets(&mut self) -> Vec<&mut String> {
        let Self {
            model,
            tools,
            plugins,
            ..
        } = self;
        let mut all = vec![&mut tools.brave_api_key, &mut tools.tavily_api_key];
        for profile in &mut model.profiles {
            all.push(&mut profile.api_key);
            all.extend(profile.headers.values_mut());
        }
        for server in &mut tools.mcp_servers {
            all.extend([&mut server.auth.token, &mut server.auth.client_secret]);
            all.extend(server.env.values_mut().chain(server.headers.values_mut()));
        }
        all.extend(
            plugins
                .iter_mut()
                .flat_map(|plugin| plugin.variables.values_mut()),
        );
        all
    }

    fn active_api_profile(&self) -> Option<&ApiProfile> {
        (self.model.provider == ModelProvider::Api)
            .then(|| self.model.active())
            .flatten()
    }

    fn normalize_profiles(&mut self) {
        let model = &mut self.model;
        let legacy_model = std::mem::take(&mut model.api_model);
        let legacy_key = std::mem::take(&mut model.api_key);
        let legacy_url = std::mem::take(&mut model.api_base_url);
        if model.profiles.is_empty() && !(legacy_model.is_empty() && legacy_key.is_empty()) {
            model.profiles.push(ApiProfile {
                id: "default".to_string(),
                name: "API par défaut".to_string(),
                base_url: if legacy_url.trim().is_empty() {
                    DEFAULT_API_BASE_URL.to_string()
                } else {
                    legacy_url
                },
                api_key: legacy_key,
                model: legacy_model,
                ..ApiProfile::default()
            });
        }

        let mut seen = std::collections::HashSet::new();
        for (index, profile) in model.profiles.iter_mut().enumerate() {
            profile.id = profile.id.trim().to_string();
            if profile.id.is_empty() || !seen.insert(profile.id.clone()) {
                profile.id = format!("api-{}", index + 1);
                seen.insert(profile.id.clone());
            }
            profile.name = profile.name.trim().to_string();
            if profile.name.is_empty() {
                profile.name = format!("Profil API {}", index + 1);
            }
            profile.base_url = profile.base_url.trim().trim_end_matches('/').to_string();
            profile.model = profile.model.trim().to_string();
            profile.api_key = profile.api_key.trim().to_string();
            profile.context_window = profile.context_window.clamp(2_048, 2_000_000);
            profile.max_steps = profile.max_steps.min(MAX_STEPS_LIMIT);
            if profile.max_tokens != 0 {
                profile.max_tokens = profile.max_tokens.clamp(64, 128_000);
            }
            profile.normalize_models();
        }
        if model.active().is_none() {
            model.active_profile = model
                .profiles
                .first()
                .map(|profile| profile.id.clone())
                .unwrap_or_default();
        }
    }
}

/// The settings in the text of a file, their keys opened. None: not readable.
pub fn parse(data: &[u8]) -> Option<Config> {
    // Notepad and PowerShell 5.1 write a UTF-8 BOM that serde_json rejects.
    let mut cfg: Config =
        serde_json::from_slice(data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data)).ok()?;
    cfg.secrets()
        .into_iter()
        .for_each(|value| *value = crate::vault::reveal(value));
    Some(cfg)
}

/// Loads the configuration, falling back to defaults on error. The flag is
/// false when the file exists but could not be read (sharing violation,
/// rights): saving the defaults then would erase the user's settings.
pub fn load(path: &std::path::Path) -> (Config, bool) {
    let mut safe_to_save = true;
    // Another program (antivirus, sync) may hold the file for a moment: try again before giving up.
    let mut read = std::fs::read(path);
    for _ in 0..4 {
        match &read {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                std::thread::sleep(std::time::Duration::from_millis(250));
                read = std::fs::read(path);
            }
            _ => break,
        }
    }
    let mut cfg = match read {
        Ok(data) => {
            parse(&data).unwrap_or_else(|| {
                // Defaults get saved over the file later: keep the user's copy.
                let _ = std::fs::copy(path, path.with_extension("json.invalid"));
                Config::default()
            })
        }
        Err(error) => {
            safe_to_save = error.kind() == std::io::ErrorKind::NotFound;
            Config::default()
        }
    };
    cfg.normalize();
    (cfg, safe_to_save)
}

/// Persists the configuration with owner-only permissions (Unix).
pub fn save(path: &std::path::Path, cfg: &Config) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut cfg = cfg.clone();
    cfg.secrets()
        .into_iter()
        .for_each(|value| *value = crate::vault::close(value));
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&cfg)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    // rename replaces the target on Windows too: the old file stays until then.
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests;
