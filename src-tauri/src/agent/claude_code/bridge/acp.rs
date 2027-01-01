//! The agents that speak the Agent Client Protocol: Command Code, Gemini CLI,
//! OpenCode and Cursor. Each names its tools its own way.

use std::collections::VecDeque;

use super::*;

/// Refusals in a row it is told of: past them it would only try again.
const REFUSALS: u32 = 3;

/// Around the rules of Agion, before the first request.
const RULES: &str = "# Règles d'Agion, valables pour toute la conversation\n";
const REQUEST: &str = "\n\n# Demande\n";

enum Wait {
    Hello,
    Session,
    Model,
    Setting,
    Prompt,
}

/// A request that waits for Agion.
enum Ask {
    Approve {
        request: Value,
        call: String,
        options: Value,
        left: usize,
        refused: Option<String>,
    },
    /// A tool of Agion, called through the server lent to it.
    Own {
        reply: oneshot::Sender<Value>,
        id: Value,
        call: String,
        name: String,
        args: Value,
    },
    /// Another message to that server.
    Pass { reply: oneshot::Sender<Value> },
}

/// A call of the agent, as told so far.
#[derive(Default)]
struct Tool {
    /// The name it was given first: its title may become the command after.
    name: String,
    told: Value,
    /// What it shows as, once that is known.
    calls: Vec<(String, String, Value)>,
    shown: bool,
    refused: Option<String>,
}

pub(in super::super) struct Acp {
    who: Program,
    terms: Terms,
    /// Address of the tools of Agion.
    lent: Option<String>,
    desk: Desk,
    voice: Voice,
    next: u64,
    waits: HashMap<u64, Wait>,
    asks: HashMap<String, Ask>,
    tools: HashMap<String, Tool>,
    session: Option<String>,
    /// What it said of its session: settings, modes, models.
    offers: Value,
    /// Settings still to make before the first message.
    stage: u8,
    ready: bool,
    works: bool,
    waiting: VecDeque<(Option<String>, String)>,
    /// The answer being written, and the message it belongs to.
    text: String,
    part: Value,
    /// The next words are a new step.
    fresh: bool,
    /// Why it was refused something, while it has said nothing since.
    refusal: Option<String>,
    refusals: u32,
    counts: bool,
    used: [u64; 4],
    over: bool,
}

/// The name of a call among those its agent uses, when it can be told from a
/// title that anyone may write.
fn name_of(who: Program, told: &Value) -> String {
    let title = told["title"].as_str().unwrap_or_default();
    match who {
        // `run_shell_command__call_1`: its title is the command itself.
        Program::Gemini => told["toolCallId"]
            .as_str()
            .unwrap_or_default()
            .split("__")
            .next()
            .unwrap_or_default()
            .into(),
        _ => title.into(),
    }
}

/// Whether it is one of the tools lent by Agion. They come by their own way.
fn is_own(name: &str) -> bool {
    let tool = ["mcp__agion__", "mcp_agion_", "agion_"]
        .iter()
        .find_map(|start| name.strip_prefix(start));
    tool.is_some_and(|tool| [DELEGATE, LAUNCH, FOLLOW, peers::SEE, peers::TELL].contains(&tool))
}

fn first<'a>(input: &'a Value, fields: &[&str]) -> Option<&'a str> {
    fields.iter().find_map(|field| input[*field].as_str())
}

/// Adds to what is known what `more` says, which wins when `newer`.
fn merge(told: &mut Value, more: &Value, newer: bool) {
    let Some(more) = more.as_object() else { return };
    if !told.is_object() {
        *told = json!({});
    }
    for (field, value) in more.iter().filter(|(_, value)| !value.is_null()) {
        // An input is told in parts: its folder first, its command when it asks.
        if let (Some(known), Some(parts)) = (
            told[field].as_object_mut().filter(|_| field == "rawInput"),
            value.as_object(),
        ) {
            for (name, part) in parts {
                if newer || !known.contains_key(name) {
                    known.insert(name.clone(), part.clone());
                }
            }
            continue;
        }
        let empty = told[field].is_null()
            || told[field].as_array().is_some_and(Vec::is_empty)
            || told[field].as_object().is_some_and(|all| all.is_empty());
        if newer || empty {
            told[field] = value.clone();
        }
    }
}

/// The parts of a patch in the form of Codex, which some models write with.
fn patched(patch: &str) -> Vec<(String, Value)> {
    let mut found: Vec<(String, Value)> = Vec::new();
    let mut open: Option<(&str, String, String)> = None;
    let close = |open: Option<(&str, String, String)>, found: &mut Vec<(String, Value)>| match open
    {
        Some(("Add", path, body)) => {
            let content: String = body
                .lines()
                .map(|line| format!("{}\n", line.strip_prefix('+').unwrap_or(line)))
                .collect();
            found.push((
                "Write".into(),
                json!({"file_path": path, "content": content}),
            ));
        }
        Some(("Delete", path, _)) => found.push(("delete_path".into(), json!({"path": path}))),
        Some((_, path, body)) => found.push(("Edit".into(), edit(&path, &body))),
        None => {}
    };
    for line in patch.lines() {
        let head = line
            .strip_prefix("*** ")
            .and_then(|line| line.split_once(" File: "));
        if let Some((kind @ ("Add" | "Delete" | "Update"), path)) = head {
            close(open.take(), &mut found);
            open = Some((kind, path.trim().into(), String::new()));
        } else if let Some(to) = line.strip_prefix("*** Move to: ") {
            if let Some((_, path, _)) = &open {
                found.push((
                    "move_path".into(),
                    json!({"source": path, "destination": to.trim()}),
                ));
            }
        } else if let Some((_, _, body)) = open.as_mut().filter(|_| !line.starts_with("*** ")) {
            *body += line;
            body.push('\n');
        }
    }
    close(open, &mut found);
    found
}

/// What a call does, in Claude Code's tools. None: it does not say enough yet.
fn read(name: &str, told: &Value) -> Option<Vec<(String, Value)>> {
    let input = &told["rawInput"];
    let kind = told["kind"].as_str().unwrap_or_default();
    let title = told["title"].as_str().unwrap_or_default();
    let one = |name: &str, input: Value| Some(vec![(name.to_string(), input)]);
    let place = || {
        first(
            input,
            &["file_path", "filePath", "filepath", "path", "absolute_path"],
        )
        .or_else(|| told["locations"][0]["path"].as_str())
    };

    if let Some(command) = first(input, &["command", "cmd"]) {
        return one(
            "Bash",
            json!({"command": command, "cwd": input["cwd"], "description": input["description"]}),
        );
    }
    if let Some(patch) = first(input, &["patchText"]) {
        let found = patched(patch);
        if !found.is_empty() {
            return Some(found);
        }
    }
    // The whole file, before and after.
    let diffs: Vec<&Value> = told["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| part["type"] == "diff")
        .collect();
    if !diffs.is_empty() {
        let one = |diff: &&Value| {
            let (path, new) = (&diff["path"], diff["newText"].as_str().unwrap_or_default());
            match (
                diff["oldText"].as_str().unwrap_or_default(),
                diff["_meta"]["kind"].as_str(),
            ) {
                (_, Some("delete")) => ("delete_path".to_string(), json!({"path": path})),
                ("", _) => ("Write".into(), json!({"file_path": path, "content": new})),
                (old, _) => {
                    let (old, new) = differing(old, new);
                    (
                        "Edit".into(),
                        json!({"file_path": path, "old_string": old, "new_string": new}),
                    )
                }
            }
        };
        return Some(diffs.iter().map(one).collect());
    }
    let edits = kind == "edit";
    if let (Some(path), Some(old), true) =
        (place(), first(input, &["old_string", "oldString"]), edits)
    {
        return one(
            "Edit",
            json!({"file_path": path, "old_string": old, "new_string": first(input, &["new_string", "newString"])}),
        );
    }
    if let (Some(path), Some(content), true) = (place(), first(input, &["content"]), edits) {
        return one("Write", json!({"file_path": path, "content": content}));
    }
    if let (Some(path), Some(diff), true) = (place(), first(input, &["diff"]), edits) {
        return one("Edit", edit(path, diff));
    }
    let real = input
        .as_object()
        .is_some_and(|fields| fields.keys().any(|field| field != "cwd"));
    // One that gives no input says all in its title.
    if !real && (told.get("rawInput").is_some() || title.is_empty()) {
        return None;
    }
    let mut about = if real { input.clone() } else { json!({}) };
    match (kind, name) {
        ("execute", _) => one("Bash", json!({"command": title})),
        (_, "task" | "agent" | "Agent" | "Task") => one("Task", about),
        ("delete", _) if place().is_some() => one("delete_path", json!({"path": place()})),
        ("read", _) if place().is_some() => one("Read", json!({"file_path": place()})),
        (_, "glob") => one("Glob", about),
        (_, "webfetch" | "web_fetch") => one(
            "WebFetch",
            json!({"url": first(input, &["url", "prompt"]).unwrap_or(title)}),
        ),
        (_, "websearch" | "web_search" | "google_web_search") => one(
            "WebSearch",
            json!({"query": first(input, &["query"]).unwrap_or(title)}),
        ),
        ("search", _) => {
            let words = first(input, &["pattern", "query"]).unwrap_or(title);
            one("Grep", json!({"pattern": words, "path": input["path"]}))
        }
        ("fetch", _) => match (first(input, &["query"]), first(input, &["url"])) {
            (Some(query), None) => one("WebSearch", json!({"query": query})),
            (_, url) => one("WebFetch", json!({"url": url.unwrap_or(title)})),
        },
        _ => {
            if about["description"].is_null() {
                about["description"] = json!(title);
            }
            one(if name.is_empty() { "tool" } else { name }, about)
        }
    }
}

/// What came of a call, and whether it failed.
fn outcome(told: &Value) -> (String, bool) {
    let output = &told["rawOutput"];
    let parts = told["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| part["content"]["text"].as_str());
    let text = parts.collect::<Vec<_>>().join("\n");
    let text = match output["output"]
        .as_str()
        .or(output.as_str())
        .or(output["error"].as_str())
    {
        Some(whole) if !whole.is_empty() => whole.to_string(),
        _ => text,
    };
    match output["metadata"]["exit"]
        .as_i64()
        .or(output["exitCode"].as_i64())
    {
        Some(code) if code != 0 => (format!("Exit code {code}\n{text}"), true),
        _ => (text, told["status"] == "failed"),
    }
}

/// When a limit ends, in seconds since the epoch.
fn moment(at: &Value) -> Option<i64> {
    match at {
        Value::String(text) => text
            .parse::<jiff::Timestamp>()
            .ok()
            .map(|time| time.as_second()),
        _ => at
            .as_i64()
            .map(|at| if at > 100_000_000_000 { at / 1000 } else { at }),
    }
}

/// Values of a setting, those in groups too.
fn values(option: &Value) -> Vec<&str> {
    let all = option["options"].as_array().into_iter().flatten();
    all.flat_map(|value| {
        value["options"]
            .as_array()
            .map_or(std::slice::from_ref(value), Vec::as_slice)
    })
    .filter_map(|value| value["value"].as_str())
    .collect()
}

/// The models and the levels of effort an agent offers in a session.
pub(in super::super) fn offered(session: &Value) -> (Vec<String>, Vec<String>) {
    let setting = |kind: &str, id: &str| {
        session["configOptions"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|option| option["category"] == kind || option["id"] == id)
    };
    let mut models: Vec<String> = match setting("model", "model") {
        Some(option) => {
            let current = option["currentValue"].as_str();
            current
                .into_iter()
                .chain(
                    values(option)
                        .into_iter()
                        .filter(|value| Some(*value) != current),
                )
                .map(str::to_string)
                .collect()
        }
        None => {
            let (all, current) = (
                &session["models"]["availableModels"],
                session["models"]["currentModelId"].as_str(),
            );
            let all = all
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|model| model["modelId"].as_str());
            current
                .into_iter()
                .chain(all.filter(|model| Some(*model) != current))
                .map(str::to_string)
                .collect()
        }
    };
    models.retain(|model| !model.is_empty());
    (
        models,
        setting("thought_level", "effort").map_or(Vec::new(), |option| {
            values(option).into_iter().map(str::to_string).collect()
        }),
    )
}

pub(in super::super) fn hello_acp() -> Value {
    json!({"protocolVersion": 1, "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false}, "clientInfo": {"name": "agion", "title": "Agion", "version": env!("CARGO_PKG_VERSION")}})
}

impl Acp {
    pub(in super::super) fn new(who: Program, terms: Terms, lent: Option<String>) -> Self {
        Acp {
            who,
            terms,
            lent,
            desk: Desk::default(),
            voice: Voice::default(),
            next: 0,
            waits: HashMap::new(),
            asks: HashMap::new(),
            tools: HashMap::new(),
            session: None,
            offers: Value::Null,
            stage: 0,
            ready: false,
            works: false,
            waiting: VecDeque::new(),
            text: String::new(),
            part: Value::Null,
            fresh: true,
            refusal: None,
            refusals: 0,
            counts: false,
            used: [0; 4],
            over: false,
        }
    }

    fn request(&mut self, wait: Wait, method: &str, params: Value, out: &mut Out) {
        self.next += 1;
        self.waits.insert(self.next, wait);
        out.agent
            .push(json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params}));
    }

    fn reply(request: &Value, result: Value, out: &mut Out) {
        out.agent
            .push(json!({"jsonrpc": "2.0", "id": request, "result": result}));
    }

    fn spent(&mut self) -> Value {
        let [read, cached, kept, written] = std::mem::take(&mut self.used);
        json!({"input_tokens": read, "cache_read_input_tokens": cached, "cache_creation_input_tokens": kept, "output_tokens": written})
    }

    fn fail(&mut self, why: &str, limit: bool, out: &mut Out) {
        self.close_text(out);
        self.over = true;
        let usage = self.spent();
        self.voice.fail(why, limit, usage, out);
    }

    fn open(&mut self, can: &Value, out: &mut Out) {
        let servers = match &self.lent {
            Some(url) => json!([{"type": "http", "name": SERVER, "url": url, "headers": []}]),
            None => json!([]),
        };
        let mut params = json!({"cwd": self.terms.folder, "mcpServers": servers});
        let has = |name: &str| !can["sessionCapabilities"][name].is_null();
        let method = match &self.terms.resume {
            None => "session/new",
            Some((id, copy)) => {
                params["sessionId"] = json!(id);
                match copy {
                    true if has("fork") => "session/fork",
                    false if has("resume") => "session/resume",
                    false if can["loadSession"] == true => "session/load",
                    _ => return self.fail(LOST_THERE, false, out),
                }
            }
        };
        self.request(Wait::Session, method, params, out);
    }

    /// Sets the model, the effort and the mode, one after the other.
    fn settle(&mut self, out: &mut Out) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let options = self.offers["configOptions"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let setting = |kind: &str, id: &str| {
            options
                .iter()
                .find(|option| option["category"] == kind || option["id"] == id)
        };
        loop {
            self.stage += 1;
            match self.stage {
                1 if !self.terms.model.is_empty() => {
                    let model = self.terms.model.clone();
                    if let Some(option) = setting("model", "model") {
                        if option["currentValue"] != model.as_str() {
                            let params = json!({"sessionId": session, "configId": option["id"], "value": model});
                            return self.request(
                                Wait::Model,
                                "session/set_config_option",
                                params,
                                out,
                            );
                        }
                    } else if !self.offers["models"].is_null()
                        && self.offers["models"]["currentModelId"] != model.as_str()
                    {
                        return self.request(
                            Wait::Model,
                            "session/set_model",
                            json!({"sessionId": session, "modelId": model}),
                            out,
                        );
                    }
                }
                2 => {
                    let Some(option) = setting("thought_level", "effort") else {
                        continue;
                    };
                    let level = nearest(&self.terms.effort, &values(option))
                        .filter(|level| option["currentValue"] != *level);
                    if let Some(level) = level {
                        let params =
                            json!({"sessionId": session, "configId": option["id"], "value": level});
                        return self.request(
                            Wait::Setting,
                            "session/set_config_option",
                            params,
                            out,
                        );
                    }
                }
                3 => {
                    let modes = &self.offers["modes"];
                    let known = |mode: &&str| {
                        modes["availableModes"]
                            .as_array()
                            .is_some_and(|all| all.iter().any(|one| one["id"] == **mode))
                    };
                    let wanted: &[&str] = if self.terms.reads_only {
                        &["plan", "default", "build", "agent"]
                    } else {
                        &["default", "build", "agent"]
                    };
                    // Any other could act without asking.
                    if let Some(mode) = wanted
                        .iter()
                        .copied()
                        .find(known)
                        .filter(|mode| modes["currentModeId"] != *mode)
                    {
                        return self.request(
                            Wait::Setting,
                            "session/set_mode",
                            json!({"sessionId": session, "modeId": mode}),
                            out,
                        );
                    }
                }
                4.. => {
                    self.ready = true;
                    return self.go(out);
                }
                _ => {}
            }
        }
    }

    fn go(&mut self, out: &mut Out) {
        let Some(session) = self
            .session
            .clone()
            .filter(|_| self.ready && !self.works && !self.over)
        else {
            return;
        };
        let Some((id, mut text)) = self.waiting.pop_front() else {
            return;
        };
        // The first message of a conversation: nothing else takes instructions.
        if !self.terms.rules.is_empty() {
            text = format!(
                "{RULES}{}{REQUEST}{text}",
                std::mem::take(&mut self.terms.rules)
            );
        }
        self.works = true;
        self.fresh = true;
        self.request(
            Wait::Prompt,
            "session/prompt",
            json!({"sessionId": session, "prompt": [{"type": "text", "text": text}]}),
            out,
        );
        if let Some(id) = id {
            out.talk.push(took(&id));
        }
    }

    fn close_text(&mut self, out: &mut Out) {
        let text = std::mem::take(&mut self.text);
        if !text.is_empty() {
            self.voice.text(&text, out);
        }
    }

    fn step(&mut self, out: &mut Out) {
        if std::mem::take(&mut self.fresh) {
            self.voice.step(out);
        }
    }

    fn answered(&mut self, wait: Wait, line: &Value, out: &mut Out) {
        let result = &line["result"];
        let error = line.get("error").map(|error| {
            let detail = first(&error["data"], &["message", "details"])
                .or(error["data"].as_str())
                .unwrap_or_default();
            let message = error["message"].as_str().unwrap_or("erreur inconnue");
            if detail.is_empty() || message.contains(detail) {
                message.to_string()
            } else {
                format!("{message} : {detail}")
            }
        });
        match (wait, error) {
            (Wait::Session, Some(error)) => {
                let unsigned = line["error"]["code"] == -32000 || unsigned(&error);
                // Each says it its own way, some only that it failed. A new one tells of any other trouble.
                if self.terms.resume.is_some() && !unsigned {
                    return self.fail(&format!("{LOST_THERE} : {error}"), false, out);
                }
                self.fail(
                    &if unsigned {
                        format!("{error}. {}", sign_in(self.who))
                    } else {
                        error
                    },
                    false,
                    out,
                );
            }
            (Wait::Model, Some(error)) => self.fail(
                &format!("le model {} est refusé : {error}", self.terms.model),
                false,
                out,
            ),
            // It works without that setting. In a mode that only reads, it could act.
            (Wait::Setting, Some(error)) if self.stage == 3 && self.terms.reads_only => {
                self.fail(&error, false, out)
            }
            (Wait::Setting, Some(_)) => self.settle(out),
            (Wait::Hello, Some(error)) => self.fail(&error, false, out),
            (Wait::Prompt, Some(error)) => {
                let data = &line["error"]["data"];
                let low = error.to_lowercase();
                let limit = data["kind"] == "usage_limit"
                    || low.contains("quota")
                        && ["exceeded", "exhausted", "reached"]
                            .iter()
                            .any(|sign| low.contains(sign));
                if let Some(at) = moment(&data["resetsAt"]).filter(|_| limit) {
                    out.talk.push(json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "resetsAt": at}}));
                }
                self.fail(&error, limit, out);
            }
            (Wait::Hello, None) => self.open(&result["agentCapabilities"], out),
            (Wait::Session, None) => {
                let resumed = self.terms.resume.clone();
                let Some(id) = result["sessionId"]
                    .as_str()
                    .map(str::to_string)
                    .or(resumed.as_ref().map(|(id, _)| id.clone()))
                else {
                    return self.fail("il n'a pas ouvert la conversation.", false, out);
                };
                // It has read them the first time.
                if resumed.is_some_and(|(_, copy)| !copy) {
                    self.terms.rules.clear();
                }
                self.offers = result.clone();
                self.tools.clear();
                out.talk.push(begins(&id));
                self.session = Some(id);
                self.settle(out);
            }
            (Wait::Model | Wait::Setting, None) => {
                // Another model may have other levels.
                if result["configOptions"].is_array() {
                    self.offers["configOptions"] = result["configOptions"].clone();
                }
                self.settle(out);
            }
            (Wait::Prompt, None) => self.over_with(result, out),
        }
    }

    fn over_with(&mut self, result: &Value, out: &mut Out) {
        self.works = false;
        self.close_text(out);
        self.tools.clear();
        let told = &result["usage"];
        let field = |name: &str| told[name].as_u64().unwrap_or(0);
        let (mut read, written, cached, kept) = (
            field("inputTokens"),
            field("outputTokens"),
            field("cachedReadTokens"),
            field("cachedWriteTokens"),
        );
        let whole = read;
        // Some count what comes from the cache in what is read, others apart.
        if read >= cached + kept && field("totalTokens") == read + written {
            read -= cached + kept;
        }
        for (sum, more) in self.used.iter_mut().zip([read, cached, kept, written]) {
            *sum += more;
        }
        if !self.counts && whole > 0 {
            let window = self.voice.window;
            self.voice.holds(read + cached + kept, window, out);
        }
        let refusal = self.refusal.take();
        match result["stopReason"].as_str() {
            Some("refusal") => return self.fail("le model a refusé de répondre.", false, out),
            Some("cancelled") if refusal.is_none() && self.waiting.is_empty() => {
                return self.fail("le travail a été interrompu.", false, out)
            }
            _ => {}
        }
        if let Some(why) = refusal.filter(|_| self.refusals < REFUSALS) {
            self.refusals += 1;
            self.waiting
                .push_front((None, format!("Une action a été refusée : {why}")));
        }
        if !self.waiting.is_empty() {
            self.go(out);
        } else if !self.desk.end(out) {
            self.done(out);
        }
    }

    fn done(&mut self, out: &mut Out) {
        if self.waiting.is_empty() {
            self.refusals = 0;
            let usage = self.spent();
            self.voice.end(usage, out);
        } else {
            self.go(out);
        }
    }

    fn update(&mut self, told: &Value, out: &mut Out) {
        match told["sessionUpdate"].as_str().unwrap_or_default() {
            // What it tells again of a conversation it opens is in Agion already.
            _ if !self.works => {}
            "agent_message_chunk" => {
                let Some(text) = told["content"]["text"]
                    .as_str()
                    .filter(|text| !text.is_empty())
                else {
                    return;
                };
                if self.part != told["messageId"] {
                    self.close_text(out);
                    self.part = told["messageId"].clone();
                }
                self.step(out);
                if !text.trim().is_empty() {
                    self.refusal = None;
                }
                self.voice.delta(false, text, out);
                self.text += text;
            }
            "agent_thought_chunk" => {
                self.close_text(out);
                self.step(out);
                self.voice.delta(
                    true,
                    told["content"]["text"].as_str().unwrap_or_default(),
                    out,
                );
            }
            "tool_call" | "tool_call_update" => self.tool(told, true, out),
            "usage_update" => {
                if let (Some(used), size) =
                    (told["used"].as_u64(), told["size"].as_u64().unwrap_or(0))
                {
                    self.counts = true;
                    self.voice.holds(used, size, out);
                }
            }
            _ => {}
        }
    }

    /// Takes what is told of a call, and shows it once it says what it does.
    fn tool(&mut self, told: &Value, newer: bool, out: &mut Out) {
        let Some(id) = told["toolCallId"].as_str().map(str::to_string) else {
            return;
        };
        let who = self.who;
        let tool = self.tools.entry(id.clone()).or_default();
        if tool.name.is_empty() {
            tool.name = name_of(who, told);
        }
        merge(&mut tool.told, told, newer);
        if is_own(&tool.name) {
            return;
        }
        let ended = matches!(tool.told["status"].as_str(), Some("completed" | "failed"));
        if !tool.shown {
            let mut calls = read(&tool.name, &tool.told);
            if calls.is_none() && (ended || !newer) {
                calls = Some(vec![(
                    Some(tool.name.clone())
                        .filter(|name| !name.is_empty())
                        .unwrap_or("tool".into()),
                    json!({"description": told["title"].as_str().or(tool.told["title"].as_str())}),
                )]);
            }
            let Some(calls) = calls else { return };
            tool.shown = true;
            tool.calls = calls
                .into_iter()
                .enumerate()
                .map(|(at, (name, input))| {
                    (
                        if at == 0 {
                            id.clone()
                        } else {
                            format!("{id}#{at}")
                        },
                        name,
                        input,
                    )
                })
                .collect();
            let calls = tool.calls.clone();
            self.close_text(out);
            self.step(out);
            for (id, name, input) in &calls {
                self.voice.call(id, name, input, out);
            }
        }
        if !ended {
            return;
        }
        let Some(tool) = self.tools.remove(&id) else {
            return;
        };
        let (text, failed) = outcome(&tool.told);
        let (text, failed) = tool.refused.map_or((text, failed), |why| (why, true));
        let created = tool.told["rawOutput"]["metadata"]["exists"] == false
            || tool.told["content"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|part| {
                    part["type"] == "diff"
                        && part["oldText"].as_str().unwrap_or_default().is_empty()
                });
        for (id, name, input) in tool.calls {
            self.voice.result(
                &id,
                &text,
                failed,
                if created {
                    json!({"type": "create"})
                } else {
                    Value::Null
                },
                out,
            );
            if !failed {
                self.desk.edited(&name, &input, out);
            }
        }
        self.fresh = true;
    }

    fn answer(request: &Value, options: &Value, allowed: bool, out: &mut Out) {
        let kind = if allowed { "allow_once" } else { "reject_once" };
        let option = options
            .as_array()
            .into_iter()
            .flatten()
            .find(|option| option["kind"] == kind);
        let outcome = match option {
            Some(option) => json!({"outcome": "selected", "optionId": option["optionId"]}),
            // Never the one that allows for good: Agion asks each time.
            None => json!({"outcome": "cancelled"}),
        };
        Self::reply(request, json!({"outcome": outcome}), out);
    }

    fn may(&mut self, request: &Value, params: &Value, out: &mut Out) {
        let (told, options) = (&params["toolCall"], &params["options"]);
        let rejects = options.as_array().into_iter().flatten().any(|option| {
            option["kind"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("reject"))
        });
        // A question to the user, with nothing to refuse: it asks in its answer.
        if !rejects {
            self.refusal = Some(
                "Pose ta question dans ta réponse : elle ne peut pas s'afficher autrement.".into(),
            );
            return Self::answer(request, options, false, out);
        }
        let input = &told["rawInput"];
        // OpenCode asks for the folder first, then for the action itself.
        if self.who == Program::OpenCode
            && told["kind"] == "other"
            && input["parentDir"].is_string()
            && input["filepath"].is_string()
        {
            return Self::answer(request, options, true, out);
        }
        self.tool(told, false, out);
        let call = told["toolCallId"].as_str().unwrap_or_default().to_string();
        let Some(tool) = self.tools.get_mut(&call) else {
            return Self::answer(request, options, false, out);
        };
        // Asked again when it really calls it.
        if is_own(&tool.name) {
            return Self::answer(request, options, true, out);
        }
        let mut calls = tool.calls.clone();
        // The command to approve is the one it asks for, whatever it told before.
        if let (Some(command), [(_, name, input)]) =
            (first(input, &["command", "cmd"]), calls.as_mut_slice())
        {
            if name == "Bash" {
                input["command"] = json!(command);
            } else {
                (*name, *input) = (
                    "Bash".into(),
                    json!({"command": command, "cwd": params["toolCall"]["rawInput"]["cwd"]}),
                );
            }
        }
        let off = |name: &str| {
            match name {
            "Bash" if !self.terms.shell => Some(SHELL_OFF),
            "WebSearch" if !self.terms.search => Some("La recherche sur le web est coupée dans les réglages d'Agion."),
            "WebFetch" if !self.terms.fetch => Some("La lecture de pages web est coupée dans les réglages d'Agion."),
            "Task" => Some("L'utilisateur n'autorise pas tes propres sous-agents : fais-le toi-même, ou passe par l'outil delegate s'il est là."),
            _ => None,
        }
        };
        if let Some(why) = calls.iter().find_map(|(_, name, _)| off(name)) {
            tool.refused = Some(why.into());
            self.refusal = Some(why.into());
            return Self::answer(request, options, false, out);
        }
        let ticket = format!("q{request}");
        self.asks.insert(
            ticket.clone(),
            Ask::Approve {
                request: request.clone(),
                call,
                options: options.clone(),
                left: calls.len(),
                refused: None,
            },
        );
        for (id, name, input) in calls {
            self.desk.ask(&ticket, &id, &name, &input, out);
        }
    }

    fn decided(&mut self, ticket: String, why: Option<String>, out: &mut Out) {
        match self.asks.remove(&ticket) {
            Some(Ask::Approve { request, call, options, left, refused }) => {
                let refused = refused.or(why);
                if left > 1 {
                    self.asks.insert(ticket, Ask::Approve { request, call, options, left: left - 1, refused });
                    return;
                }
                Self::answer(&request, &options, refused.is_none(), out);
                if refused.is_some() {
                    self.refusal = refused.clone();
                    if let Some(tool) = self.tools.get_mut(&call) {
                        tool.refused = refused;
                    }
                }
            }
            Some(Ask::Own { reply, id, call, name, args }) => match why {
                Some(why) => self.lent_back(reply, &call, why.clone(), true, json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": why}], "isError": true}}), out),
                None => {
                    self.desk.serve(&ticket, own_call(&call, &name, &args), out);
                    self.asks.insert(ticket, Ask::Own { reply, id, call, name, args });
                }
            },
            _ => {}
        }
    }

    fn lent_back(
        &mut self,
        reply: oneshot::Sender<Value>,
        call: &str,
        text: String,
        failed: bool,
        answer: Value,
        out: &mut Out,
    ) {
        self.voice.result(call, &text, failed, Value::Null, out);
        self.fresh = true;
        let _ = reply.send(answer);
    }
}

impl Bridge for Acp {
    fn start(&mut self, out: &mut Out) {
        self.request(Wait::Hello, "initialize", hello_acp(), out);
    }

    fn on_talk(&mut self, line: &Value, out: &mut Out) {
        match line["type"].as_str().unwrap_or_default() {
            "control_request" => self.desk.greeted(&line["request"]),
            // It takes nothing while it works: read when it is done.
            "user" => {
                let text = line["message"]["content"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                self.waiting
                    .push_back((line["uuid"].as_str().map(str::to_string), text));
                self.go(out);
            }
            _ => match self.desk.told(line, out) {
                Some(Told::Decided { ticket, refused }) => self.decided(ticket, refused, out),
                Some(Told::Served { ticket, mut answer }) => match self.asks.remove(&ticket) {
                    Some(Ask::Own {
                        reply, id, call, ..
                    }) => {
                        let (text, failed) = answer_text(&answer);
                        answer["id"] = id;
                        self.lent_back(reply, &call, text, failed, answer, out);
                    }
                    Some(Ask::Pass { reply }) => {
                        let _ = reply.send(answer);
                    }
                    _ => {}
                },
                Some(Told::Edited(note)) => {
                    self.waiting.push_back((None, note));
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
        match (line["method"].as_str(), line.get("id").filter(|id| !id.is_null())) {
            (Some("session/request_permission"), Some(id)) => self.may(id, &line["params"], out),
            (Some(_), Some(id)) => out.agent.push(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}})),
            (Some("session/update"), None) => self.update(&line["params"]["update"], out),
            (None, Some(id)) => {
                if let Some(wait) = id.as_u64().and_then(|id| self.waits.remove(&id)) {
                    self.answered(wait, line, out);
                }
            }
            _ => {}
        }
    }

    fn on_lent(&mut self, (message, reply): Called, out: &mut Out) {
        self.next += 1;
        let ticket = format!("t{}", self.next);
        if message["method"] != "tools/call" {
            self.desk.serve(&ticket, message, out);
            self.asks.insert(ticket, Ask::Pass { reply });
            return;
        }
        let params = &message["params"];
        let (tool, args) = (
            params["name"].as_str().unwrap_or_default().to_string(),
            params["arguments"].clone(),
        );
        let (call, name) = (
            format!("agion_{}", uuid::Uuid::new_v4().simple()),
            format!("mcp__{SERVER}__{tool}"),
        );
        self.close_text(out);
        self.step(out);
        self.voice.call(&call, &name, &args, out);
        if !self.desk.ask_own(&ticket, &call, &name, &args, out) {
            self.desk.serve(&ticket, own_call(&call, &tool, &args), out);
        }
        self.asks.insert(
            ticket,
            Ask::Own {
                reply,
                id: message["id"].clone(),
                call,
                name: tool,
                args,
            },
        );
    }
}

/// Lines that tell a conversation again, from what an agent says when it opens one.
pub(in super::super) fn told_again<'a>(
    who: Program,
    updates: impl Iterator<Item = &'a Value>,
) -> Vec<Value> {
    let mut bridge = Acp::new(who, Terms::default(), None);
    bridge.works = true;
    let mut out = Out::default();
    let mut part = Value::Null;
    let mut asks = false;
    for told in updates {
        if told["sessionUpdate"] != "user_message_chunk" {
            asks = false;
            bridge.update(told, &mut out);
            continue;
        }
        bridge.close_text(&mut out);
        let text = told["content"]["text"].as_str().unwrap_or("[image]");
        let text = text
            .strip_prefix(RULES)
            .and_then(|text| text.split_once(REQUEST))
            .map_or(text, |(_, text)| text);
        match out
            .talk
            .last_mut()
            .filter(|_| asks && part == told["messageId"])
        {
            Some(last) => {
                last["text"] = json!(format!(
                    "{}{text}",
                    last["text"].as_str().unwrap_or_default()
                ))
            }
            None => out.talk.push(json!({"type": "said", "text": text})),
        }
        part = told["messageId"].clone();
        asks = true;
    }
    bridge.close_text(&mut out);
    out.talk
}
