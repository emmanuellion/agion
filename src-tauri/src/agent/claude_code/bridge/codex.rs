//! Codex, by `codex app-server`: requests, answers and notices as JSON lines.

use std::collections::VecDeque;

use super::*;

enum Wait {
    Hello,
    Account,
    Models,
    Limits,
    Thread,
    Turn(String),
    /// A message, or a note of Agion without id. Kept: it goes later if it is refused.
    Steer {
        id: Option<String>,
        text: String,
        kept: bool,
    },
}

/// A request of Codex that waits for Agion.
enum Ask {
    /// Its request, the item, and the files still to be decided.
    Approve {
        request: Value,
        item: String,
        left: usize,
    },
    /// An MCP tool of the user.
    Elicit { request: Value },
    /// A tool of Agion.
    Own {
        request: Value,
        call: String,
        name: String,
        args: Value,
    },
}

pub(in super::super) struct Codex {
    terms: Terms,
    desk: Desk,
    voice: Voice,
    next: u64,
    waits: HashMap<u64, Wait>,
    asks: HashMap<String, Ask>,
    /// The calls each item shows as, by its id.
    items: HashMap<String, Vec<(String, String, Value)>>,
    /// Why an item was refused, which Codex is not told by itself.
    refused: HashMap<String, String>,
    tools: Option<Value>,
    effort: Option<Option<String>>,
    thread: Option<String>,
    turn: Option<String>,
    /// A turn was asked and is not over.
    works: bool,
    /// Messages not sent yet, then those sent and not read.
    waiting: VecDeque<(Option<String>, String)>,
    sent: Vec<(String, String)>,
    /// Tokens Codex counts for the whole conversation, and what of them is told.
    total: [u64; 4],
    counted: [u64; 4],
    limits: Value,
    over: bool,
}

/// `[read, of it from cache, of it written to cache, written]`
fn tokens(told: &Value) -> [u64; 4] {
    [
        "inputTokens",
        "cachedInputTokens",
        "cacheWriteInputTokens",
        "outputTokens",
    ]
    .map(|field| told[field].as_u64().unwrap_or(0))
}

fn usage([read, cached, kept, written]: [u64; 4]) -> Value {
    json!({"input_tokens": read.saturating_sub(cached + kept), "cache_read_input_tokens": cached, "cache_creation_input_tokens": kept, "output_tokens": written})
}

/// A command without the shell Codex runs it in: `/bin/zsh -lc '…'`.
fn bare(command: &str) -> String {
    let Some((shell, rest)) = command
        .split_once(" -lc ")
        .or_else(|| command.split_once(" -c "))
    else {
        return command.into();
    };
    if shell.contains(char::is_whitespace) || !shell.ends_with("sh") {
        return command.into();
    }
    let rest = rest.trim();
    let quoted = |mark: char| {
        rest.strip_prefix(mark)
            .and_then(|rest| rest.strip_suffix(mark))
    };
    if let Some(inside) = quoted('\'') {
        // How a quote is written inside: closed, escaped or in the other kind, opened again.
        return inside.replace("'\\''", "'").replace("'\"'\"'", "'");
    }
    match quoted('"') {
        Some(inside) => inside
            .replace("\\\"", "\"")
            .replace("\\$", "$")
            .replace("\\`", "`")
            .replace("\\\\", "\\"),
        None => rest.into(),
    }
}

/// The calls an item stands for: id, name and arguments, as Claude Code's.
fn calls(item: &Value) -> Vec<(String, String, Value)> {
    let id = item["id"].as_str().unwrap_or_default().to_string();
    match item["type"].as_str().unwrap_or_default() {
        "commandExecution" => {
            let command = bare(item["command"].as_str().unwrap_or_default());
            vec![(
                id,
                "Bash".into(),
                json!({"command": command, "cwd": item["cwd"]}),
            )]
        }
        "fileChange" => {
            let changes = item["changes"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let one = |(at, change): (usize, &Value)| {
                let id = if at == 0 {
                    id.clone()
                } else {
                    format!("{id}#{at}")
                };
                let (path, diff) = (
                    change["path"].as_str().unwrap_or_default(),
                    change["diff"].as_str().unwrap_or_default(),
                );
                match change["kind"]["type"].as_str() {
                    Some("add") => {
                        let whole = if diff.starts_with("@@") {
                            edit("", diff)["new_string"].clone()
                        } else {
                            json!(diff)
                        };
                        (
                            id,
                            "Write".into(),
                            json!({"file_path": path, "content": whole}),
                        )
                    }
                    Some("delete") => (id, "delete_path".into(), json!({"path": path})),
                    _ => match change["kind"]["move_path"].as_str() {
                        Some(to) if diff.is_empty() => (
                            id,
                            "move_path".into(),
                            json!({"source": path, "destination": to}),
                        ),
                        _ => (id, "Edit".into(), edit(path, diff)),
                    },
                }
            };
            changes.iter().enumerate().map(one).collect()
        }
        "mcpToolCall" => {
            let name = format!(
                "mcp__{}__{}",
                item["server"].as_str().unwrap_or_default(),
                item["tool"].as_str().unwrap_or_default()
            );
            vec![(id, name, item["arguments"].clone())]
        }
        "webSearch" => vec![(id, "WebSearch".into(), json!({"query": item["query"]}))],
        _ => Vec::new(),
    }
}

/// What came of an item: its text, and whether it failed.
fn outcome(item: &Value) -> (String, bool) {
    let failed = matches!(item["status"].as_str(), Some("failed" | "declined"));
    match item["type"].as_str().unwrap_or_default() {
        "commandExecution" => {
            let output = item["aggregatedOutput"].as_str().unwrap_or_default();
            match item["exitCode"].as_i64() {
                Some(code) if code != 0 => (format!("Exit code {code}\n{output}"), true),
                _ => (output.into(), failed),
            }
        }
        "fileChange" => (
            if failed {
                "La modification n'a pas été faite."
            } else {
                "Fait."
            }
            .into(),
            failed,
        ),
        "mcpToolCall" => match item["error"]["message"].as_str() {
            Some(error) => (error.into(), true),
            None => {
                let (text, wrong) = answer_text(&json!({"result": item["result"]}));
                (text, failed || wrong)
            }
        },
        _ => (String::new(), failed),
    }
}

impl Codex {
    pub(in super::super) fn new(terms: Terms) -> Self {
        Codex {
            terms,
            desk: Desk::default(),
            voice: Voice::default(),
            next: 0,
            waits: HashMap::new(),
            asks: HashMap::new(),
            items: HashMap::new(),
            refused: HashMap::new(),
            tools: None,
            effort: None,
            thread: None,
            turn: None,
            works: false,
            waiting: VecDeque::new(),
            sent: Vec::new(),
            total: [0; 4],
            counted: [0; 4],
            limits: json!({}),
            over: false,
        }
    }

    fn request(&mut self, wait: Wait, method: &str, params: Value, out: &mut Out) {
        self.next += 1;
        self.waits.insert(self.next, wait);
        out.agent
            .push(json!({"id": self.next, "method": method, "params": params}));
    }

    /// Opens the conversation once the model and the tools are known.
    fn open(&mut self, out: &mut Out) {
        let ready = self.tools.is_some() && self.effort.is_some();
        if !ready
            || self.thread.is_some()
            || self.over
            || self
                .waits
                .values()
                .any(|wait| matches!(wait, Wait::Thread | Wait::Account))
        {
            return;
        }
        let terms = &self.terms;
        let mut config = json!({"features": {"multi_agent": false, "multi_agent_v2": false}});
        if !terms.search {
            config["web_search"] = json!("disabled");
        }
        if !terms.shell {
            config["features"]["shell_tool"] = json!(false);
        }
        if terms.room > 0 {
            config["model_auto_compact_token_limit"] = json!(terms.room);
        }
        let sandbox = match &terms.held {
            _ if terms.reads_only => "read-only",
            Some(others) => {
                if !others.is_empty() {
                    config["sandbox_workspace_write"] = json!({"writable_roots": others});
                }
                "workspace-write"
            }
            None => "danger-full-access",
        };
        let mut params = json!({
            "cwd": terms.folder,
            // Agion decides, by the user's rules: Codex asks for all but plain reads.
            "approvalPolicy": "untrusted",
            "sandbox": sandbox,
            "developerInstructions": terms.rules,
            "config": config,
        });
        if !terms.model.is_empty() {
            params["model"] = json!(terms.model);
        }
        let method = match &terms.resume {
            Some((id, copy)) => {
                params["threadId"] = json!(id);
                params["excludeTurns"] = json!(true);
                if *copy {
                    "thread/fork"
                } else {
                    "thread/resume"
                }
            }
            None => {
                params["dynamicTools"] = self.tools.clone().unwrap_or(json!([]));
                if terms.apart {
                    params["ephemeral"] = json!(true);
                    params["baseInstructions"] = params["developerInstructions"].take();
                }
                "thread/start"
            }
        };
        self.request(Wait::Thread, method, params, out);
    }

    /// Starts the next turn, on the first message that waits.
    fn go(&mut self, out: &mut Out) {
        let Some(thread) = self.thread.clone().filter(|_| !self.works && !self.over) else {
            return;
        };
        let Some((id, text)) = self.waiting.pop_front() else {
            return;
        };
        self.works = true;
        let mut params = json!({"threadId": thread, "input": [{"type": "text", "text": text, "text_elements": []}]});
        if let Some(id) = &id {
            params["clientUserMessageId"] = json!(id);
        }
        if let Some(Some(effort)) = &self.effort {
            params["effort"] = json!(effort);
        }
        self.request(
            Wait::Turn(id.unwrap_or_default()),
            "turn/start",
            params,
            out,
        );
    }

    /// Gives a text to the turn at work.
    fn steer(&mut self, id: Option<String>, text: String, kept: bool, out: &mut Out) {
        let (Some(thread), Some(turn)) = (&self.thread, &self.turn) else {
            if kept {
                self.waiting.push_back((id, text));
            }
            return;
        };
        let mut params = json!({"threadId": thread, "expectedTurnId": turn, "input": [{"type": "text", "text": text, "text_elements": []}]});
        if let Some(id) = &id {
            params["clientUserMessageId"] = json!(id);
            self.sent.push((id.clone(), text.clone()));
        }
        self.request(Wait::Steer { id, text, kept }, "turn/steer", params, out);
    }

    fn read(&mut self, id: &str, out: &mut Out) {
        self.sent.retain(|(sent, _)| sent != id);
        if !id.is_empty() {
            out.talk.push(took(id));
        }
    }

    fn spent(&mut self) -> Value {
        let used = std::array::from_fn(|at| self.total[at].saturating_sub(self.counted[at]));
        self.counted = self.total;
        usage(used)
    }

    fn fail(&mut self, why: &str, limit: bool, out: &mut Out) {
        self.over = true;
        let usage = self.spent();
        self.voice.fail(why, limit, usage, out);
    }

    /// What Codex says of the plan, in Claude Code's words.
    fn windows(&mut self, told: &Value, out: &mut Out) {
        for (field, value) in told.as_object().into_iter().flatten() {
            // Only what changed is told: the rest is null.
            if !value.is_null() || field == "rateLimitReachedType" {
                self.limits[field] = value.clone();
            }
        }
        let reached = !self.limits["rateLimitReachedType"].is_null();
        let mut all = serde_json::Map::new();
        let mut fullest: Option<(f64, Value)> = None;
        for window in ["primary", "secondary"].map(|name| &self.limits[name]) {
            let (Some(used), minutes) = (
                window["usedPercent"].as_f64(),
                window["windowDurationMins"].as_u64().unwrap_or(0),
            ) else {
                continue;
            };
            let name = match minutes {
                300 => "five_hour".to_string(),
                10_080 => "seven_day".to_string(),
                40_000..=45_000 => "month".to_string(),
                minutes => format!("{} h", minutes / 60),
            };
            all.insert(name, json!({"utilization": used / 100.0, "resetsAt": window["resetsAt"], "status": if used >= 100.0 { "rejected" } else { "allowed" }}));
            if fullest.as_ref().is_none_or(|(most, _)| used > *most) {
                fullest = Some((used, window["resetsAt"].clone()));
            }
        }
        if !all.is_empty() {
            let resets = fullest.map(|(_, at)| at);
            out.talk.push(json!({"type": "rate_limit_event", "rate_limit_info": {"status": if reached { "rejected" } else { "allowed" }, "resetsAt": resets, "unifiedWindows": all}}));
        }
    }

    fn answered(&mut self, wait: Wait, line: &Value, out: &mut Out) {
        let result = &line["result"];
        let error = line.get("error").map(|error| {
            error["message"]
                .as_str()
                .unwrap_or("erreur inconnue")
                .to_string()
        });
        match wait {
            Wait::Hello => {
                if let Some(error) = error {
                    return self.fail(&error, false, out);
                }
                out.agent.push(json!({"method": "initialized"}));
                self.request(Wait::Account, "account/read", json!({}), out);
                self.request(Wait::Models, "model/list", json!({"limit": 100}), out);
                if !self.terms.apart {
                    self.request(Wait::Limits, "account/rateLimits/read", json!({}), out);
                }
            }
            Wait::Account => {
                if result["account"].is_null() && result["requiresOpenaiAuth"] == true {
                    return self.fail("il n'est pas connecté. Lance « codex login » dans un terminal, puis réessaie.", false, out);
                }
                self.open(out);
            }
            Wait::Models => {
                let asked = &self.terms.model;
                let model = result["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|model| {
                        model["id"] == asked.as_str() || model["model"] == asked.as_str()
                    });
                let levels: Vec<&str> = model
                    .into_iter()
                    .flat_map(|model| {
                        model["supportedReasoningEfforts"]
                            .as_array()
                            .into_iter()
                            .flatten()
                    })
                    .filter_map(|level| level["reasoningEffort"].as_str())
                    .collect();
                self.effort = Some(nearest(&self.terms.effort, &levels).map(str::to_string));
                self.open(out);
            }
            // Without a plan there is none to tell.
            Wait::Limits => self.windows(&result["rateLimits"], out),
            Wait::Thread => match (error, result["thread"]["id"].as_str()) {
                (None, Some(id)) => {
                    self.thread = Some(id.into());
                    out.talk.push(begins(id));
                    self.go(out);
                }
                (error, _) => {
                    let error =
                        error.unwrap_or_else(|| "il n'a pas ouvert la conversation.".into());
                    let lost = self.terms.resume.is_some()
                        && ["no rollout found", "not found", "invalid thread id"]
                            .iter()
                            .any(|sign| error.to_lowercase().contains(sign));
                    self.fail(
                        &if lost {
                            format!("{LOST_THERE} : {error}")
                        } else {
                            error
                        },
                        false,
                        out,
                    );
                }
            },
            Wait::Turn(id) => match error {
                Some(error) => self.fail(&error, false, out),
                None => {
                    self.turn = self
                        .turn
                        .take()
                        .or_else(|| result["turn"]["id"].as_str().map(str::to_string));
                    self.read(&id, out);
                    // Written before it began.
                    for (id, text) in std::mem::take(&mut self.waiting) {
                        self.steer(id, text, true, out);
                    }
                }
            },
            Wait::Steer { id, text, kept } => {
                if error.is_some() {
                    if let Some(id) = &id {
                        // Given back at the end of the turn already.
                        if !self.sent.iter().any(|(sent, _)| sent == id) {
                            return;
                        }
                        self.sent.retain(|(sent, _)| sent != id);
                    }
                    if kept {
                        self.waiting.push_back((id, text));
                        self.go(out);
                    }
                }
            }
        }
    }

    fn notice(&mut self, method: &str, params: &Value, out: &mut Out) {
        let item = &params["item"];
        match method {
            "turn/started" => self.turn = params["turn"]["id"].as_str().map(str::to_string),
            "item/started" => match item["type"].as_str().unwrap_or_default() {
                "userMessage" => {
                    if let Some(id) = item["clientId"]
                        .as_str()
                        .filter(|id| self.sent.iter().any(|(sent, _)| sent == id))
                    {
                        self.read(id, out);
                    }
                }
                "contextCompaction" => out
                    .talk
                    .push(json!({"type": "system", "subtype": "status", "status": "compacting"})),
                // Its words come with its end.
                "webSearch" => {}
                _ => self.show(item, out),
            },
            "item/completed" => self.finished(item, out),
            "item/agentMessage/delta" => {
                self.voice
                    .delta(false, params["delta"].as_str().unwrap_or_default(), out)
            }
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                self.voice
                    .delta(true, params["delta"].as_str().unwrap_or_default(), out)
            }
            "item/reasoning/summaryPartAdded" => self.voice.delta(true, "\n\n", out),
            "thread/tokenUsage/updated" => {
                let told = &params["tokenUsage"];
                self.total = tokens(&told["total"]);
                self.voice.window = told["modelContextWindow"].as_u64().unwrap_or(0);
                if self.turn.is_some() && self.turn.as_deref() == params["turnId"].as_str() {
                    self.voice.step(out);
                    self.voice.count(&usage(tokens(&told["last"])), out);
                } else {
                    // Told again of a turn before this run.
                    self.counted = self.total;
                }
            }
            "account/rateLimits/updated" => self.windows(&params["rateLimits"], out),
            "error" if params["willRetry"] == true => out
                .talk
                .push(json!({"type": "system", "subtype": "api_retry"})),
            "turn/completed" => self.over_with(&params["turn"], out),
            _ => {}
        }
    }

    /// Shows the calls of an item, once.
    fn show(&mut self, item: &Value, out: &mut Out) {
        let id = item["id"].as_str().unwrap_or_default();
        if self.items.contains_key(id) {
            return;
        }
        let calls = calls(item);
        for (id, name, input) in &calls {
            self.voice.call(id, name, input, out);
        }
        if !calls.is_empty() {
            self.items.insert(id.into(), calls);
        }
    }

    fn finished(&mut self, item: &Value, out: &mut Out) {
        if item["type"] == "agentMessage" {
            return self
                .voice
                .text(item["text"].as_str().unwrap_or_default(), out);
        }
        self.show(item, out);
        let Some(calls) = item["id"].as_str().and_then(|id| self.items.remove(id)) else {
            return;
        };
        let (text, failed) = outcome(item);
        let text = item["id"]
            .as_str()
            .and_then(|id| self.refused.remove(id))
            .unwrap_or(text);
        for (id, name, input) in calls {
            let details = if name == "Write" {
                json!({"type": "create"})
            } else {
                Value::Null
            };
            self.voice.result(&id, &text, failed, details, out);
            if !failed {
                self.desk.edited(&name, &input, out);
            }
        }
    }

    fn over_with(&mut self, turn: &Value, out: &mut Out) {
        self.works = false;
        self.turn = None;
        self.items.clear();
        // Sent too late for this turn.
        for (id, text) in std::mem::take(&mut self.sent) {
            self.waiting.push_back((Some(id), text));
        }
        match turn["status"].as_str() {
            Some("failed") => {
                let error = &turn["error"];
                let limit = error["codexErrorInfo"] == "usageLimitExceeded";
                if limit {
                    // The end of the fullest window is when it works again.
                    self.windows(&json!({"rateLimitReachedType": "usage"}), out);
                }
                self.fail(
                    error["message"]
                        .as_str()
                        .unwrap_or("le travail s'est arrêté sur une erreur."),
                    limit,
                    out,
                );
            }
            Some("interrupted") => self.fail("le travail a été interrompu.", false, out),
            _ if !self.waiting.is_empty() => self.go(out),
            _ => {
                if !self.desk.end(out) {
                    self.done(out);
                }
            }
        }
    }

    fn done(&mut self, out: &mut Out) {
        // Written during the last hook.
        if self.waiting.is_empty() {
            let usage = self.spent();
            self.voice.end(usage, out);
        } else {
            self.go(out);
        }
    }

    fn asked(&mut self, method: &str, line: &Value, out: &mut Out) {
        let (request, params) = (line["id"].clone(), &line["params"]);
        let ticket = format!("q{request}");
        match method {
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                let item = params["itemId"].as_str().unwrap_or_default().to_string();
                let calls = match (self.items.get(&item), params["command"].as_str()) {
                    // A part of it may be asked apart.
                    (_, Some(command)) => {
                        let mut input = json!({"command": bare(command), "cwd": params["cwd"]});
                        // Stopped by the sandbox, it asks again to run outside, or says why it has to.
                        if self.terms.held.is_some() && ["approvalId", "reason"].iter().any(|sign| params[*sign].is_string()) {
                            input[LEAVES] = json!(true);
                        }
                        vec![(item.clone(), "Bash".to_string(), input)]
                    }
                    (Some(calls), None) => calls.clone(),
                    // Nothing says what it would do.
                    (None, None) => return out.agent.push(json!({"id": request, "result": {"decision": "decline"}})),
                };
                if !self.terms.shell && calls.iter().any(|(_, name, _)| name == "Bash") {
                    self.refused.insert(item, SHELL_OFF.into());
                    return out.agent.push(json!({"id": request, "result": {"decision": "decline"}}));
                }
                self.asks.insert(ticket.clone(), Ask::Approve { request, item, left: calls.len() });
                for (id, name, input) in calls {
                    self.desk.ask(&ticket, &id, &name, &input, out);
                }
            }
            "item/tool/call" => {
                let (call, tool) = (params["callId"].as_str().unwrap_or_default().to_string(), params["tool"].as_str().unwrap_or_default().to_string());
                let (name, args) = (format!("mcp__{SERVER}__{tool}"), params["arguments"].clone());
                self.voice.call(&call, &name, &args, out);
                let waits = self.desk.ask_own(&ticket, &call, &name, &args, out);
                if !waits {
                    self.desk.serve(&ticket, own_call(&call, &tool, &args), out);
                }
                self.asks.insert(ticket, Ask::Own { request, call, name: tool, args });
            }
            "mcpServer/elicitation/request" if !params["_meta"]["codex_approval_kind"].is_null() => {
                // The call just shown is the one it asks for.
                let server = format!("mcp__{}__", params["serverName"].as_str().unwrap_or_default());
                let shown = self.items.values().flatten().find(|(_, name, _)| name.starts_with(&server)).cloned();
                let (id, name, input) = shown.unwrap_or_else(|| (String::new(), format!("{server}tool"), json!({"description": params["message"]})));
                self.asks.insert(ticket.clone(), Ask::Elicit { request });
                self.desk.ask(&ticket, &id, &name, &input, out);
            }
            "mcpServer/elicitation/request" => out.agent.push(json!({"id": request, "result": {"action": "decline", "content": null, "_meta": null}})),
            // It has to ask in its answer.
            "item/tool/requestUserInput" => out.agent.push(json!({"id": request, "result": {"answers": {}}})),
            "currentTime/read" => out.agent.push(json!({"id": request, "result": {"currentTimeAt": jiff::Timestamp::now().as_second()}})),
            _ => out.agent.push(json!({"id": request, "error": {"code": -32601, "message": "Agion ne sait pas répondre à cette demande."}})),
        }
    }

    fn decided(&mut self, ticket: String, refused: Option<String>, out: &mut Out) {
        match self.asks.remove(&ticket) {
            Some(Ask::Approve {
                request,
                item,
                left,
            }) => {
                if let Some(why) = &refused {
                    self.refused.insert(item.clone(), why.clone());
                }
                if left > 1 {
                    self.asks.insert(
                        ticket,
                        Ask::Approve {
                            request,
                            item,
                            left: left - 1,
                        },
                    );
                    return;
                }
                let why = self.refused.get(&item).cloned();
                out.agent.push(json!({"id": request, "result": {"decision": if why.is_some() { "decline" } else { "accept" }}}));
                // Codex only hears of a refusal, not of its reason.
                if let Some(why) = why {
                    self.steer(None, why, false, out);
                }
            }
            Some(Ask::Elicit { request }) => {
                let action = if refused.is_some() {
                    "decline"
                } else {
                    "accept"
                };
                out.agent.push(json!({"id": request, "result": {"action": action, "content": if refused.is_some() { Value::Null } else { json!({}) }, "_meta": null}}));
                if let Some(why) = refused {
                    self.steer(None, why, false, out);
                }
            }
            Some(Ask::Own {
                request,
                call,
                name,
                args,
            }) => match refused {
                Some(why) => self.lent(&request, &call, why, true, out),
                None => {
                    self.desk.serve(&ticket, own_call(&call, &name, &args), out);
                    self.asks.insert(
                        ticket,
                        Ask::Own {
                            request,
                            call,
                            name,
                            args,
                        },
                    );
                }
            },
            None => {}
        }
    }

    /// Answers a call to a tool of Agion, on both sides.
    fn lent(&mut self, request: &Value, call: &str, text: String, failed: bool, out: &mut Out) {
        self.voice.result(call, &text, failed, Value::Null, out);
        out.agent.push(json!({"id": request, "result": {"contentItems": [{"type": "inputText", "text": text}], "success": !failed}}));
    }
}

impl Bridge for Codex {
    fn start(&mut self, out: &mut Out) {
        self.request(Wait::Hello, "initialize", hello_codex(), out);
    }

    fn on_talk(&mut self, line: &Value, out: &mut Out) {
        match line["type"].as_str().unwrap_or_default() {
            "control_request" => {
                self.desk.greeted(&line["request"]);
                if self.desk.serves {
                    self.desk.serve(
                        "tools",
                        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
                        out,
                    );
                } else {
                    self.tools = Some(json!([]));
                    self.open(out);
                }
            }
            "user" => {
                let text = line["message"]["content"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                let id = line["uuid"].as_str().map(str::to_string);
                if self.turn.is_some() {
                    self.steer(id, text, true, out);
                } else {
                    self.waiting.push_back((id, text));
                    self.go(out);
                }
            }
            _ => match self.desk.told(line, out) {
                Some(Told::Decided { ticket, refused }) => self.decided(ticket, refused, out),
                Some(Told::Served { ticket, answer }) if ticket == "tools" => {
                    let tool = |tool: &Value| json!({"type": "function", "name": tool["name"], "description": tool["description"], "inputSchema": tool["inputSchema"]});
                    self.tools = Some(
                        answer["result"]["tools"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(tool)
                            .collect(),
                    );
                    self.open(out);
                }
                Some(Told::Served { ticket, answer }) => {
                    if let Some(Ask::Own { request, call, .. }) = self.asks.remove(&ticket) {
                        let (text, failed) = answer_text(&answer);
                        self.lent(&request, &call, text, failed, out);
                    }
                }
                Some(Told::Edited(note)) => {
                    self.steer(None, note, true, out);
                    self.go(out);
                }
                Some(Told::Ended(Some(reason))) => {
                    self.waiting.push_front((None, reason));
                    self.go(out);
                }
                Some(Told::Ended(None)) => self.done(out),
                None => {}
            },
        }
    }

    fn on_agent(&mut self, line: &Value, out: &mut Out) {
        if self.over {
            return;
        }
        match (line["method"].as_str(), line.get("id")) {
            (Some(method), Some(_)) => self.asked(method, line, out),
            (Some(method), None) => self.notice(method, &line["params"], out),
            (None, Some(id)) => {
                if let Some(wait) = id.as_u64().and_then(|id| self.waits.remove(&id)) {
                    self.answered(wait, line, out);
                }
            }
            (None, None) => {}
        }
    }
}

pub(in super::super) fn hello_codex() -> Value {
    json!({"clientInfo": {"name": "agion", "title": "Agion", "version": env!("CARGO_PKG_VERSION")}, "capabilities": {"experimentalApi": true}})
}

/// Lines that tell a finished item again, for a conversation read from Codex.
pub(in super::super) fn told_again(item: &Value) -> Vec<Value> {
    let mut out = Out::default();
    if item["type"] == "userMessage" {
        let parts = item["content"].as_array().into_iter().flatten();
        let text: Vec<&str> = parts
            .map(|part| part["text"].as_str().unwrap_or("[image]"))
            .collect();
        return vec![json!({"type": "said", "text": text.join("\n")})];
    }
    let mut bridge = Codex::new(Terms::default());
    bridge.finished(item, &mut out);
    out.talk
}
