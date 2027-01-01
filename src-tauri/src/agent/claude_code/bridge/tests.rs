//! The exchanges are shortened from those of Codex 0.180, OpenCode 1.19 and
//! Gemini CLI 0.74, and from the messages of Command Code 1.100.

use super::acp::Acp;
use super::codex::Codex;
use super::*;

struct Play {
    bridge: Box<dyn Bridge>,
    talk: Vec<Value>,
    agent: Vec<Value>,
}

fn terms() -> Terms {
    Terms {
        folder: "/work".into(),
        model: "m1".into(),
        effort: "high".into(),
        rules: "RÈGLES".into(),
        shell: true,
        search: true,
        fetch: true,
        ..Default::default()
    }
}

impl Play {
    fn new(bridge: impl Bridge + 'static, hooks: &[&str]) -> Self {
        let mut play = Play {
            bridge: Box::new(bridge),
            talk: Vec::new(),
            agent: Vec::new(),
        };
        play.with(|bridge, out| bridge.start(out));
        play.says(json!({"type": "control_request", "request": {"sdkMcpServers": [SERVER], "hooks": {"any": [{"hookCallbackIds": hooks}]}}}));
        play
    }

    fn with(&mut self, act: impl FnOnce(&mut dyn Bridge, &mut Out)) {
        let mut out = Out::default();
        act(self.bridge.as_mut(), &mut out);
        self.talk.append(&mut out.talk);
        self.agent.append(&mut out.agent);
    }

    fn says(&mut self, line: Value) {
        self.with(|bridge, out| bridge.on_talk(&line, out));
    }

    fn writes(&mut self, id: &str, text: &str) {
        self.says(json!({"type": "user", "uuid": id, "message": {"content": [{"type": "text", "text": text}]}}));
    }

    fn gets(&mut self, line: Value) {
        self.with(|bridge, out| bridge.on_agent(&line, out));
    }

    /// The last request sent to the agent under `method`.
    fn sent(&self, method: &str) -> &Value {
        self.agent
            .iter()
            .rev()
            .find(|line| line["method"] == method)
            .unwrap_or_else(|| panic!("{method} not sent: {:?}", self.agent))
    }

    fn answers(&mut self, method: &str, result: Value) {
        let id = self.sent(method)["id"].clone();
        self.gets(json!({"id": id, "result": result}));
    }

    fn fails(&mut self, method: &str, error: Value) {
        let id = self.sent(method)["id"].clone();
        self.gets(json!({"id": id, "error": error}));
    }

    /// The last question put to Agion.
    fn asked(&self) -> &Value {
        self.talk
            .iter()
            .rev()
            .find(|line| line["type"] == "control_request")
            .expect("nothing asked")
    }

    fn tells(&mut self, answer: Value) {
        let id = self.asked()["request_id"].clone();
        self.says(
            json!({"type": "control_response", "response": {"request_id": id, "response": answer}}),
        );
    }

    /// What the agent was answered to its request `id`.
    fn reply(&self, id: u64) -> &Value {
        &self
            .agent
            .iter()
            .rev()
            .find(|line| line["id"] == id && line.get("method").is_none())
            .expect("not answered")["result"]
    }

    fn end(&self) -> &Value {
        self.talk
            .iter()
            .rev()
            .find(|line| line["type"] == "result")
            .expect("not over")
    }

    fn blocks(&self, kind: &str) -> Vec<Value> {
        let all = self
            .talk
            .iter()
            .flat_map(|line| line["message"]["content"].as_array().into_iter().flatten());
        all.filter(|block| block["type"] == kind).cloned().collect()
    }

    fn took(&self, id: &str) -> bool {
        self.talk
            .iter()
            .any(|line| line["isReplay"] == true && line["uuid"] == id)
    }
}

fn codex(terms: Terms, hooks: &[&str]) -> Play {
    let mut play = Play::new(Codex::new(terms), hooks);
    play.tells(json!({"mcp_response": {"result": {"tools": [{"name": "delegate", "description": "Confie", "inputSchema": {"type": "object"}}]}}}));
    play.answers("initialize", json!({}));
    play.answers("account/read", json!({"account": {"type": "chatgpt", "email": "a@b.c", "planType": "go"}, "requiresOpenaiAuth": true}));
    play.answers("model/list", json!({"data": [{"id": "m1", "supportedReasoningEfforts": [{"reasoningEffort": "low"}, {"reasoningEffort": "medium"}]}]}));
    play
}

fn at_work(terms: Terms) -> Play {
    let mut play = codex(terms, &[]);
    play.answers("thread/start", json!({"thread": {"id": "t1"}}));
    play.writes("u1", "Fais une page");
    play.answers("turn/start", json!({"turn": {"id": "turn1"}}));
    play.gets(json!({"method": "turn/started", "params": {"turn": {"id": "turn1"}}}));
    play
}

fn turn_ends(play: &mut Play) {
    play.gets(json!({"method": "turn/completed", "params": {"turn": {"id": "turn1", "status": "completed"}}}));
}

fn runs(status: &str, output: Value, code: Value) -> Value {
    json!({"type": "commandExecution", "id": "c1", "command": "/bin/zsh -lc 'touch a.txt'", "cwd": "/work", "status": status, "aggregatedOutput": output, "exitCode": code})
}

#[test]
fn codex_is_followed_from_its_start_to_its_end() {
    let mut play = at_work(terms());
    let start = &play.sent("thread/start")["params"];
    assert_eq!(
        (
            &start["model"],
            &start["approvalPolicy"],
            &start["developerInstructions"]
        ),
        (&json!("m1"), &json!("untrusted"), &json!("RÈGLES"))
    );
    assert_eq!(start["dynamicTools"][0]["name"], "delegate");
    // Not offered: the closest one is.
    assert_eq!(play.sent("turn/start")["params"]["effort"], "medium");
    assert!(play.took("u1"));

    play.gets(json!({"method": "item/started", "params": {"item": runs("inProgress", Value::Null, Value::Null)}}));
    play.gets(json!({"method": "item/commandExecution/requestApproval", "id": 0, "params": {"itemId": "c1", "command": "/bin/zsh -lc 'touch a.txt'", "cwd": "/work"}}));
    assert_eq!(
        (
            &play.asked()["request"]["tool_name"],
            &play.asked()["request"]["input"]["command"]
        ),
        (&json!("Bash"), &json!("touch a.txt"))
    );
    play.tells(json!({"behavior": "allow"}));
    assert_eq!(play.reply(0)["decision"], "accept");
    play.gets(json!({"method": "item/completed", "params": {"item": runs("completed", json!("fait\n"), json!(0))}}));
    let results = play.blocks("tool_result");
    assert_eq!(
        (
            results.len(),
            &results[0]["content"],
            &results[0]["is_error"]
        ),
        (1, &json!("fait\n"), &json!(false))
    );

    play.gets(json!({"method": "item/completed", "params": {"item": {"type": "agentMessage", "id": "a", "text": "Fini."}}}));
    play.gets(json!({"method": "thread/tokenUsage/updated", "params": {"turnId": "turn1", "tokenUsage": {"total": {"inputTokens": 100, "cachedInputTokens": 40, "outputTokens": 7}, "last": {"inputTokens": 100, "cachedInputTokens": 40, "outputTokens": 7}, "modelContextWindow": 1000}}}));
    turn_ends(&mut play);
    let usage = &play.end()["usage"];
    assert_eq!(
        (
            &usage["input_tokens"],
            &usage["cache_read_input_tokens"],
            &usage["output_tokens"]
        ),
        (&json!(60), &json!(40), &json!(7))
    );
    assert_eq!(play.blocks("text")[0]["text"], "Fini.");
}

#[test]
fn codex_is_told_why_it_was_refused() {
    let mut play = at_work(terms());
    play.gets(json!({"method": "item/started", "params": {"item": runs("inProgress", Value::Null, Value::Null)}}));
    play.gets(json!({"method": "item/commandExecution/requestApproval", "id": 0, "params": {"itemId": "c1", "command": "/bin/zsh -lc 'touch a.txt'"}}));
    play.tells(json!({"behavior": "deny", "message": "Pas ce fichier."}));
    assert_eq!(play.reply(0)["decision"], "decline");
    assert_eq!(
        play.sent("turn/steer")["params"]["input"][0]["text"],
        "Pas ce fichier."
    );
    play.gets(json!({"method": "item/completed", "params": {"item": runs("declined", Value::Null, Value::Null)}}));
    let result = &play.blocks("tool_result")[0];
    assert_eq!(
        (&result["content"], &result["is_error"]),
        (&json!("Pas ce fichier."), &json!(true))
    );
}

#[test]
fn codex_asks_to_leave_its_sandbox() {
    assert_eq!(
        at_work(terms()).sent("thread/start")["params"]["sandbox"],
        "danger-full-access"
    );
    let mut play = at_work(Terms {
        held: Some(vec!["/autre".into()]),
        ..terms()
    });
    let start = &play.sent("thread/start")["params"];
    assert_eq!(
        (
            &start["sandbox"],
            &start["config"]["sandbox_workspace_write"]["writable_roots"]
        ),
        (&json!("workspace-write"), &json!(["/autre"]))
    );
    let request = |id: u32, more: Value| {
        let mut params = json!({"itemId": "c1", "command": "npm install"});
        params
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        json!({"method": "item/commandExecution/requestApproval", "id": id, "params": params})
    };
    for (id, more, leaves) in [
        (0, json!({}), false),
        (1, json!({"approvalId": "again"}), true),
        (2, json!({"reason": "réseau"}), true),
    ] {
        play.gets(request(id, more));
        assert_eq!(play.asked()["request"]["input"][LEAVES] == true, leaves);
        play.tells(json!({"behavior": "allow"}));
    }
    let held = at_work(Terms {
        held: Some(Vec::new()),
        reads_only: true,
        ..terms()
    });
    assert_eq!(held.sent("thread/start")["params"]["sandbox"], "read-only");
}

#[test]
fn a_shell_cut_off_is_refused_without_asking() {
    let mut play = at_work(Terms {
        shell: false,
        ..terms()
    });
    assert_eq!(
        play.sent("thread/start")["params"]["config"]["features"]["shell_tool"],
        false
    );
    let asked = play.talk.len();
    play.gets(json!({"method": "item/commandExecution/requestApproval", "id": 0, "params": {"itemId": "c1", "command": "ls"}}));
    assert_eq!(play.reply(0)["decision"], "decline");
    assert_eq!(play.talk.len(), asked);

    // OpenCode asks for a command under a call that did not say it was one.
    let mut play = prompted(
        Program::OpenCode,
        Terms {
            shell: false,
            ..terms()
        },
    );
    play.gets(json!({"method": "session/request_permission", "id": 0, "params": {"toolCall": {"toolCallId": "c1", "title": "outil", "kind": "other", "rawInput": {"command": "ls"}}, "options": options()}}));
    assert_eq!(play.reply(0)["outcome"]["optionId"], "reject");
    assert!(!play
        .talk
        .iter()
        .any(|line| line["request"]["subtype"] == "can_use_tool"));
}

#[test]
fn codex_reads_during_its_work_what_the_user_writes() {
    let mut play = at_work(terms());
    play.writes("u2", "Et en bleu");
    assert_eq!(play.sent("turn/steer")["params"]["expectedTurnId"], "turn1");
    assert!(!play.took("u2"));
    play.gets(json!({"method": "item/started", "params": {"item": {"type": "userMessage", "id": "i", "clientId": "u2", "content": []}}}));
    assert!(play.took("u2"));

    // Too late for this turn: it opens the next one.
    play.writes("u3", "Et en grand");
    turn_ends(&mut play);
    assert_eq!(
        play.sent("turn/start")["params"]["input"][0]["text"],
        "Et en grand"
    );
    assert!(!play.talk.iter().any(|line| line["type"] == "result"));
}

#[test]
fn a_codex_conversation_taken_up_counts_only_what_is_new() {
    let mut play = codex(
        Terms {
            resume: Some(("t1".into(), false)),
            ..terms()
        },
        &[],
    );
    play.writes("u1", "Continue");
    play.answers("thread/resume", json!({"thread": {"id": "t1"}}));
    let total = |read: u64| json!({"total": {"inputTokens": read, "outputTokens": read / 10}, "last": {"inputTokens": 100, "outputTokens": 10}});
    play.gets(json!({"method": "thread/tokenUsage/updated", "params": {"turnId": "before", "tokenUsage": total(5000)}}));
    play.answers("turn/start", json!({"turn": {"id": "turn1"}}));
    play.gets(json!({"method": "thread/tokenUsage/updated", "params": {"turnId": "turn1", "tokenUsage": total(5100)}}));
    turn_ends(&mut play);
    assert_eq!(
        (
            &play.end()["usage"]["input_tokens"],
            &play.end()["usage"]["output_tokens"]
        ),
        (&json!(100), &json!(10))
    );
}

#[test]
fn a_tool_of_agion_answers_codex_after_the_users_hook() {
    let mut play = codex(terms(), &[ON_ACT]);
    play.answers("thread/start", json!({"thread": {"id": "t1"}}));
    let call = |id: u64| json!({"method": "item/tool/call", "id": id, "params": {"callId": format!("d{id}"), "tool": "delegate", "arguments": {"task": "x"}}});
    play.gets(call(0));
    assert_eq!(play.asked()["request"]["callback_id"], ON_ACT);
    play.tells(json!({}));
    let served = &play.asked()["request"]["message"]["params"];
    assert_eq!(
        (&served["name"], &served["arguments"]["task"]),
        (&json!("delegate"), &json!("x"))
    );
    play.tells(json!({"mcp_response": {"result": {"content": [{"type": "text", "text": "Mission faite"}]}}}));
    assert_eq!(
        play.reply(0),
        &json!({"contentItems": [{"type": "inputText", "text": "Mission faite"}], "success": true})
    );

    play.gets(call(1));
    play.tells(json!({"hookSpecificOutput": {"permissionDecision": "deny", "permissionDecisionReason": "Bloqué"}}));
    assert_eq!(
        (
            &play.reply(1)["success"],
            &play.reply(1)["contentItems"][0]["text"]
        ),
        (&json!(false), &json!("Bloqué"))
    );
}

#[test]
fn a_limit_of_codex_says_when_it_ends() {
    let mut play = at_work(terms());
    play.gets(json!({"method": "account/rateLimits/updated", "params": {"rateLimits": {"primary": {"usedPercent": 100, "windowDurationMins": 300, "resetsAt": 1_800_000_000}, "secondary": {"usedPercent": 20, "windowDurationMins": 10080, "resetsAt": 1_900_000_000}}}}));
    play.gets(json!({"method": "turn/completed", "params": {"turn": {"status": "failed", "error": {"message": "Limite atteinte", "codexErrorInfo": "usageLimitExceeded"}}}}));
    let told = &play
        .talk
        .iter()
        .rev()
        .find(|line| line["type"] == "rate_limit_event")
        .unwrap()["rate_limit_info"];
    assert_eq!(
        (&told["status"], &told["resetsAt"]),
        (&json!("rejected"), &json!(1_800_000_000))
    );
    assert_eq!(told["unifiedWindows"]["seven_day"]["utilization"], 0.2);
    assert_eq!(
        (&play.end()["limit"], &play.end()["result"]),
        (&json!(true), &json!("Limite atteinte"))
    );
}

#[test]
fn a_conversation_the_agent_has_lost_starts_again() {
    let resume = || Terms {
        resume: Some(("gone".into(), false)),
        ..terms()
    };
    let mut play = codex(resume(), &[]);
    play.fails(
        "thread/resume",
        json!({"message": "no rollout found for thread id gone"}),
    );
    assert!(play.end()["result"].as_str().unwrap().contains(LOST_THERE));

    let greeted = || {
        let mut play = Play::new(Acp::new(Program::OpenCode, resume(), None), &[]);
        play.answers(
            "initialize",
            json!({"agentCapabilities": {"sessionCapabilities": {"resume": {}}}}),
        );
        play
    };
    let mut play = greeted();
    play.fails(
        "session/resume",
        json!({"code": -32603, "message": "Internal error"}),
    );
    assert!(play.end()["result"].as_str().unwrap().contains(LOST_THERE));
    // An account signed out is another matter.
    let mut play = greeted();
    play.fails(
        "session/resume",
        json!({"code": -32000, "message": "Authentication required"}),
    );
    let why = play.end()["result"].as_str().unwrap();
    assert!(
        !why.contains(LOST_THERE) && why.contains("opencode auth login"),
        "{why}"
    );
}

fn options() -> Value {
    json!([{"optionId": "always", "kind": "allow_always"}, {"optionId": "once", "kind": "allow_once"}, {"optionId": "reject", "kind": "reject_once"}])
}

fn session() -> Value {
    json!({"sessionId": "s1", "configOptions": [{"id": "model", "category": "model", "currentValue": "m1", "options": [{"value": "m1"}, {"value": "m2"}]}]})
}

/// An agent of this protocol, at work on its first message.
fn prompted(who: Program, terms: Terms) -> Play {
    let mut play = Play::new(
        Acp::new(who, terms, Some("http://127.0.0.1:1/secret".into())),
        &[],
    );
    play.answers("initialize", json!({"agentCapabilities": {}}));
    play.answers("session/new", session());
    play.writes("u1", "Fais une page");
    play
}

fn update(play: &mut Play, told: Value) {
    play.gets(json!({"method": "session/update", "params": {"sessionId": "s1", "update": told}}));
}

#[test]
fn opencode_shows_and_asks_the_command_it_will_run() {
    let mut play = prompted(Program::OpenCode, terms());
    assert_eq!(
        play.sent("session/new")["params"]["mcpServers"][0]["url"],
        "http://127.0.0.1:1/secret"
    );
    let text = play.sent("session/prompt")["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap();
    assert!(text.contains("RÈGLES") && text.ends_with("Fais une page"));

    // It asks before it has told its command.
    update(
        &mut play,
        json!({"sessionUpdate": "tool_call", "toolCallId": "c1", "title": "bash", "kind": "execute", "status": "pending", "rawInput": {"cwd": "/work"}}),
    );
    assert!(play.blocks("tool_use").is_empty());
    play.gets(json!({"method": "session/request_permission", "id": 0, "params": {"toolCall": {"toolCallId": "c1", "title": "rm a.txt", "kind": "execute", "rawInput": {"command": "rm a.txt"}}, "options": options()}}));
    assert_eq!(play.blocks("tool_use")[0]["input"]["command"], "rm a.txt");
    assert_eq!(play.asked()["request"]["input"]["command"], "rm a.txt");
    play.tells(json!({"behavior": "allow"}));
    assert_eq!(
        play.reply(0)["outcome"],
        json!({"outcome": "selected", "optionId": "once"})
    );
    update(
        &mut play,
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed", "rawOutput": {"output": "absent", "metadata": {"exit": 1}}}),
    );
    assert_eq!(
        play.blocks("tool_result")[0]["content"],
        "Exit code 1\nabsent"
    );

    update(
        &mut play,
        json!({"sessionUpdate": "agent_message_chunk", "messageId": "a", "content": {"type": "text", "text": "Fi"}}),
    );
    update(
        &mut play,
        json!({"sessionUpdate": "agent_message_chunk", "messageId": "a", "content": {"type": "text", "text": "ni."}}),
    );
    play.answers("session/prompt", json!({"stopReason": "end_turn", "usage": {"inputTokens": 100, "outputTokens": 7, "totalTokens": 107}}));
    assert_eq!(play.blocks("text")[0]["text"], "Fini.");
    assert_eq!(
        (
            &play.end()["is_error"],
            &play.end()["usage"]["input_tokens"]
        ),
        (&json!(false), &json!(100))
    );
}

#[test]
fn a_refusal_is_told_to_an_agent_that_stopped_on_it() {
    let mut play = prompted(Program::Gemini, terms());
    let call = json!({"toolCallId": "run_shell_command__c1", "status": "pending", "title": "rm a.txt", "content": [], "kind": "execute"});
    play.gets(json!({"method": "session/request_permission", "id": 0, "params": {"toolCall": call, "options": options()}}));
    assert_eq!(play.asked()["request"]["input"]["command"], "rm a.txt");
    play.tells(json!({"behavior": "deny", "message": "Garde ce fichier."}));
    assert_eq!(play.reply(0)["outcome"]["optionId"], "reject");
    play.answers("session/prompt", json!({"stopReason": "cancelled"}));
    let text = play.sent("session/prompt")["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        text.contains("Garde ce fichier.") && !text.contains("RÈGLES"),
        "{text}"
    );
}

#[test]
fn an_acp_agent_reads_the_next_message_when_it_is_done() {
    let mut play = prompted(Program::CommandCode, terms());
    play.writes("u2", "Et en bleu");
    assert!(play.took("u1") && !play.took("u2"));
    play.answers("session/prompt", json!({"stopReason": "end_turn"}));
    assert!(play.took("u2"));
    assert_eq!(
        play.sent("session/prompt")["params"]["prompt"][0]["text"],
        "Et en bleu"
    );
    // A limit of the plan, as Command Code words it.
    play.fails("session/prompt", json!({"code": -32603, "message": "Usage limit", "data": {"kind": "usage_limit", "resetsAt": "2027-01-15T08:00:00Z"}}));
    assert_eq!(play.end()["limit"], true);
    let told = play
        .talk
        .iter()
        .find(|line| line["type"] == "rate_limit_event")
        .unwrap();
    assert_eq!(told["rate_limit_info"]["resetsAt"], 1_800_000_000);
}

#[test]
fn a_file_written_by_gemini_is_asked_with_its_content() {
    let mut play = prompted(Program::Gemini, terms());
    let call = json!({"toolCallId": "write_file__c1", "status": "pending", "title": "Writing to a.txt", "kind": "edit", "content": [{"type": "diff", "path": "/work/a.txt", "oldText": "", "newText": "un\n"}]});
    play.gets(json!({"method": "session/request_permission", "id": 0, "params": {"toolCall": call, "options": options()}}));
    let asked = &play.asked()["request"];
    assert_eq!(
        (&asked["tool_name"], &asked["input"]),
        (
            &json!("Write"),
            &json!({"file_path": "/work/a.txt", "content": "un\n"})
        )
    );
}

#[test]
fn an_agent_that_is_not_signed_in_says_how_to() {
    let mut play = Play::new(Acp::new(Program::CommandCode, terms(), None), &[]);
    play.answers("initialize", json!({}));
    play.fails("session/new", json!({"code": -32000, "message": "Not authenticated. Run `cmd login` in a terminal first."}));
    assert!(play.end()["result"]
        .as_str()
        .unwrap()
        .contains(others::sign_in(Program::CommandCode)));
}

#[test]
fn the_model_asked_is_set_before_the_first_message() {
    let mut play = Play::new(
        Acp::new(
            Program::CommandCode,
            Terms {
                model: "m2".into(),
                ..terms()
            },
            None,
        ),
        &[],
    );
    play.answers("initialize", json!({}));
    play.writes("u1", "Bonjour");
    play.answers("session/new", session());
    assert_eq!(
        play.sent("session/set_config_option")["params"]["value"],
        "m2"
    );
    assert!(!play
        .agent
        .iter()
        .any(|line| line["method"] == "session/prompt"));
    play.answers("session/set_config_option", json!({}));
    play.sent("session/prompt");
}

#[test]
fn a_call_through_the_lent_server_is_shown_and_answered() {
    let mut play = prompted(Program::OpenCode, terms());
    let (reply, mut answer) = oneshot::channel();
    play.with(|bridge, out| bridge.on_lent((json!({"id": 7, "method": "tools/call", "params": {"name": "delegate", "arguments": {"task": "x"}}}), reply), out));
    assert_eq!(play.blocks("tool_use")[0]["name"], "mcp__agion__delegate");
    play.tells(json!({"mcp_response": {"id": 1, "result": {"content": [{"type": "text", "text": "Mission faite"}]}}}));
    assert_eq!(answer.try_recv().unwrap()["id"], 7);
    assert_eq!(play.blocks("tool_result")[0]["content"], "Mission faite");
}

#[test]
fn a_conversation_is_told_again_without_the_rules() {
    let update = |kind: &str, text: &str| json!({"sessionUpdate": kind, "messageId": text, "content": {"type": "text", "text": text}});
    let first =
        "# Règles d'Agion, valables pour toute la conversation\nRÈGLES\n\n# Demande\nFais une page";
    let told = acp::told_again(
        Program::OpenCode,
        [
            update("user_message_chunk", first),
            update("agent_message_chunk", "Fini."),
        ]
        .iter(),
    );
    assert_eq!(
        told.iter().find(|line| line["type"] == "said").unwrap()["text"],
        "Fais une page"
    );
    assert!(told
        .iter()
        .any(|line| line["message"]["content"][0]["text"] == "Fini."));
}

#[test]
fn changes_are_read_as_the_parts_they_replace() {
    let one = edit(
        "/a",
        "--- a\n+++ a\n@@ -1,2 +1,2 @@\n un\n-deux\n+trois\n\\ No newline at end of file\n",
    );
    assert_eq!(
        one,
        json!({"file_path": "/a", "old_string": "un\ndeux\n", "new_string": "un\ntrois\n"})
    );
    assert_eq!(
        edit("/a", "@@\n-a\n+b\n@@\n-c\n+d\n")["edits"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        differing("1\n2\n3\n4\n5\n", "1\n2\nX\n4\n5\n"),
        ("2\n3\n4\n".into(), "2\nX\n4\n".into())
    );
    assert_eq!(nearest("max", &["low", "high"]), Some("high"));
    assert_eq!(nearest("medium", &["low", "high"]), Some("low"));
    assert_eq!(nearest("high", &[]), None);
}

#[tokio::test]
async fn only_the_agent_reaches_the_lent_server() {
    use tokio::net::TcpStream;
    let (lent, mut called) = lent::serve().await.unwrap();
    let (host, path) = lent
        .url
        .strip_prefix("http://")
        .and_then(|url| url.split_once('/'))
        .unwrap();
    let ask = |path: String, more: &'static str| async move {
        let mut socket = TcpStream::connect(host).await.unwrap();
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "delegate"}}).to_string();
        socket
            .write_all(
                format!(
                    "POST /{path} HTTP/1.1\r\n{more}Content-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut told = String::new();
        socket.read_to_string(&mut told).await.unwrap();
        told
    };
    assert!(ask("autre".into(), "").await.starts_with("HTTP/1.1 404"));
    assert!(ask(path.into(), "Origin: https://example.com\r\n")
        .await
        .starts_with("HTTP/1.1 404"));
    let (told, ()) = tokio::join!(ask(path.into(), ""), async {
        let (message, reply) = called.recv().await.unwrap();
        assert_eq!(message["params"]["name"], "delegate");
        reply.send(json!({"id": 1, "result": "ok"})).unwrap();
    });
    assert!(
        told.starts_with("HTTP/1.1 200") && told.contains(r#""result":"ok""#),
        "{told}"
    );
}
