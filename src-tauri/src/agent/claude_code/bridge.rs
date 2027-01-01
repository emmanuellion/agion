//! Lets an agent with a protocol of its own be followed as Claude Code is: what
//! it says becomes the lines of Claude Code, which `Talk` reads, and what
//! `Talk` answers becomes its own.

use std::collections::HashMap;

use tokio::sync::{mpsc, oneshot};

use super::*;

pub(super) mod acp;
pub(super) mod codex;
pub(super) mod lent;
#[cfg(test)]
mod tests;

/// A call to a tool of Agion, and where its answer goes.
pub(super) type Called = (Value, oneshot::Sender<Value>);

const SHELL_OFF: &str = "Les commandes sont coupées dans les réglages d'Agion.";

/// What a conversation starts with.
#[derive(Default, Clone)]
pub(super) struct Terms {
    pub(super) folder: String,
    pub(super) model: String,
    pub(super) effort: String,
    /// What Agion tells it, after its own instructions.
    pub(super) rules: String,
    /// The conversation to go on with, and whether on a copy of it.
    pub(super) resume: Option<(String, bool)>,
    /// It changes nothing.
    pub(super) reads_only: bool,
    /// Its commands write in the folder and in these ones only. None: anywhere.
    pub(super) held: Option<Vec<String>>,
    pub(super) shell: bool,
    pub(super) search: bool,
    pub(super) fetch: bool,
    /// Tokens past which it summarizes. Zero: its own choice.
    pub(super) room: u32,
    /// One question: nothing is kept.
    pub(super) apart: bool,
}

/// What one line leads to: lines for each side.
#[derive(Default)]
pub(super) struct Out {
    pub(super) talk: Vec<Value>,
    pub(super) agent: Vec<Value>,
}

pub(super) trait Bridge: Send {
    fn start(&mut self, out: &mut Out);
    fn on_talk(&mut self, line: &Value, out: &mut Out);
    fn on_agent(&mut self, line: &Value, out: &mut Out);
    /// A call that came through the server lent to the agent.
    fn on_lent(&mut self, _call: Called, _out: &mut Out) {}
}

async fn write(mut lines: mpsc::UnboundedReceiver<Value>, mut to: impl AsyncWrite + Unpin) {
    while let Some(line) = lines.recv().await {
        if send(&mut to, line).await.is_err() {
            break;
        }
    }
}

/// Carries the exchange until one side closes. Neither side waits for the other
/// to read: each has a queue of its own.
pub(super) async fn carry(
    mut bridge: Box<dyn Bridge>,
    (said, tell): (impl AsyncBufRead + Unpin, impl AsyncWrite + Unpin),
    (output, input): (impl AsyncBufRead + Unpin, impl AsyncWrite + Unpin),
    mut lent: Option<mpsc::UnboundedReceiver<Called>>,
) {
    let ((to_talk, for_talk), (to_agent, for_agent)) =
        (mpsc::unbounded_channel(), mpsc::unbounded_channel());
    let work = async move {
        let (mut said, mut output) = (said.lines(), output.lines());
        let mut out = Out::default();
        bridge.start(&mut out);
        loop {
            for line in out.talk.drain(..) {
                let _ = to_talk.send(line);
            }
            for line in out.agent.drain(..) {
                let _ = to_agent.send(line);
            }
            let called = async {
                match &mut lent {
                    Some(lent) => lent.recv().await,
                    None => None,
                }
            };
            tokio::select! {
                line = said.next_line() => {
                    let Ok(Some(line)) = line else { break };
                    if let Ok(line) = serde_json::from_str(&line) {
                        bridge.on_talk(&line, &mut out);
                    }
                }
                line = output.next_line() => {
                    let Ok(Some(line)) = line else { break };
                    // Some print a notice there: it is not for us.
                    if let Ok(line) = serde_json::from_str(&line) {
                        bridge.on_agent(&line, &mut out);
                    }
                }
                Some(call) = called => bridge.on_lent(call, &mut out),
            }
        }
    };
    tokio::join!(work, write(for_talk, tell), write(for_agent, input));
}

/// The questions put to Agion, by the ticket of the bridge.
#[derive(Default)]
pub(super) struct Desk {
    /// Hooks of the user that Agion runs, by their name on this exchange.
    hooks: Vec<String>,
    /// Agion lends its tools.
    pub(super) serves: bool,
    asked: HashMap<String, Asked>,
    next: u64,
}

enum Asked {
    /// The hook of an action first. Its permission is asked then, with this.
    Act {
        ticket: String,
        then: Option<Value>,
    },
    May {
        ticket: String,
    },
    Served {
        ticket: String,
    },
    Edited,
    Ended,
}

pub(super) enum Told {
    /// `refused`: why the call must not be made.
    Decided {
        ticket: String,
        refused: Option<String>,
    },
    Served {
        ticket: String,
        answer: Value,
    },
    /// What a hook has to say of a change.
    Edited(String),
    /// Why it must go on. None: it may end.
    Ended(Option<String>),
}

impl Desk {
    /// Reads Agion's greeting: what it takes part in.
    pub(super) fn greeted(&mut self, request: &Value) {
        self.serves = request["sdkMcpServers"]
            .as_array()
            .is_some_and(|servers| !servers.is_empty());
        let events = request["hooks"]
            .as_object()
            .into_iter()
            .flatten()
            .flat_map(|(_, all)| all.as_array().into_iter().flatten());
        self.hooks = events
            .flat_map(|hook| hook["hookCallbackIds"].as_array().into_iter().flatten())
            .filter_map(|id| id.as_str().map(str::to_string))
            .collect();
    }

    fn runs(&self, hook: &str) -> bool {
        self.hooks.iter().any(|known| known == hook)
    }

    fn put(&mut self, asked: Asked, request: Value, out: &mut Out) {
        self.next += 1;
        let id = format!("b{}", self.next);
        out.talk
            .push(json!({"type": "control_request", "request_id": id, "request": request}));
        self.asked.insert(id, asked);
    }

    fn may(&mut self, ticket: String, request: Value, out: &mut Out) {
        self.put(Asked::May { ticket }, request, out);
    }

    /// Whether a call may be made: the user's hook, then the rules and the user.
    pub(super) fn ask(&mut self, ticket: &str, id: &str, name: &str, input: &Value, out: &mut Out) {
        let request = json!({"subtype": "can_use_tool", "tool_name": name, "input": input, "tool_use_id": id});
        if self.runs(ON_ACT) {
            self.act(ticket, name, input, Some(request), out);
        } else {
            self.may(ticket.into(), request, out);
        }
    }

    fn act(&mut self, ticket: &str, name: &str, input: &Value, then: Option<Value>, out: &mut Out) {
        let hook = json!({"subtype": "hook_callback", "callback_id": ON_ACT, "input": {"tool_name": name, "tool_input": input}});
        self.put(
            Asked::Act {
                ticket: ticket.into(),
                then,
            },
            hook,
            out,
        );
    }

    /// The same for one of Agion's tools, which only asks to start a command.
    /// False: it may be made at once.
    fn ask_own(
        &mut self,
        ticket: &str,
        id: &str,
        name: &str,
        input: &Value,
        out: &mut Out,
    ) -> bool {
        if name == LAUNCH_THERE {
            self.ask(ticket, id, name, input, out);
        } else if self.runs(ON_ACT) {
            self.act(ticket, name, input, None, out);
        } else {
            return false;
        }
        true
    }

    /// Passes a message to the tool server of Agion.
    pub(super) fn serve(&mut self, ticket: &str, message: Value, out: &mut Out) {
        self.put(
            Asked::Served {
                ticket: ticket.into(),
            },
            json!({"subtype": "mcp_message", "server_name": SERVER, "message": message}),
            out,
        );
    }

    /// Tells a change that was made, for the user's hook.
    pub(super) fn edited(&mut self, name: &str, input: &Value, out: &mut Out) {
        if self.runs(ON_EDIT) && matches!(name, "Write" | "Edit") {
            self.put(Asked::Edited, json!({"subtype": "hook_callback", "callback_id": ON_EDIT, "input": {"tool_name": name, "tool_input": input}}), out);
        }
    }

    /// The work is done, for the user's hooks and reviewer. False: there is none.
    pub(super) fn end(&mut self, out: &mut Out) -> bool {
        let runs = self.runs(ON_END);
        if runs {
            self.put(
                Asked::Ended,
                json!({"subtype": "hook_callback", "callback_id": ON_END, "input": {}}),
                out,
            );
        }
        runs
    }

    pub(super) fn told(&mut self, line: &Value, out: &mut Out) -> Option<Told> {
        let answer = &line["response"]["response"];
        let asked = self
            .asked
            .remove(line["response"]["request_id"].as_str()?)?;
        let note = &answer["hookSpecificOutput"];
        match asked {
            Asked::Act { ticket, then } => {
                if note["permissionDecision"] == "deny" {
                    let why = note["permissionDecisionReason"]
                        .as_str()
                        .unwrap_or("refusé par un hook");
                    return Some(Told::Decided {
                        ticket,
                        refused: Some(why.into()),
                    });
                }
                let Some(request) = then else {
                    return Some(Told::Decided {
                        ticket,
                        refused: None,
                    });
                };
                self.may(ticket, request, out);
                None
            }
            Asked::May { ticket } => {
                let refused = (answer["behavior"] != "allow")
                    .then(|| answer["message"].as_str().unwrap_or("refusé").to_string());
                Some(Told::Decided { ticket, refused })
            }
            Asked::Served { ticket } => Some(Told::Served {
                ticket,
                answer: answer["mcp_response"].clone(),
            }),
            Asked::Edited => note["additionalContext"]
                .as_str()
                .map(|text| Told::Edited(text.into())),
            Asked::Ended => Some(Told::Ended(answer["reason"].as_str().map(str::to_string))),
        }
    }
}

/// Text and flag of an answer of the tool server.
pub(super) fn answer_text(answer: &Value) -> (String, bool) {
    let parts = answer["result"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| part["text"].as_str());
    let text = parts.collect::<Vec<_>>().join("\n");
    match answer["error"]["message"].as_str() {
        Some(error) => (error.into(), true),
        None => (text, answer["result"]["isError"] == true),
    }
}

/// A call to one of Agion's tools, as Claude Code passes it.
fn own_call(id: &str, name: &str, args: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args, "_meta": {"claudecode/toolUseId": id}}})
}

/// Writes the answer in Claude Code's lines.
#[derive(Default)]
pub(super) struct Voice {
    /// A finished text was given, which Agion has not filed yet.
    open: bool,
    /// Tokens of the last request, and the room of the model.
    window: u64,
    answers: u64,
}

fn stream(event: Value) -> Value {
    json!({"type": "stream_event", "event": event, "parent_tool_use_id": null})
}

fn says(message: Value) -> Value {
    json!({"type": "assistant", "message": message, "parent_tool_use_id": null})
}

impl Voice {
    fn file(&mut self, out: &mut Out) {
        if std::mem::take(&mut self.open) {
            out.talk.push(stream(json!({"type": "message_stop"})));
        }
    }

    /// The model starts an answer: a step of the work.
    pub(super) fn step(&mut self, out: &mut Out) {
        out.talk.push(stream(json!({"type": "message_start"})));
    }

    pub(super) fn delta(&mut self, thinks: bool, text: &str, out: &mut Out) {
        self.file(out);
        let delta = if thinks {
            json!({"type": "thinking_delta", "thinking": text})
        } else {
            json!({"type": "text_delta", "text": text})
        };
        out.talk.push(stream(
            json!({"type": "content_block_delta", "delta": delta}),
        ));
    }

    pub(super) fn text(&mut self, text: &str, out: &mut Out) {
        self.file(out);
        if !text.trim().is_empty() {
            out.talk
                .push(says(json!({"content": [{"type": "text", "text": text}]})));
            self.open = true;
        }
    }

    /// Shown at once: the others of the same answer come as they start.
    pub(super) fn call(&mut self, id: &str, name: &str, input: &Value, out: &mut Out) {
        out.talk.push(says(
            json!({"content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}),
        ));
        self.open = true;
        self.file(out);
    }

    pub(super) fn result(
        &mut self,
        id: &str,
        text: &str,
        failed: bool,
        details: Value,
        out: &mut Out,
    ) {
        self.open = false;
        out.talk.push(json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": text, "is_error": failed}]}, "parent_tool_use_id": null, "tool_use_result": details}));
    }

    /// What an answer read and wrote, in Claude Code's fields.
    pub(super) fn count(&mut self, usage: &Value, out: &mut Out) {
        self.answers += 1;
        out.talk.push(says(
            json!({"id": format!("a{}", self.answers), "usage": usage, "content": []}),
        ));
    }

    /// How full the context is, for an agent that tells only that.
    pub(super) fn holds(&mut self, used: u64, window: u64, out: &mut Out) {
        self.window = window;
        out.talk.push(says(
            json!({"usage": {"input_tokens": used}, "content": []}),
        ));
    }

    pub(super) fn end(&mut self, usage: Value, out: &mut Out) {
        self.open = false;
        out.talk.push(json!({"type": "result", "subtype": "success", "is_error": false, "result": "", "usage": usage, "modelUsage": self.windows()}));
    }

    fn windows(&self) -> Value {
        if self.window > 0 {
            json!({"model": {"contextWindow": self.window}})
        } else {
            json!({})
        }
    }

    pub(super) fn fail(&mut self, why: &str, limit: bool, usage: Value, out: &mut Out) {
        self.open = false;
        out.talk.push(json!({"type": "result", "subtype": "success", "is_error": true, "result": why, "limit": limit, "usage": usage}));
    }
}

pub(super) fn begins(id: &str) -> Value {
    json!({"type": "system", "subtype": "init", "session_id": id})
}

/// The agent took the message `id`.
pub(super) fn took(id: &str) -> Value {
    json!({"type": "user", "uuid": id, "isReplay": true, "message": {"content": []}, "parent_tool_use_id": null})
}

/// Said when a conversation cannot be found: it starts again from Agion's copy.
pub(super) const LOST_THERE: &str = "No conversation found";

const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// The level of effort of a model closest to the one asked, the lower of two.
pub(super) fn nearest<'a>(asked: &str, offered: &[&'a str]) -> Option<&'a str> {
    let rank = |level: &str| LEVELS.iter().position(|known| *known == level);
    let wanted = rank(asked)?;
    offered
        .iter()
        .filter_map(|level| Some((rank(level)?, *level)))
        .min_by_key(|(rank, _)| (rank.abs_diff(wanted), *rank))
        .map(|(_, level)| level)
}

/// A change to one file, as the parts it replaces.
fn edit(path: &str, hunks: &str) -> Value {
    let mut parts: Vec<(String, String)> = Vec::new();
    for line in hunks.lines() {
        if line.starts_with("@@") {
            parts.push(Default::default());
            continue;
        }
        if parts.is_empty() {
            // The name of the file, over the first part.
            if ["---", "+++", "diff ", "index ", "Index:", "==="]
                .iter()
                .any(|start| line.starts_with(start))
            {
                continue;
            }
            parts.push(Default::default());
        }
        let (old, new) = parts.last_mut().expect("just added");
        let (kind, text) = (line.chars().next(), line.get(1..).unwrap_or_default());
        if kind == Some('\\') {
            continue;
        }
        if kind != Some('+') {
            *old += &format!("{text}\n");
        }
        if kind != Some('-') {
            *new += &format!("{text}\n");
        }
    }
    let mut edits: Vec<Value> = parts
        .iter()
        .map(|(old, new)| json!({"old_string": old, "new_string": new}))
        .collect();
    match edits.len() {
        1 => {
            let mut only = edits.remove(0);
            only["file_path"] = json!(path);
            only
        }
        _ => json!({"file_path": path, "edits": edits}),
    }
}

/// Keeps of two versions of a text the lines that differ, and one around them.
fn differing(old: &str, new: &str) -> (String, String) {
    let (a, b): (Vec<&str>, Vec<&str>) = (
        old.split_inclusive('\n').collect(),
        new.split_inclusive('\n').collect(),
    );
    let start = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let most = a.len().min(b.len()) - start;
    let end = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(most)
        .take_while(|(a, b)| a == b)
        .count();
    let (start, end) = (start.saturating_sub(1), end.saturating_sub(1));
    (
        a[start..a.len() - end].concat(),
        b[start..b.len() - end].concat(),
    )
}
