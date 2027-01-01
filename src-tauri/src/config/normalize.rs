//! Repairs a config read from disk or sent by the interface.

use super::*;

impl Config {
    /// Tools, tokens and connections go by name: a repeat becomes name-2, name-3..., like fromPreset.
    pub(super) fn rename_duplicate_mcp_servers(&mut self) {
        let all: std::collections::HashSet<String> = self
            .tools
            .mcp_servers
            .iter()
            .map(|server| server.name.clone())
            .collect();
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
        self.normalize_limits();
        self.normalize_tools();
        self.normalize_ui();
        if self.phone.enabled && self.phone.token.len() < 32 {
            let part = || uuid::Uuid::new_v4().simple().to_string();
            self.phone.token = part() + &part();
        }
    }

    pub(super) fn normalize_server(&mut self) {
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

    pub(super) fn normalize_agent(&mut self) {
        let agent = &mut self.agent;
        let profiles = &self.model.profiles;
        agent.subagent_models.retain(|rule| {
            rule.profile == LOCAL_CONNECTION
                || profiles.iter().any(|profile| profile.id == rule.profile)
        });
        agent.hooks.retain(|hook| !hook.command.trim().is_empty());
        agent
            .always_allow
            .retain(|rule| !rule.tool.trim().is_empty());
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
    pub(super) fn normalize_paths(&mut self) {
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
    pub(super) fn normalize_tasks(&mut self) {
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
            let folder = task.folder.trim();
            task.folder = if folder.is_empty() {
                String::new()
            } else {
                expand_tilde(folder).display().to_string()
            };
            task.pattern = crate::tools::truncate_chars(task.pattern.trim(), 200).0;
            if !matches!(task.repeat.as_str(), "hours" | "file" | "pull" | "ci") {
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

    pub(super) fn normalize_limits(&mut self) {
        let mut scopes = std::collections::HashSet::new();
        self.limits.retain_mut(|limit| {
            for amount in [&mut limit.alert, &mut limit.stop] {
                *amount = if amount.is_finite() {
                    amount.clamp(0.0, 1e12)
                } else {
                    0.0
                };
            }
            // Only what runs from a start to an end has a duration.
            let timed = matches!(limit.scope.as_str(), "subagent" | "goal" | "task");
            if limit.unit != "tokens" && !(limit.unit == "minutes" && timed) {
                limit.unit = "cost".into();
            }
            (timed || matches!(limit.scope.as_str(), "conversation" | "day"))
                && scopes.insert(limit.scope.clone())
        });
    }

    /// One entry per name: an empty or repeated one would be ambiguous.
    pub(super) fn normalize_projects(&mut self) {
        let mut names = std::collections::HashSet::new();
        self.projects.retain_mut(|project| {
            project.name = project.name.trim().to_string();
            project.instructions =
                crate::tools::truncate_chars(project.instructions.trim(), INSTRUCTIONS_CHARS).0;
            project.workspace = project.workspace.trim().to_string();
            !project.name.is_empty() && names.insert(project.name.clone())
        });
    }

    pub(super) fn normalize_tools(&mut self) {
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

    pub(super) fn normalize_ui(&mut self) {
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
        if !matches!(ui.language.as_str(), "system" | "fr" | "en") {
            ui.language = "system".to_string();
        }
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
        ui.speech_rate = if ui.speech_rate.is_finite() {
            ui.speech_rate.clamp(0.5, 2.0)
        } else {
            1.0
        };
    }
}
