use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
    /// What the user decided about the installed plugins.
    pub plugins: Vec<crate::plugins::PluginSettings>,
    /// Agion on the phone, over the home network.
    pub phone: PhoneConfig,
    /// Project of the conversation being run, set for one run and never saved.
    #[serde(skip)]
    pub run_project: Option<ProjectConfig>,
    /// The conversation being run is a free talk. Never saved either.
    #[serde(skip)]
    pub run_chat: bool,
}

/// Agion followed from a phone.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PhoneConfig {
    pub enabled: bool,
    /// Secret of the address given to the phone. Emptied, it is made anew.
    pub token: String,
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
    pub repeat: String,
    /// HH:MM, local time.
    pub time: String,
    /// 1 = Monday to 7 = Sunday.
    pub days: Vec<u8>,
    pub hours: u32,
    /// Times before this moment (ms) are not owed: its creation, or the last
    /// change of its times. Set when the settings are saved.
    pub since: i64,
    /// Project its conversations are filed under: they work in its folder,
    /// with its instructions. Empty for none.
    pub project: String,
    /// Approval mode of the run it starts. None follows the settings.
    pub approval: Option<ApprovalMode>,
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
            since: 0,
            project: String::new(),
            approval: None,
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
const PROVIDER_HOSTS: [&str; 5] = [
    "openrouter.ai",
    "api.commandcode.ai",
    "api.fireworks.ai",
    "router.huggingface.co",
    "api.cloudflare.com",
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
    /// Sends earlier reasoning back with the history. Some APIs (DeepSeek)
    /// reject a tool conversation without it.
    pub keep_reasoning: bool,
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
    /// A provider, and the models the user changed something of there. The
    /// fields above are those of the one in use. None: an API.
    pub models: Option<Vec<ProviderModel>>,
}

/// Stands for an address in the connection of Claude Code, which is a program.
pub const CLAUDE_CODE: &str = "claude-code:";

/// Whether a URL points at this computer.
pub fn is_loopback(url: &str) -> bool {
    let rest = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest);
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

    /// Its conversations are held by the Claude Code of this computer.
    pub fn is_claude_code(&self) -> bool {
        self.base_url == CLAUDE_CODE
    }

    /// Cleans the models set at a provider, and takes on the one in use.
    fn normalize_models(&mut self) {
        let known = PROVIDER_HOSTS.iter().any(|host| self.base_url.contains(&format!("//{host}/")));
        if self.models.is_none() && known {
            self.models = Some(vec![ProviderModel {
                name: self.model.clone(),
                context_window: self.context_window,
            }]);
        }
        let Some(models) = &mut self.models else { return };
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
            text_only: false,
            max_steps: 0,
            max_tokens: 0,
            headers: Default::default(),
            messages_api: false,
            models: None,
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
        (&self.tool, &self.target, &self.folder) == (&other.tool, &other.target, &other.folder)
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
    /// Runs Python and shell under a macOS Seatbelt sandbox (network denied).
    pub sandbox_enabled: bool,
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
    /// Takes over a conversation whose model reached its usage limit. None: it waits.
    pub fallback: Option<crate::sessions::SessionModel>,
    /// Reads the changes of a request before the agent ends. None: nobody does.
    pub reviewer: Option<crate::sessions::SessionModel>,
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
            // macOS Seatbelt is validated. Windows AppContainer is experimental:
            // GitHub runners expose no usable backend, so do not enable it by
            // default and break Python/shell on unsupported Windows hosts.
            sandbox_enabled: cfg!(target_os = "macos"),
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
            context_limit: 200_000,
            fallback: None,
            reviewer: None,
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
    /// Dictation: the microphone's voice becomes text with Whisper, kept loaded.
    pub voice: bool,
    /// Language Whisper listens for: "fr", "en" or "auto".
    pub voice_language: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        let starter = |label: &str, text: &str| Starter { label: label.into(), text: text.into() };
        Self {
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
            voice_language: "fr".to_string(),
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

pub fn default_workspace() -> PathBuf {
    dirs::document_dir()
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
                    || self
                        .server
                        .extra_args
                        .iter()
                        .any(|arg| matches!(arg.trim(), "--mmproj" | "-mm" | "--mmproj-url" | "-mmu"))
            }
            ModelProvider::Api => self.model.active().is_some_and(|profile| !profile.text_only),
        }
    }

    /// Whether earlier reasoning goes back to the model with the history.
    /// A local profile decides alone: old reasoning can quote instructions that
    /// no longer apply (plan mode), and it breaks the server's prompt cache.
    pub fn preserve_reasoning(&self) -> bool {
        match self.active_api_profile() {
            Some(profile) if profile.is_local() => profile.keep_reasoning,
            Some(profile) => self.agent.preserve_reasoning || profile.keep_reasoning,
            None => self.agent.preserve_reasoning,
        }
    }

    /// How long the service keeps a conversation in its cache once nothing reads
    /// it, in milliseconds. None for a model of this computer: reading costs nothing.
    // shortcut: documented durations, by family of models; a setting per provider if one differs.
    pub fn cache_life(&self) -> Option<i64> {
        const MINUTE: i64 = 60_000;
        let profile = self.active_api_profile().filter(|profile| !profile.is_local())?;
        let model = profile.model.to_lowercase();
        Some(if profile.messages_api || model.contains("claude") {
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
        self.agent.fallback.as_ref().filter(|other| (&other.profile, &other.model) != (&current.profile, &current.model))
    }

    /// Steps per message. A local model has its own (0 = LOCAL_STEPS);
    /// a remote one may override the agent setting.
    pub fn max_steps(&self) -> u32 {
        if self.model.provider == ModelProvider::Local {
            return if self.server.max_steps == 0 { LOCAL_STEPS } else { self.server.max_steps };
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

    /// Tools, tokens and connections go by name: a repeat becomes name-2, name-3..., like fromPreset.
    fn rename_duplicate_mcp_servers(&mut self) {
        let all: std::collections::HashSet<String> =
            self.tools.mcp_servers.iter().map(|server| server.name.clone()).collect();
        let mut taken = std::collections::HashSet::new();
        for server in &mut self.tools.mcp_servers {
            if server.name.is_empty() || taken.insert(server.name.clone()) {
                continue;
            }
            let base = server.name.clone();
            let mut n = 2;
            while all.contains(&format!("{base}-{n}")) || taken.contains(&format!("{base}-{n}")) {
                n += 1;
            }
            server.name = format!("{base}-{n}");
            taken.insert(server.name.clone());
        }
    }

    /// Clamp user-provided values and make paths absolute.
    pub fn normalize(&mut self) {
        self.normalize_server();
        self.normalize_profiles();
        self.normalize_agent();
        self.normalize_paths();
        self.normalize_projects();
        self.normalize_tasks();
        self.normalize_tools();
        self.normalize_ui();
        if self.phone.enabled && self.phone.token.len() < 32 {
            let part = || uuid::Uuid::new_v4().simple().to_string();
            self.phone.token = part() + &part();
        }
    }

    fn normalize_server(&mut self) {
        let server = &mut self.server;
        server.ctx = server.ctx.clamp(512, 262_144);
        server.parallel = server.parallel.clamp(1, 16);
        server.threads = server.threads.min(256);
        server.gpu_layers = server.gpu_layers.clamp(-1, 999);
        server.startup_timeout_secs = server.startup_timeout_secs.clamp(10, 3600);
        server.idle_unload_minutes = server.idle_unload_minutes.min(24 * 60);
        server.max_steps = server.max_steps.min(MAX_STEPS_LIMIT);
        if server.max_tokens != 0 {
            server.max_tokens = server.max_tokens.clamp(64, server.ctx / 4);
        }
        if !matches!(server.kv_cache_type.as_str(), "f16" | "q8_0" | "q4_0") {
            server.kv_cache_type = "f16".to_string();
        }
        if server.port < 1024 {
            server.port = 18080;
        }
    }

    fn normalize_agent(&mut self) {
        let agent = &mut self.agent;
        let profiles = &self.model.profiles;
        agent.subagent_models.retain(|rule| {
            rule.profile == LOCAL_CONNECTION || profiles.iter().any(|profile| profile.id == rule.profile)
        });
        agent.hooks.retain(|hook| !hook.command.trim().is_empty());
        agent.always_allow.retain(|rule| !rule.tool.trim().is_empty());
        agent.custom_instructions =
            crate::tools::truncate_chars(agent.custom_instructions.trim(), INSTRUCTIONS_CHARS).0;
        agent.max_steps = agent.max_steps.clamp(1, MAX_STEPS_LIMIT);
        agent.temperature = agent.temperature.clamp(0.0, 2.0);
        agent.top_p = agent.top_p.clamp(0.01, 1.0);
        // 0 means automatic, sized from the context window.
        if agent.max_tokens != 0 {
            agent.max_tokens = agent.max_tokens.clamp(64, 128_000);
        }
        agent.max_tool_output_chars = agent.max_tool_output_chars.clamp(1_000, 200_000);
        // Claude Code takes no less.
        if agent.context_limit != 0 {
            agent.context_limit = agent.context_limit.clamp(100_000, 2_000_000);
        }
        if !EFFORTS.contains(&agent.reasoning_effort.as_str()) {
            agent.reasoning_effort = "medium".to_string();
        }
    }

    /// The workspace and the local model, as absolute paths.
    fn normalize_paths(&mut self) {
        if self.agent.workspace.trim().is_empty() {
            self.agent.workspace = default_workspace().to_string_lossy().to_string();
        } else {
            self.agent.workspace = expand_tilde(&self.agent.workspace)
                .to_string_lossy()
                .to_string();
        }
        if let Some(model) = self.model_path.take() {
            let model = model.trim().to_string();
            self.model_path = if model.is_empty() {
                None
            } else {
                Some(expand_tilde(&model).to_string_lossy().to_string())
            };
        }
    }

    /// One entry per id. A task without a request is kept, and never starts.
    /// Runs after the projects are cleaned: a task follows only one of them.
    fn normalize_tasks(&mut self) {
        let mut ids = std::collections::HashSet::new();
        let projects = &self.projects;
        self.scheduled_tasks.truncate(MAX_TASKS);
        self.scheduled_tasks.retain_mut(|task| {
            task.project = task.project.trim().to_string();
            if !projects.iter().any(|project| project.name == task.project) {
                task.project.clear();
            }
            task.name = crate::tools::truncate_chars(task.name.trim(), 60).0;
            task.prompt = crate::tools::truncate_chars(task.prompt.trim(), INSTRUCTIONS_CHARS).0;
            if task.id.trim().is_empty() {
                task.id = uuid::Uuid::new_v4().to_string();
            }
            if task.repeat != "hours" {
                task.repeat = "days".into();
            }
            if crate::schedule::parse_time(&task.time).is_none() {
                task.time = "09:00".into();
            }
            task.days.retain(|day| (1..=7).contains(day));
            task.days.sort_unstable();
            task.days.dedup();
            // No day at all would never start: every day instead.
            if task.days.is_empty() {
                task.days = (1..=7).collect();
            }
            task.hours = task.hours.clamp(1, 168);
            ids.insert(task.id.clone())
        });
    }

    /// One entry per name: an empty or repeated one would be ambiguous.
    fn normalize_projects(&mut self) {
        let mut names = std::collections::HashSet::new();
        self.projects.retain_mut(|project| {
            project.name = project.name.trim().to_string();
            project.instructions =
                crate::tools::truncate_chars(project.instructions.trim(), INSTRUCTIONS_CHARS).0;
            project.workspace = project.workspace.trim().to_string();
            !project.name.is_empty() && names.insert(project.name.clone())
        });
    }

    fn normalize_tools(&mut self) {
        let tools = &mut self.tools;
        tools.max_results = tools.max_results.clamp(1, 10);
        if !matches!(
            tools.web_provider.as_str(),
            "duckduckgo" | "brave" | "tavily" | "searxng"
        ) {
            tools.web_provider = "duckduckgo".to_string();
        }
        tools.disabled.retain(|name| !name.trim().is_empty());
        tools.disabled.sort();
        tools.disabled.dedup();
        self.rename_duplicate_mcp_servers();
    }

    fn normalize_ui(&mut self) {
        let ui = &mut self.ui;
        // A starter needs both its button and its request.
        ui.starters = std::mem::take(&mut ui.starters)
            .into_iter()
            .map(|starter| Starter {
                label: crate::tools::truncate_chars(starter.label.trim(), 40).0,
                text: crate::tools::truncate_chars(starter.text.trim(), 2000).0,
            })
            .filter(|starter| !starter.label.is_empty() && !starter.text.is_empty())
            .take(MAX_STARTERS)
            .collect();
        if !matches!(ui.theme.as_str(), "system" | "dark" | "light") {
            ui.theme = "system".to_string();
        }
        if !matches!(ui.chat_width.as_str(), "narrow" | "medium" | "large") {
            ui.chat_width = "medium".to_string();
        }
        if !matches!(
            ui.palette.as_str(),
            "sable" | "ardoise" | "mousse" | "encre" | "lagon" | "lavande" | "pivoine" | "miel"
        ) {
            ui.palette = "sable".to_string();
        }
        let accent = ui.accent.strip_prefix('#').unwrap_or_default();
        if accent.len() != 6 || !accent.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            ui.accent.clear();
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelCandidate {
    pub path: String,
    pub name: String,
    pub size: u64,
    /// Directory the file was found in.
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    pub path: String,
    pub exists: bool,
    pub size: u64,
    pub name: String,
    pub error: Option<String>,
}

pub fn model_info(path: &str) -> ModelInfo {
    let p = expand_tilde(path);
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string());
    match std::fs::metadata(&p) {
        Ok(meta) if meta.is_file() => ModelInfo {
            path: p.to_string_lossy().to_string(),
            exists: true,
            size: meta.len(),
            name,
            error: None,
        },
        Ok(_) => ModelInfo {
            path: p.to_string_lossy().to_string(),
            exists: false,
            size: 0,
            name,
            error: Some("Ce chemin n'est pas un fichier".into()),
        },
        Err(e) => ModelInfo {
            path: p.to_string_lossy().to_string(),
            exists: false,
            size: 0,
            name,
            error: Some(e.to_string()),
        },
    }
}

/// Scans conventional folders (Downloads, Desktop, Documents, app models) for
/// GGUF files. The scan is shallow and skips heavy directories so it stays fast.
pub fn discover_models(extra_dirs: &[PathBuf]) -> Vec<ModelCandidate> {
    use std::collections::HashSet;

    let mut roots: Vec<(PathBuf, &'static str, usize)> = extra_dirs
        .iter()
        .map(|d| (d.clone(), "Dossier Agion", 2usize))
        .collect();

    if let Some(d) = dirs::download_dir() {
        roots.push((d, "Téléchargements", 4));
    }
    if let Some(d) = dirs::desktop_dir() {
        roots.push((d, "Bureau", 4));
    }
    if let Some(d) = dirs::document_dir() {
        roots.push((d, "Documents", 3));
    }
    if let Some(home) = dirs::home_dir() {
        for (sub, label) in [("Models", "Modèles"), ("models", "Modèles")] {
            roots.push((home.join(sub), label, 2));
        }
        roots.push((home.clone(), "Dossier personnel", 1));
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut visited_roots = HashSet::new();
    for (dir, source, max_depth) in roots {
        let key = dir.to_string_lossy().to_string();
        if !visited_roots.insert(key) {
            continue;
        }
        scan_models_in(&dir, max_depth, source, &mut seen, &mut out);
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.size));
    out
}

fn scan_models_in(
    dir: &std::path::Path,
    max_depth: usize,
    source: &str,
    seen: &mut std::collections::HashSet<String>,
    out: &mut Vec<ModelCandidate>,
) {
    if !dir.is_dir() {
        return;
    }
    let walker = walkdir::WalkDir::new(dir)
        .max_depth(max_depth)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            if name.starts_with('.') {
                return false;
            }
            if entry.file_type().is_dir()
                && matches!(
                    name.as_ref(),
                    "node_modules"
                        | "target"
                        | "build"
                        | "Library"
                        | "AppData"
                        | "__pycache__"
                        | "Pods"
                        | "vendor"
                        | "git"
                )
            {
                return false;
            }
            true
        });

    for entry in walker.flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gguf"))
            != Some(true)
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        // The image part of a multimodal model does not run alone.
        if entry.file_name().to_string_lossy().to_lowercase().contains("mmproj") {
            continue;
        }
        // Ignore tokenizer/vocab test files shipped by llama.cpp.
        if meta.len() < 100 * 1024 * 1024 {
            continue;
        }
        let key = path.to_string_lossy().to_string();
        if !seen.insert(key.clone()) {
            continue;
        }
        out.push(ModelCandidate {
            path: key,
            name: path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            size: meta.len(),
            source: source.to_string(),
        });
    }
}

fn model_is_quantized(name: &str, size: u64) -> bool {
    let name = name.to_lowercase();
    let named = ["q2", "q3", "q4", "q5", "q6", "q8", "iq2", "iq3", "iq4"]
        .iter()
        .any(|marker| name.contains(marker));
    named || (size > 0 && size < 8 * 1024 * 1024 * 1024)
}

fn model_score(candidate: &ModelCandidate, windows: bool) -> i64 {
    let name = candidate.name.to_lowercase();
    let mut score: i64 = 0;
    if name.contains("olala") {
        score += 500;
    }
    let quantized = model_is_quantized(&name, candidate.size);
    if windows {
        if quantized {
            score += 1000;
        }
        if name.contains("q5") {
            score += 200;
        } else if name.contains("q6") {
            score += 120;
        } else if name.contains("q4") {
            score += 80;
        }
    } else {
        if name.contains("bf16") {
            score += 1000;
        }
        if candidate.size > 8 * 1024 * 1024 * 1024 {
            score += 400;
        }
    }
    // Size only breaks ties: in GiB it stays below every bonus above (in MiB a
    // 13 GB bf16 outscored the quantized bonus on Windows).
    score + (candidate.size / (1024 * 1024 * 1024)) as i64
}

/// Picks the most suitable model for this platform (bf16/Metal on macOS,
/// quantized/CPU on Windows when available).
pub fn pick_model_for_platform(candidates: &[ModelCandidate]) -> Option<ModelCandidate> {
    let windows = cfg!(windows);
    candidates
        .iter()
        .filter(|candidate| candidate.size > 100 * 1024 * 1024)
        .max_by_key(|candidate| model_score(candidate, windows))
        .cloned()
}

/// Hard-links (or copies) a model into Agion's models directory so that the
/// original download folder can be removed after the first launch.
pub fn import_model(
    models_dir: &std::path::Path,
    source: &std::path::Path,
) -> Result<PathBuf, String> {
    let source = std::fs::canonicalize(source).map_err(|e| format!("model introuvable : {e}"))?;
    let metadata = std::fs::metadata(&source).map_err(|e| format!("model illisible : {e}"))?;
    if !metadata.is_file() {
        return Err("le chemin du model n'est pas un fichier".into());
    }
    std::fs::create_dir_all(models_dir).map_err(|e| format!("dossier models : {e}"))?;
    let canonical_dir =
        std::fs::canonicalize(models_dir).unwrap_or_else(|_| models_dir.to_path_buf());
    if source.starts_with(&canonical_dir) {
        return Ok(source);
    }

    let file_name = source
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .ok_or_else(|| "nom de model invalide".to_string())?;
    let mut destination = canonical_dir.join(&file_name);
    if destination.exists() {
        if let Ok(existing) = std::fs::metadata(&destination) {
            if existing.len() == metadata.len() {
                return Ok(destination);
            }
        }
        let stem = source
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "modele".to_string());
        destination = canonical_dir.join(format!("{stem}-{}.gguf", metadata.len()));
    }

    match std::fs::hard_link(&source, &destination) {
        Ok(()) => Ok(destination),
        Err(_) => {
            // Different volume (USB drive, network share...): copy instead.
            std::fs::copy(&source, &destination)
                .map_err(|e| format!("copie du model impossible : {e}"))?;
            Ok(destination)
        }
    }
}

fn total_ram_bytes() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        String::from_utf8_lossy(&output.stdout).trim().parse().ok()
    }
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kb * 1024);
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let output = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
            ])
            .creation_flags(crate::server::CREATE_NO_WINDOW) // no console flash from the GUI app
            .output()
            .ok()?;
        String::from_utf8_lossy(&output.stdout).trim().parse().ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

/// Chooses safe server defaults for an automatically imported model.
pub fn apply_model_defaults(cfg: &mut Config, model: &std::path::Path) {
    let name = model
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let size = std::fs::metadata(model).map(|m| m.len()).unwrap_or(0);
    let quantized = model_is_quantized(&name, size);
    let ram = total_ram_bytes();
    let gb = 1024u64 * 1024 * 1024;
    // If the RAM probe fails on Windows, be conservative and assume low RAM.
    let low_ram = ram.map(|r| r < 12 * gb).unwrap_or(cfg!(windows));
    let medium_ram = ram.map(|r| r < 24 * gb).unwrap_or(false);

    cfg.server.parallel = 1;
    if cfg!(target_os = "macos") {
        if quantized {
            cfg.server.gpu_layers = 0;
            cfg.server.kv_cache_type = "q8_0".into();
            cfg.server.no_repack = false;
            cfg.server.lazy_mode = low_ram;
            if low_ram {
                cfg.server.ctx = cfg.server.ctx.min(8192);
            }
        } else if medium_ram {
            // bf16 + Metal does not fit in 16 GB unified memory.
            cfg.server.gpu_layers = 0;
            cfg.server.kv_cache_type = "q8_0".into();
            cfg.server.lazy_mode = true;
            cfg.server.ctx = cfg.server.ctx.min(8192);
        } else {
            cfg.server.gpu_layers = 99;
            cfg.server.kv_cache_type = "f16".into();
            cfg.server.lazy_mode = false;
            cfg.server.no_repack = false;
        }
    } else {
        cfg.server.gpu_layers = 0;
        cfg.server.no_repack = true;
        cfg.server.kv_cache_type = "q8_0".into();
        // Windows/Linux: q5 on 8 GB and bf16 on 16 GB need lazy experts.
        cfg.server.lazy_mode = (low_ram && size > 4 * gb) || (!quantized && medium_ram);
        if cfg.server.lazy_mode {
            cfg.server.ctx = cfg.server.ctx.min(8192);
        }
    }
    cfg.normalize();
}

/// Imports a model automatically when the configured path is missing.
pub fn auto_import_model(models_dir: &std::path::Path, cfg: &mut Config) -> Option<PathBuf> {
    let configured_ok = cfg
        .model_path
        .as_deref()
        .map(|path| std::path::Path::new(path).is_file())
        .unwrap_or(false);
    if configured_ok {
        return None;
    }
    // The user removed the local model and answers with an API: keep it removed.
    if cfg.model_path.is_none() && matches!(cfg.model.provider, ModelProvider::Api) {
        return None;
    }
    let candidates = discover_models(&[models_dir.to_path_buf()]);
    let picked = pick_model_for_platform(&candidates)?;
    let imported = import_model(models_dir, std::path::Path::new(&picked.path)).ok()?;
    cfg.model_path = Some(imported.to_string_lossy().to_string());
    apply_model_defaults(cfg, &imported);
    Some(imported)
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
            // Notepad and PowerShell 5.1 write a UTF-8 BOM that serde_json rejects.
            let json = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data);
            serde_json::from_slice::<Config>(json).unwrap_or_else(|_| {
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
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(cfg)?)?;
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
mod tests {
    use super::*;

    #[test]
    fn repeated_mcp_server_names_get_a_number() {
        let mut cfg = Config::default();
        let named = |name: &str| McpServer { name: name.into(), ..Default::default() };
        cfg.tools.mcp_servers = ["gmail", "gmail", "gmail-2", "gmail", "", ""].map(named).to_vec();
        cfg.normalize();
        let names: Vec<&str> = cfg.tools.mcp_servers.iter().map(|server| server.name.as_str()).collect();
        assert_eq!(names, ["gmail", "gmail-3", "gmail-2", "gmail-4", "", ""]);
    }

    #[test]
    fn loads_a_bom_config_and_keeps_an_unreadable_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut cfg = Config::default();
        cfg.agent.max_steps = 7;
        let mut data = b"\xEF\xBB\xBF".to_vec();
        data.extend(serde_json::to_vec(&cfg).unwrap());
        std::fs::write(&path, data).unwrap();
        assert_eq!(load(&path).0.agent.max_steps, 7);

        std::fs::write(&path, "{ broken").unwrap();
        let (loaded, safe_to_save) = load(&path);
        assert_eq!(loaded.agent.max_steps, Config::default().agent.max_steps);
        assert!(safe_to_save);
        assert_eq!(
            std::fs::read_to_string(path.with_extension("json.invalid")).unwrap(),
            "{ broken"
        );
    }

    #[test]
    fn only_a_missing_config_may_be_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(&dir.path().join("absent.json")).1);
        // Un dossier à la place du fichier : la lecture échoue sans NotFound.
        let unreadable = dir.path().join("config.json");
        std::fs::create_dir(&unreadable).unwrap();
        assert!(!load(&unreadable).1);
    }

    #[test]
    fn an_unknown_look_goes_back_to_the_default_one() {
        let mut config = Config::default();
        config.ui.palette = "fluo".into();
        config.ui.accent = "red;}".into();
        config.normalize();
        assert_eq!((config.ui.palette.as_str(), config.ui.accent.as_str()), ("sable", ""));
        config.ui.palette = "miel".into();
        config.ui.accent = "#3B82c4".into();
        config.normalize();
        assert_eq!((config.ui.palette.as_str(), config.ui.accent.as_str()), ("miel", "#3B82c4"));
    }

    #[test]
    fn normalizes_out_of_range_values() {
        let mut cfg = Config::default();
        cfg.server.ctx = 10;
        cfg.server.parallel = 100;
        cfg.agent.max_steps = 0;
        cfg.agent.context_limit = 10;
        cfg.agent.temperature = 5.0;
        cfg.agent.reasoning_effort = "extreme".into();
        cfg.tools.max_results = 99;
        cfg.normalize();
        assert_eq!(cfg.server.ctx, 512);
        assert_eq!(cfg.server.parallel, 16);
        assert_eq!(cfg.agent.max_steps, 1);
        assert_eq!(cfg.agent.temperature, 2.0);
        assert_eq!(cfg.agent.reasoning_effort, "medium");
        assert_eq!(cfg.agent.context_limit, 100_000);
        // A conversation never grows past the limit, nor past the window.
        cfg.server.ctx = 400_000;
        assert_eq!(cfg.context_room(), 100_000);
        cfg.agent.context_limit = 0;
        assert_eq!(cfg.context_room(), 400_000);
        cfg.server.ctx = 8_192;
        cfg.agent.context_limit = 200_000;
        assert_eq!(cfg.context_room(), 8_192);
        assert_eq!(cfg.tools.max_results, 10);
    }

    #[test]
    fn migrates_the_single_endpoint_config() {
        let raw = r#"{"model":{"provider":"api","api_base_url":" https://example.test/v1/ ","api_model":" model-x ","api_key":"k"}}"#;
        let mut cfg: Config = serde_json::from_str(raw).unwrap();
        cfg.normalize();
        let profile = cfg.model.active().expect("profil migré");
        assert_eq!(profile.base_url, "https://example.test/v1");
        assert_eq!(profile.model, "model-x");
        assert_eq!(profile.api_key, "k");
        let saved = serde_json::to_value(&cfg).unwrap();
        assert!(saved["model"].get("api_key").is_none());
    }

    #[test]
    fn keeps_profiles_and_falls_back_to_the_first() {
        let mut cfg = Config::default();
        cfg.model.provider = ModelProvider::Api;
        cfg.model.profiles = vec![
            ApiProfile {
                id: "openai".into(),
                base_url: "https://api.openai.com/v1/".into(),
                model: "gpt-4.1".into(),
                ..ApiProfile::default()
            },
            ApiProfile {
                id: "ollama".into(),
                base_url: "http://127.0.0.1:11434/v1".into(),
                model: "llama3.1".into(),
                context_window: 8_192,
                ..ApiProfile::default()
            },
        ];
        cfg.model.active_profile = "ollama".into();
        cfg.normalize();
        assert_eq!(cfg.model.active().unwrap().model, "llama3.1");
        assert_eq!(cfg.context_window(), 8_192);
        assert_eq!(cfg.model.profiles[0].base_url, "https://api.openai.com/v1");
        cfg.model.active_profile = "gone".into();
        cfg.normalize();
        assert_eq!(cfg.model.active_profile, "openai");
    }

    #[test]
    fn a_provider_keeps_what_was_set_for_its_models() {
        // Connected as an API before providers existed.
        let raw = r#"{"model":{"provider":"api","active_profile":"c","profiles":[
            {"id":"c","base_url":"https://api.commandcode.ai/provider/v1","model":"petit","context_window":64000,"vision":true},
            {"id":"d","base_url":"https://api.deepseek.com","model":"flash"}]}}"#;
        let mut cfg: Config = serde_json::from_str(raw).unwrap();
        cfg.normalize();
        let petit = ProviderModel { name: "petit".into(), context_window: 64_000 };
        assert_eq!(cfg.model.profiles[0].models, Some(vec![petit.clone()]));
        assert_eq!(cfg.model.profiles[1].models, None);

        let grand = ProviderModel { name: " grand ".into(), ..Default::default() };
        cfg.model.profiles[0].models = Some(vec![grand.clone(), grand]);
        cfg.normalize();
        let used = &cfg.model.profiles[0];
        assert_eq!(used.models.as_ref().unwrap().len(), 1);
        // Nothing is set for the one in use: it stays as it is.
        assert_eq!((used.model.as_str(), used.context_window), ("petit", 64_000));
        cfg.model.profiles[0].model = "grand".into();
        cfg.normalize();
        let used = &cfg.model.profiles[0];
        assert_eq!(used.context_window, 128_000);
        // Images were off unless asked for: they are now on everywhere.
        cfg.model.active_profile = "d".into();
        assert!(cfg.vision());
    }

    #[test]
    fn imports_model_into_models_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("Olala-test.gguf");
        std::fs::write(&source, b"fake model").unwrap();
        let models = tmp.path().join("models");
        let dest = import_model(&models, &source).unwrap();
        assert!(dest.is_file());
        assert_eq!(std::fs::read(&dest).unwrap(), b"fake model");
        // Importing twice is idempotent.
        let again = import_model(&models, &source).unwrap();
        assert_eq!(dest, again);
    }

    #[test]
    fn scheduled_tasks_are_cleaned_when_saved() {
        let task = |id: &str| ScheduledTask { id: id.into(), prompt: "Résume".into(), ..Default::default() };
        let mut cfg = Config {
            scheduled_tasks: vec![
                ScheduledTask {
                    name: "  Veille ".into(),
                    repeat: "jamais".into(),
                    time: "25:99".into(),
                    days: vec![9, 5, 1, 5, 0],
                    hours: 0,
                    ..task("a")
                },
                // Same id: ambiguous, the first is kept.
                task("a"),
                ScheduledTask { days: Vec::new(), time: "7:05".into(), hours: 9_999, repeat: "hours".into(), ..task("") },
            ],
            ..Default::default()
        };
        cfg.normalize();
        let [first, second] = cfg.scheduled_tasks.as_slice() else {
            panic!("{:?}", cfg.scheduled_tasks);
        };
        assert_eq!((first.name.as_str(), first.repeat.as_str(), first.time.as_str()), ("Veille", "days", "09:00"));
        assert_eq!((first.days.as_slice(), first.hours), (&[1, 5][..], 1));
        assert!(!second.id.is_empty());
        assert_eq!((second.repeat.as_str(), second.time.as_str(), second.hours), ("hours", "7:05", 168));
        assert_eq!(second.days, (1..=7).collect::<Vec<u8>>());
        // A settings file written before tasks existed has none.
        let old: Config = serde_json::from_str("{}").unwrap();
        assert!(old.scheduled_tasks.is_empty());

        // A task follows a project of the settings, or none.
        let project = |name: &str| ProjectConfig { name: name.into(), ..Default::default() };
        cfg.projects = vec![project("Veille")];
        cfg.scheduled_tasks = vec![
            ScheduledTask { project: " Veille ".into(), ..task("a") },
            ScheduledTask { project: "Dissous".into(), ..task("b") },
        ];
        cfg.normalize();
        let followed: Vec<&str> = cfg.scheduled_tasks.iter().map(|task| task.project.as_str()).collect();
        assert_eq!(followed, ["Veille", ""]);
        cfg.scheduled_tasks = (0..30).map(|n| task(&n.to_string())).collect();
        cfg.normalize();
        assert_eq!(cfg.scheduled_tasks.len(), MAX_TASKS);
    }

    #[test]
    fn starters_come_with_defaults_and_are_cleaned_when_saved() {
        let mut cfg = Config::default();
        assert_eq!(cfg.ui.starters.len(), 3);
        // A settings file written before starters existed gets the defaults too.
        let old: UiConfig = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(old.starters, cfg.ui.starters);
        // Emptied on purpose: it stays empty.
        let none: UiConfig = serde_json::from_str(r#"{"starters":[]}"#).unwrap();
        assert!(none.starters.is_empty());

        let starter = |label: &str, text: &str| Starter { label: label.into(), text: text.into() };
        cfg.ui.starters = vec![starter("  Veille ", " Cherche. "), starter("", "sans bouton"), starter("sans demande", " ")];
        cfg.ui.starters.extend((0..8).map(|n| starter(&format!("n{n}"), "x")));
        cfg.normalize();
        assert_eq!(cfg.ui.starters[0], starter("Veille", "Cherche."));
        assert_eq!(cfg.ui.starters.len(), MAX_STARTERS);
        assert!(cfg.ui.starters.iter().all(|s| !s.label.is_empty() && !s.text.is_empty()));
    }

    #[test]
    fn removed_local_model_stays_removed_with_an_api() {
        let tmp = tempfile::tempdir().unwrap();
        // Sparse file above the 100 MB floor, so it would be imported without the guard.
        let model = std::fs::File::create(tmp.path().join("Olala-q5_k_m.gguf")).unwrap();
        model.set_len(101 * 1024 * 1024).unwrap();
        let mut cfg = Config::default();
        cfg.model.provider = ModelProvider::Api;
        assert!(auto_import_model(tmp.path(), &mut cfg).is_none());
        assert!(cfg.model_path.is_none());
    }

    #[test]
    fn quantized_models_use_cpu() {
        let mut cfg = Config::default();
        cfg.server.gpu_layers = 99;
        apply_model_defaults(&mut cfg, std::path::Path::new("Olala-q5_k_m.gguf"));
        assert_eq!(cfg.server.gpu_layers, 0);
        assert_eq!(cfg.server.kv_cache_type, "q8_0");
    }

    #[test]
    fn platform_prefers_the_right_quantization() {
        let bf16 = ModelCandidate {
            path: "/x/Olala-bf16.gguf".into(),
            name: "Olala-bf16.gguf".into(),
            size: 13 * 1024 * 1024 * 1024,
            source: "test".into(),
        };
        let q5 = ModelCandidate {
            path: "/x/Olala-q5_k_m.gguf".into(),
            name: "Olala-q5_k_m.gguf".into(),
            size: 6 * 1024 * 1024 * 1024,
            source: "test".into(),
        };
        let chosen = pick_model_for_platform(&[bf16.clone(), q5.clone()]).unwrap();
        if cfg!(windows) {
            assert_eq!(chosen.name, q5.name);
        } else {
            assert_eq!(chosen.name, bf16.name);
        }
    }

    #[test]
    fn scans_nested_model_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let nested = tmp.path().join("Agion-Mac").join("models");
        std::fs::create_dir_all(&nested).unwrap();
        let model = nested.join("Olala-bf16.gguf");
        let file = std::fs::File::create(&model).unwrap();
        file.set_len(101 * 1024 * 1024).unwrap();
        drop(file);
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        scan_models_in(tmp.path(), 4, "Test", &mut seen, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "Olala-bf16.gguf");
    }

    #[test]
    fn expands_home_paths() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand_tilde("~/x"), home.join("x"));
    }

    #[test]
    fn a_profile_on_this_computer_is_local() {
        let local = |url: &str| ApiProfile { base_url: url.into(), ..ApiProfile::default() }.is_local();
        assert!(local("http://127.0.0.1:8000/v1"));
        assert!(local("http://localhost:11434/v1"));
        assert!(local("http://[::1]:8080/v1"));
        assert!(!local("https://api.deepseek.com"));
        assert!(!local("http://127.example.com/v1"));
        assert!(local("http://127.0.0.2:9000"));
        assert!(!local("http://192.168.1.10:8000/v1"));
    }

    #[test]
    fn a_local_profile_brings_its_own_limits_and_ignores_the_global_reasoning() {
        let mut cfg = Config::default();
        cfg.model.provider = ModelProvider::Api;
        cfg.agent.max_steps = 10;
        cfg.agent.max_tokens = 2048;
        cfg.agent.preserve_reasoning = true;
        cfg.model.profiles = vec![ApiProfile {
            id: "ds4".into(),
            base_url: "http://127.0.0.1:8000/v1".into(),
            model: "m".into(),
            max_steps: 120,
            max_tokens: 16_384,
            ..ApiProfile::default()
        }];
        cfg.model.active_profile = "ds4".into();
        assert_eq!(cfg.max_steps(), 120);
        assert_eq!(cfg.max_tokens(), 16_384);
        assert!(cfg.local_model());
        assert!(!cfg.preserve_reasoning());
        // 0 on a local profile: its own defaults, not the Agent tab's.
        cfg.model.profiles[0].max_steps = 0;
        cfg.model.profiles[0].max_tokens = 0;
        assert_eq!(cfg.max_steps(), LOCAL_STEPS);
        assert_eq!(cfg.max_tokens(), 0);
        // A remote profile at 0 follows the agent settings and the global reasoning switch.
        cfg.model.profiles[0].base_url = "https://api.example.com/v1".into();
        assert_eq!(cfg.max_steps(), 10);
        assert_eq!(cfg.max_tokens(), 2048);
        assert!(cfg.preserve_reasoning());
        assert!(!cfg.local_model());

        // The bundled model has its limits too, whatever the Agent tab says.
        cfg.model.provider = ModelProvider::Local;
        assert_eq!((cfg.max_steps(), cfg.max_tokens()), (LOCAL_STEPS, 0));
        cfg.server.max_steps = 30;
        cfg.server.max_tokens = 2048;
        assert_eq!((cfg.max_steps(), cfg.max_tokens()), (30, 2048));
    }

    #[test]
    fn a_fallback_is_off_by_default_and_never_the_model_in_use() {
        use crate::sessions::SessionModel;
        let mut cfg = Config::default();
        assert!(cfg.takes_over().is_none() && cfg.agent.reviewer.is_none());
        let current = SessionModel::of(&cfg);
        cfg.agent.fallback = Some(current.clone());
        assert!(cfg.takes_over().is_none());
        cfg.agent.fallback = Some(SessionModel { profile: "autre".into(), ..current });
        assert!(cfg.takes_over().is_some());
    }
}
