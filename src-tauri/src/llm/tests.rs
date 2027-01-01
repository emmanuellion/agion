use super::*;

/// A service that gives these answers, one by connection, then the bodies it received.
pub(super) async fn serve(
    replies: Vec<(&'static str, &'static str)>,
) -> (String, tokio::task::JoinHandle<Vec<Value>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut bodies = Vec::new();
        for (status, reply) in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = vec![0u8; 8192];
            loop {
                let read = socket.read(&mut buffer).await.unwrap();
                request.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&request).to_string();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .to_lowercase()
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if body.len() >= length || read == 0 {
                        bodies.push(serde_json::from_str::<Value>(body).unwrap());
                        break;
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
        bodies
    });
    (format!("http://{address}"), server)
}

#[tokio::test]
async fn refused_images_are_left_out_and_the_request_sent_again() {
    let done = r#"{"choices":[{"message":{"content":"ok"}}]}"#;
    let messages = [json!({"role": "user", "content": [
        {"type": "text", "text": "Regarde"},
        {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}}]})];
    let params = ChatParams {
        temperature: 0.3,
        top_p: 0.9,
        max_tokens: 10,
        reasoning_effort: "none".into(),
        grammar: None,
    };
    for refusal in [
        (
            "404 Not Found",
            "No endpoints found that support image input",
        ),
        ("500 Internal Server Error", "image input is not supported"),
        (
            "400 Bad Request",
            "unknown variant `image_url`, expected `text`",
        ),
    ] {
        let (url, server) = serve(vec![refusal, ("200 OK", done), ("200 OK", done)]).await;
        let client = ChatClient::from_url(url, reqwest::Client::new());
        for _ in 0..2 {
            assert_eq!(
                client.complete(&messages, &[], &params).await.unwrap().0,
                "ok"
            );
        }
        let bodies = server.await.unwrap();
        assert!(bodies[0].to_string().contains("QUJD"));
        // Not tried again, and nothing else is given up.
        for body in &bodies[1..] {
            assert!(
                !body.to_string().contains("QUJD")
                    && body["messages"][0]["content"][0]["text"] == "Regarde"
            );
            assert_eq!(body["reasoning_effort"], "none");
        }
    }
    // Something else is wrong: the images stay.
    let client = ChatClient::from_url("http://x".into(), reqwest::Client::new());
    assert!(!client.drop_refused(429, "too many images", &messages, "low"));
    assert!(!client.drop_refused(
        400,
        "maximum context length, images included",
        &messages,
        "low"
    ));
    assert!(!client.drop_refused(
        400,
        "bad",
        &[json!({"role": "user", "content": "x"})],
        "low"
    ));
}

#[test]
fn a_connection_sends_its_own_headers() {
    let sent = |own: &[(&str, &str)], key: &str| {
        let profile = crate::config::ApiProfile {
            base_url: "https://x.test/v1".into(),
            model: "m".into(),
            api_key: key.into(),
            headers: own
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            ..Default::default()
        };
        let client = ChatClient::for_profile(
            &profile,
            reqwest::Client::new(),
            std::path::Path::new("."),
            "conv-1",
        )?;
        let request = client
            .auth(client.http.get(&client.chat_url))
            .build()
            .unwrap();
        let mut lines: Vec<String> = request
            .headers()
            .iter()
            .map(|(name, value)| format!("{name}: {}", value.to_str().unwrap()))
            .collect();
        lines.sort();
        Ok::<_, String>(lines)
    };
    assert_eq!(sent(&[], "k").unwrap(), ["authorization: Bearer k"]);
    assert_eq!(
        sent(
            &[
                ("X-Session-Id", "{conversation}"),
                ("X-Org", " "),
                ("X-App", "agion")
            ],
            "k"
        )
        .unwrap(),
        [
            "authorization: Bearer k",
            "x-app: agion",
            "x-session-id: conv-1"
        ]
    );
    // The key goes where the service wants it, and nowhere else.
    assert_eq!(sent(&[("api-key", "{key}")], "k").unwrap(), ["api-key: k"]);
    assert_eq!(
        sent(&[("Authorization", "Basic abc")], "k").unwrap(),
        ["authorization: Basic abc"]
    );
    assert!(sent(&[("X Bad", "1")], "k").unwrap_err().contains("X Bad"));
    assert!(sent(&[("X-Bad", "a\nb")], "k").is_err());
}

#[test]
fn parses_streamed_tool_calls() {
    let lines = [
        r#"data: {"choices":[{"delta":{"role":"assistant","content":null}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_0","type":"function","function":{"name":"list_dir","arguments":"{"}}]}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"path\":"}}]}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":" \".\""}}]}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"}"}}]}}]}"#,
        r#"data: {"choices":[{"finish_reason":"tool_calls","delta":{}}]}"#,
        r#"data: {"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15},"timings":{"cache_n":4,"prompt_n":6,"prompt_ms":12.5,"predicted_n":5,"predicted_ms":100.0}}"#,
        "data: [DONE]",
    ];
    let mut parser = SseParser::default();
    let mut deltas = String::new();
    let mut cb = |_kind: DeltaKind, text: &str| deltas.push_str(text);
    let mut done = false;
    for line in lines {
        if parser.push_line(line, &mut cb).unwrap() {
            done = true;
            break;
        }
    }
    assert!(done);
    let turn = parser.finish().unwrap();
    assert_eq!(turn.tool_calls.len(), 1);
    assert_eq!(turn.tool_calls[0].function.name, "list_dir");
    assert_eq!(turn.tool_calls[0].function.arguments, "{\"path\": \".\"}");
    assert_eq!(turn.usage.total_tokens, 15);
    assert_eq!(
        turn.timings,
        Some(Timings {
            cache_n: 4,
            prompt_n: 6,
            prompt_ms: 12.5,
            predicted_n: 5,
            predicted_ms: 100.0
        })
    );
    assert_eq!(turn.usage.cached_tokens, 4);
    assert_eq!(turn.finish_reason.as_deref(), Some("tool_calls"));
    assert_eq!(deltas, "list_dir");
}

/// A service that does not know the field: the conversation goes on without it.
#[tokio::test]
async fn refused_reasoning_is_left_out_and_the_request_sent_again() {
    let done = r#"{"choices":[{"message":{"content":"ok"}}]}"#;
    let messages = [
        json!({"role": "user", "content": "x"}),
        json!({"role": "assistant", "content": "y", "reasoning_content": "PENSEE"}),
    ];
    let params = ChatParams {
        temperature: 0.3,
        top_p: 0.9,
        max_tokens: 10,
        reasoning_effort: "medium".into(),
        grammar: None,
    };
    let refusal = r#"{"error":"messages.1.reasoning_content: Extra inputs are not permitted"}"#;
    let (url, server) = serve(vec![
        ("400 Bad Request", refusal),
        ("200 OK", done),
        ("200 OK", done),
    ])
    .await;
    let client = ChatClient::from_url(url, reqwest::Client::new());
    for _ in 0..2 {
        assert_eq!(
            client.complete(&messages, &[], &params).await.unwrap().0,
            "ok"
        );
    }
    let bodies = server.await.unwrap();
    assert_eq!(bodies[0]["messages"][1]["reasoning_content"], "PENSEE");
    for body in &bodies[1..] {
        assert_eq!(
            body["messages"][1],
            json!({"role": "assistant", "content": "y"})
        );
        assert_eq!(body["reasoning_effort"], "medium");
    }
    // Asked for, not refused; and nothing to leave out when none was sent.
    let client = ChatClient::from_url("http://x".into(), reqwest::Client::new());
    assert!(!client.drop_refused(
        400,
        "The `reasoning_content` must be passed back to the API",
        &messages,
        "medium"
    ));
    assert!(!client.drop_refused(400, refusal, &messages[..1], "medium"));
}

#[test]
fn no_reasoning_is_asked_for_and_left_out_once_refused() {
    let params = ChatParams {
        temperature: 0.3,
        top_p: 0.9,
        max_tokens: 100,
        reasoning_effort: "none".into(),
        grammar: None,
    };
    let client = ChatClient::from_url("http://x".into(), reqwest::Client::new());
    assert_eq!(
        client.chat_body(&[], &[], &params)["reasoning_effort"],
        "none"
    );
    // Too long is another matter, and so is a missing key.
    assert!(!client.drop_rejected(400, "maximum context length is 8192 tokens", "none"));
    assert!(!client.drop_rejected(401, "invalid key", "none"));
    assert!(!client.drop_rejected(400, "invalid value", "low"));
    assert!(client.drop_rejected(400, "Invalid value: 'none'", "none"));
    assert!(client
        .chat_body(&[], &[], &params)
        .get("reasoning_effort")
        .is_none());
    // Asked again once, not forever.
    assert!(!client.drop_rejected(400, "Invalid value: 'none'", "none"));
    // The other levels still go: the conversation may use one.
    let high = ChatParams {
        reasoning_effort: "high".into(),
        ..params
    };
    assert_eq!(
        client.chat_body(&[], &[], &high)["reasoning_effort"],
        "high"
    );
}

fn service(base_url: &str, model: &str) -> ChatClient {
    let profile = crate::config::ApiProfile {
        base_url: base_url.into(),
        model: model.into(),
        api_key: "k".into(),
        ..Default::default()
    };
    ChatClient::for_profile(
        &profile,
        reqwest::Client::new(),
        std::path::Path::new("."),
        "conv-1",
    )
    .unwrap()
}

#[test]
fn every_service_is_told_how_to_find_the_conversation_in_its_cache() {
    let params = ChatParams {
        temperature: 0.3,
        top_p: 0.9,
        max_tokens: 10,
        reasoning_effort: "low".into(),
        grammar: None,
    };
    let messages = [
        json!({"role": "system", "content": "règles"}),
        json!({"role": "user", "content": "lis"}),
        json!({"role": "assistant", "content": "", "tool_calls": [{"id": "c1"}]}),
        json!({"role": "tool", "tool_call_id": "c1", "content": "A"}),
        json!({"role": "user", "content": [
            {"type": "text", "text": "et ça ?"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}}]}),
    ];
    let sent = |url: &str, model: &str| service(url, model).chat_body(&messages, &[], &params);
    let sticky = |url: &str, name: &str| {
        let client = service(url, "m");
        client
            .headers
            .get(name)
            .map(|value| value.to_str().unwrap().to_string())
    };

    for url in [
        "https://api.openai.com/v1",
        "https://api.mistral.ai/v1",
        "https://api.moonshot.ai/v1",
    ] {
        let body = sent(url, "m");
        assert_eq!(body["prompt_cache_key"], "conv-1");
        assert_eq!(body["messages"], json!(messages), "{url} needs no marks");
    }
    let mark = json!({"type": "ephemeral"});
    for (url, model) in [
        ("https://openrouter.ai/api/v1", "anthropic/claude-sonnet"),
        ("https://openrouter.ai/api/v1", "qwen/qwen3-max"),
        (
            "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
            "glm",
        ),
        ("https://ai-gateway.vercel.sh/v1", "minimax/m2"),
        ("https://proxy.example.com/v1", "Claude-Opus"),
    ] {
        let sent = sent(url, model)["messages"].clone();
        assert_eq!(
            sent[0]["content"],
            json!([{"type": "text", "text": "règles", "cache_control": mark}])
        );
        assert_eq!(
            sent[1]["content"],
            json!([{"type": "text", "text": "lis", "cache_control": mark}])
        );
        assert!((2..4).all(|at| sent[at] == messages[at]));
        assert_eq!(sent[4]["content"][0]["cache_control"], mark);
        assert_eq!(sent[4]["content"][1], messages[4]["content"][1]);
    }
    assert_eq!(
        sticky("https://openrouter.ai/api/v1", "x-session-id").as_deref(),
        Some("conv-1")
    );
    assert_eq!(
        sticky("https://ai-gateway.vercel.sh/v1", "x-session-affinity").as_deref(),
        Some("conv-1")
    );
    assert_eq!(
        sticky("https://opencode.ai/inference/go/v1", "x-opencode-session").as_deref(),
        Some("conv-1")
    );
    assert_eq!(sticky("https://api.openai.com/v1", "x-session-id"), None);

    // A server of this computer finds its prefix by itself.
    let local = sent("http://localhost:1234/v1", "claude-distill");
    assert!(local.get("prompt_cache_key").is_none());
    assert_eq!(local["messages"], json!(messages));
}

#[test]
fn anthropic_is_spoken_to_in_the_format_that_has_a_cache() {
    let client = service("https://api.anthropic.com/v1", "claude-opus");
    assert_eq!(client.chat_url, "https://api.anthropic.com/v1/messages");
    assert_eq!(client.headers["x-api-key"], "k");
    assert!(
        client.headers.contains_key("anthropic-version")
            && !client.headers.contains_key("authorization")
    );
}

/// The cache is only a help: a service that refuses its fields answers without them.
#[tokio::test]
async fn refused_cache_fields_are_left_out_and_the_request_sent_again() {
    let done = r#"{"choices":[{"message":{"content":"ok"}}]}"#;
    let params = ChatParams {
        temperature: 0.3,
        top_p: 0.9,
        max_tokens: 10,
        reasoning_effort: "low".into(),
        grammar: None,
    };
    let messages = [json!({"role": "user", "content": "x"})];
    for (refusal, marked) in [
        ("Unknown name \"prompt_cache_key\"", true),
        ("bad request", false),
    ] {
        let (url, server) = serve(vec![("400 Bad Request", refusal), ("200 OK", done)]).await;
        let mut client = ChatClient::from_url(url, reqwest::Client::new());
        client.cache_key = Some("conv-1".into());
        client.marks = true;
        assert_eq!(
            client.complete(&messages, &[], &params).await.unwrap().0,
            "ok"
        );
        let bodies = server.await.unwrap();
        assert_eq!(bodies[0]["prompt_cache_key"], "conv-1");
        assert!(bodies[1].get("prompt_cache_key").is_none());
        assert_eq!(
            bodies[1]["messages"][0]["content"].is_array(),
            marked,
            "{refusal}"
        );
        assert!(
            !client.drop_cache_hints(400, "bad") || marked,
            "nothing is left to drop"
        );
    }
    let client = ChatClient::from_url("https://x.test".into(), reqwest::Client::new());
    assert!(!client.drop_cache_hints(400, "bad"));
}

#[test]
fn drops_parameters_the_endpoint_rejected() {
    let params = ChatParams {
        temperature: 0.3,
        top_p: 0.9,
        max_tokens: 100,
        reasoning_effort: "high".into(),
        grammar: Some("root ::= \"x\"".into()),
    };
    let client = ChatClient::from_url("http://x".into(), reqwest::Client::new());
    let body = client.chat_body(&[], &[], &params);
    assert_eq!(body["max_tokens"], 100);
    assert_eq!(body["reasoning_effort"], "high");
    assert!(body.get("grammar").is_none());

    let error = r#"{"error":{"message":"Unsupported parameter: 'max_tokens'. Use 'max_completion_tokens'."}}"#;
    let param = rejected_param(error).unwrap();
    client.rejected.lock().unwrap().insert(param);
    client.rejected.lock().unwrap().insert("temperature");
    let body = client.chat_body(&[], &[], &params);
    assert!(body.get("max_tokens").is_none());
    assert_eq!(body["max_completion_tokens"], 100);
    assert!(body.get("temperature").is_none());
    assert!(rejected_param("context length exceeded").is_none());
}

/// A reasoning model refuses max_tokens, then temperature: complete asks
/// again without them.
#[tokio::test]
async fn complete_drops_parameters_the_endpoint_rejected() {
    let (base_url, server) = serve(vec![
        ("400 Bad Request", r#"{"error":{"message":"Unsupported parameter: 'max_tokens'"}}"#),
        ("400 Bad Request", r#"{"error":{"message":"Unsupported value: 'temperature'"}}"#),
        (
            "200 OK",
            r#"{"choices":[{"message":{"content":"résumé"}}],"usage":{"prompt_tokens":40,"completion_tokens":6,"prompt_tokens_details":{"cached_tokens":10}}}"#,
        ),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let client = ChatClient::from_url(base_url, reqwest::Client::new())
        .with_model(Some("flash".into()))
        .with_meter(Meter {
            data_dir: dir.path().to_path_buf(),
            profile: "p1".into(),
            session: None,
        });
    let messages = [json!({"role": "user", "content": "u"})];
    let params = ChatParams {
        temperature: 0.2,
        top_p: 1.0,
        max_tokens: 50,
        reasoning_effort: "low".into(),
        grammar: None,
    };
    assert_eq!(
        client.complete(&messages, &[], &params).await.unwrap(),
        ("résumé".to_string(), false)
    );
    // Refused requests cost nothing: only the answered one is counted.
    let counted = crate::usage::summary(dir.path(), "p1");
    assert_eq!(
        counted.models[0].total,
        crate::usage::Counters {
            requests: 1,
            input: 30,
            cached: 10,
            output: 6
        }
    );
    let bodies = server.await.unwrap();
    assert_eq!(bodies[0]["max_tokens"], 50);
    assert_eq!(bodies[2]["max_completion_tokens"], 50);
    assert!(bodies[2].get("max_tokens").is_none());
    assert!(bodies[2].get("temperature").is_none());
}

/// Stop doit couper une requête sans réponse, puis un flux sans premier token.
#[tokio::test]
async fn stop_interrupts_a_silent_server() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    for headers in [
        None,
        Some("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n"),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0u8; 8192];
            let _ = socket.read(&mut buffer).await;
            if let Some(headers) = headers {
                socket.write_all(headers.as_bytes()).await.unwrap();
            }
            std::future::pending::<()>().await;
        });
        let client = ChatClient::from_url(format!("http://{address}"), reqwest::Client::new());
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            flag.store(true, Ordering::Relaxed);
        });
        let params = ChatParams {
            temperature: 0.3,
            top_p: 0.9,
            max_tokens: 100,
            reasoning_effort: "none".into(),
            grammar: None,
        };
        let outcome = tokio::time::timeout(
            Duration::from_secs(5),
            client.stream_chat(&[], &[], &params, &cancel, &mut |_, _| {}),
        )
        .await;
        assert!(
            matches!(outcome, Ok(Err(LlmError::Cancelled))),
            "{outcome:?}"
        );
        server.abort();
    }
}

#[test]
fn api_urls_keep_their_own_version_prefix() {
    let http = reqwest::Client::new();
    let api = ChatClient::from_url("https://api.deepseek.com/".into(), http.clone());
    assert_eq!(api.chat_url, "https://api.deepseek.com/chat/completions");
    assert_eq!(api.idle_timeout(), STREAM_IDLE_TIMEOUT);
    let openai = ChatClient::from_url("https://api.openai.com/v1".into(), http.clone());
    assert_eq!(
        openai.chat_url,
        "https://api.openai.com/v1/chat/completions"
    );
    let local = ChatClient::new(18080, http);
    assert_eq!(local.chat_url, "http://127.0.0.1:18080/v1/chat/completions");
    assert_eq!(local.idle_timeout(), LOCAL_IDLE_TIMEOUT);
    let served = ChatClient::from_url("http://localhost:8000/v1".into(), reqwest::Client::new());
    assert_eq!(served.idle_timeout(), LOCAL_IDLE_TIMEOUT);
}

#[test]
fn parses_reasoning_and_content() {
    let mut parser = SseParser::default();
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut cb = |kind: DeltaKind, text: &str| match kind {
        DeltaKind::Content => content.push_str(text),
        DeltaKind::Reasoning => reasoning.push_str(text),
        DeltaKind::ToolCall => {}
    };
    parser
        .push_line(
            r#"data: {"choices":[{"delta":{"reasoning_content":"je réfléchis"}}]}"#,
            &mut cb,
        )
        .unwrap();
    parser
        .push_line(
            r#"data: {"choices":[{"delta":{"content":"Bonjour"}}]}"#,
            &mut cb,
        )
        .unwrap();
    let turn = parser.finish().unwrap();
    assert_eq!(reasoning, "je réfléchis");
    assert_eq!(content, "Bonjour");
    assert_eq!(turn.content.as_deref(), Some("Bonjour"));
    assert_eq!(turn.reasoning.as_deref(), Some("je réfléchis"));
}

#[test]
fn rejects_empty_turn() {
    let parser = SseParser::default();
    assert!(parser.finish().is_err());
}

type Fed = (
    SseParser,
    Vec<(DeltaKind, String)>,
    Vec<Result<bool, LlmError>>,
);

/// Feeds lines to a fresh parser; returns it with every (kind, text)
/// passed to the callback and the result of each line.
fn feed(lines: &[&str]) -> Fed {
    let mut parser = SseParser::default();
    let mut deltas = Vec::new();
    let mut results = Vec::new();
    {
        let mut cb = |kind: DeltaKind, text: &str| deltas.push((kind, text.to_string()));
        for line in lines {
            results.push(parser.push_line(line, &mut cb));
        }
    }
    (parser, deltas, results)
}

#[test]
fn ignores_lines_without_data() {
    let (parser, deltas, results) = feed(&[
        "",
        ": keep-alive",
        "event: message",
        "id: 3",
        "data:",
        "data:    ",
        r#"{"choices":[{"delta":{"content":"x"}}]}"#,
    ]);
    assert!(results.iter().all(|r| matches!(r, Ok(false))));
    assert!(deltas.is_empty());
    assert!(parser.finish().is_err());
}

#[test]
fn done_sentinel_ends_the_stream() {
    let (_, _, results) = feed(&["data: [DONE]", "data:[DONE]", "data:  [DONE]  "]);
    assert!(results.iter().all(|r| matches!(r, Ok(true))));
    // Only the exact sentinel counts.
    let (_, _, results) = feed(&["data: [done]"]);
    assert!(matches!(results[0], Err(LlmError::Parse(_))));
}

#[test]
fn malformed_json_is_a_parse_error_naming_the_data() {
    let (_, deltas, results) = feed(&["data: {\"choices\": [", "data: not json"]);
    match &results[0] {
        Err(LlmError::Parse(msg)) => assert!(msg.ends_with(" — {\"choices\": ["), "{msg}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(&results[1], Err(LlmError::Parse(msg)) if msg.ends_with(" — not json")));
    assert!(deltas.is_empty());
}

#[test]
fn error_payloads_become_stream_errors() {
    let (_, deltas, results) = feed(&[
        r#"data: {"error":{"message":"quota dépassé","code":429}}"#,
        r#"data: {"error":"surchargé"}"#,
        r#"data: {"error":{"code":500}}"#,
        r#"data: {"error":null,"choices":[{"delta":{"content":"x"}}]}"#,
        r#"data: {"error":{"message":"m"},"choices":[{"delta":{"content":"y"}}]}"#,
    ]);
    let messages: Vec<String> = results
        .iter()
        .map(|r| match r {
            Err(LlmError::Stream(msg)) => msg.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        messages,
        [
            "quota dépassé",
            "surchargé",
            "erreur inconnue",
            "erreur inconnue",
            "m"
        ]
    );
    // An error line stops before any delta is read.
    assert!(deltas.is_empty());
}

#[test]
fn reads_usage_from_every_provider_shape() {
    // OpenAI and llama.cpp nest the cached count.
    let (parser, _, _) = feed(&[
        r#"data: {"choices":[{"delta":{"content":"a"}}]}"#,
        r#"data: {"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":20,"total_tokens":120,"prompt_tokens_details":{"cached_tokens":64}}}"#,
    ]);
    let turn = parser.finish().unwrap();
    assert_eq!(turn.usage.prompt_tokens, 100);
    assert_eq!(turn.usage.completion_tokens, 20);
    assert_eq!(turn.usage.total_tokens, 120);
    assert_eq!(turn.usage.cached_tokens, 64);
    assert_eq!(turn.timings, None);
    assert_eq!(turn.finish_reason, None);

    // DeepSeek names it apart, and wins over the nested count.
    let (parser, _, _) = feed(&[
        r#"data: {"choices":[{"delta":{"content":"a"}}]}"#,
        r#"data: {"usage":{"prompt_tokens":7,"prompt_cache_hit_tokens":5,"prompt_tokens_details":{"cached_tokens":1}}}"#,
    ]);
    let turn = parser.finish().unwrap();
    assert_eq!(turn.usage.prompt_tokens, 7);
    assert_eq!(turn.usage.completion_tokens, 0);
    assert_eq!(turn.usage.total_tokens, 0);
    assert_eq!(turn.usage.cached_tokens, 5);

    // What was written to the cache: OpenRouter and OpenAI, Alibaba, then others.
    let counts = |usage: Value| {
        (
            parse_usage(&usage).cached_tokens,
            parse_usage(&usage).cache_write_tokens,
        )
    };
    let nested = json!({"prompt_tokens_details": {"cached_tokens": 3, "cache_write_tokens": 4}});
    assert_eq!(counts(nested), (3, 4));
    assert_eq!(
        counts(json!({"prompt_tokens_details": {"cache_creation_input_tokens": 6}})),
        (0, 6)
    );
    assert_eq!(
        counts(json!({"cached_tokens": 8, "cache_creation_input_tokens": 9})),
        (8, 9)
    );

    // A null usage keeps the last one; a later usage replaces it whole.
    let (parser, _, _) = feed(&[
        r#"data: {"choices":[{"delta":{"content":"a"}}],"usage":{"total_tokens":9,"prompt_cache_hit_tokens":2}}"#,
        r#"data: {"choices":[{"delta":{"content":"b"}}],"usage":null}"#,
    ]);
    let turn = parser.finish().unwrap();
    assert_eq!(turn.usage.total_tokens, 9);
    assert_eq!(turn.usage.cached_tokens, 2);
    let (parser, _, _) = feed(&[
        r#"data: {"choices":[{"delta":{"content":"a"}}],"usage":{"total_tokens":9,"prompt_cache_hit_tokens":2}}"#,
        r#"data: {"usage":{"prompt_tokens":3}}"#,
    ]);
    let turn = parser.finish().unwrap();
    assert_eq!(turn.usage.prompt_tokens, 3);
    assert_eq!(turn.usage.total_tokens, 0);
    assert_eq!(turn.usage.cached_tokens, 0);
}

#[test]
fn reads_llama_cpp_timings() {
    let (parser, _, results) = feed(&[
        r#"data: {"choices":[{"delta":{"content":"a"}}],"timings":{"prompt_n":3,"predicted_ms":7}}"#,
        r#"data: {"choices":[],"timings":"oops"}"#,
        r#"data: {"timings":null}"#,
    ]);
    assert!(results.iter().all(|r| matches!(r, Ok(false))));
    let turn = parser.finish().unwrap();
    assert_eq!(
        turn.timings,
        Some(Timings {
            cache_n: 0,
            prompt_n: 3,
            prompt_ms: 0.0,
            predicted_n: 0,
            predicted_ms: 7.0
        })
    );
    // No usage cached count: the timings' cache_n (0 here) fills it.
    assert_eq!(turn.usage.cached_tokens, 0);

    // usage.cached_tokens wins over timings.cache_n when non-zero.
    let (parser, _, _) = feed(&[
        r#"data: {"choices":[{"delta":{"content":"a"}}],"usage":{"prompt_cache_hit_tokens":2},"timings":{"cache_n":8}}"#,
    ]);
    assert_eq!(parser.finish().unwrap().usage.cached_tokens, 2);
}

#[test]
fn records_the_last_finish_reason() {
    let (parser, deltas, results) = feed(&[
        r#"data: {"choices":[{"delta":{"content":"a"},"finish_reason":null}]}"#,
        r#"data: {"choices":[{"finish_reason":"length"}]}"#,
        r#"data: {"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        r#"data: {"choices":[{"delta":{"content":"b"}}]}"#,
        r#"data: {"choices":[{"finish_reason":42}]}"#,
        r#"data: {"choices":{"0":{"finish_reason":"x"}}}"#,
        r#"data: {"object":"chat.completion.chunk"}"#,
    ]);
    assert!(results.iter().all(|r| matches!(r, Ok(false))));
    assert_eq!(
        deltas,
        [
            (DeltaKind::Content, "a".to_string()),
            (DeltaKind::Content, "b".to_string())
        ]
    );
    let turn = parser.finish().unwrap();
    assert_eq!(turn.finish_reason.as_deref(), Some("stop"));
    assert_eq!(turn.content.as_deref(), Some("ab"));
}

#[test]
fn streams_content_and_reasoning_in_order() {
    let (parser, deltas, _) = feed(&[
        r#"data: {"choices":[{"delta":{"role":"assistant","content":""}}]}"#,
        r#"data: {"choices":[{"delta":{"reasoning_content":"pen"}}]}"#,
        r#"data: {"choices":[{"delta":{"reasoning_content":"sons","content":null}}]}"#,
        r#"data: {"choices":[{"delta":{"reasoning_content":"","content":"Ré"}}]}"#,
        // Content then reasoning within one delta.
        r#"data: {"choices":[{"delta":{"content":"ponse","reasoning_content":"!"}}]}"#,
        // Only the first choice is read.
        r#"data: {"choices":[{"delta":{"content":"."}},{"delta":{"content":"ignoré"}}]}"#,
        // `reasoning`, OpenRouter's name, alone then next to the other one.
        r#"data: {"choices":[{"delta":{"reasoning":" fin"}}]}"#,
        r#"data: {"choices":[{"delta":{"reasoning_content":"e","reasoning":"e"}}]}"#,
        r#"data:{"choices":[{"delta":{"content":7}}]}"#,
    ]);
    assert_eq!(
        deltas,
        [
            (DeltaKind::Reasoning, "pen".to_string()),
            (DeltaKind::Reasoning, "sons".to_string()),
            (DeltaKind::Content, "Ré".to_string()),
            (DeltaKind::Content, "ponse".to_string()),
            (DeltaKind::Reasoning, "!".to_string()),
            (DeltaKind::Content, ".".to_string()),
            (DeltaKind::Reasoning, " fin".to_string()),
            (DeltaKind::Reasoning, "e".to_string()),
        ]
    );
    let turn = parser.finish().unwrap();
    assert_eq!(turn.content.as_deref(), Some("Réponse."));
    assert_eq!(turn.reasoning.as_deref(), Some("pensons! fine"));
    assert!(turn.tool_calls.is_empty());
}

#[test]
fn reasoning_alone_is_a_turn() {
    let (parser, _, _) = feed(&[r#"data: {"choices":[{"delta":{"reasoning_content":"r"}}]}"#]);
    let turn = parser.finish().unwrap();
    assert_eq!(turn.content, None);
    assert_eq!(turn.reasoning.as_deref(), Some("r"));
}

#[test]
fn assembles_interleaved_tool_calls() {
    let (parser, deltas, results) = feed(&[
        r#"data: {"choices":[{"delta":{"content":"Je regarde."}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"call_b","function":{"name":"read_file","arguments":""}}]}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","function":{"name":"list_dir"}}]}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"autre","function":{"arguments":"{\"path\":"}},{"index":0,"function":{"arguments":"{}"}}]}}]}"#,
        // A repeated name is not reported again but still replaces the stored one.
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"function":{"name":"read_file2","arguments":"\"a.rs\"}"}}]}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"","function":{"name":""}}]}}]}"#,
        r#"data: {"choices":[{"finish_reason":"tool_calls","delta":{}}]}"#,
        "data: [DONE]",
    ]);
    assert!(matches!(results.last(), Some(Ok(true))));
    assert_eq!(
        deltas,
        [
            (DeltaKind::Content, "Je regarde.".to_string()),
            (DeltaKind::ToolCall, "read_file".to_string()),
            (DeltaKind::ToolCall, "list_dir".to_string()),
        ]
    );
    let turn = parser.finish().unwrap();
    assert_eq!(turn.content.as_deref(), Some("Je regarde."));
    // Ordered by index, not by arrival.
    let calls: Vec<(&str, &str, &str)> = turn
        .tool_calls
        .iter()
        .map(|c| {
            (
                c.id.as_str(),
                c.function.name.as_str(),
                c.function.arguments.as_str(),
            )
        })
        .collect();
    assert_eq!(
        calls,
        [
            ("call_a", "list_dir", "{}"),
            ("call_b", "read_file2", "{\"path\":\"a.rs\"}"),
        ]
    );
}

#[test]
fn tool_calls_without_index_or_id_or_arguments() {
    let (parser, deltas, _) = feed(&[
        // No index: the position in the array stands in for it.
        r#"data: {"choices":[{"delta":{"tool_calls":[{"function":{"name":"a"}},{"function":{"name":"b","arguments":"  "}}]}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":"x","function":{"arguments":"{\"k\":1}"}}]}}]}"#,
    ]);
    assert_eq!(
        deltas,
        [
            (DeltaKind::ToolCall, "a".to_string()),
            (DeltaKind::ToolCall, "b".to_string()),
        ]
    );
    let turn = parser.finish().unwrap();
    let calls: Vec<(&str, &str, &str)> = turn
        .tool_calls
        .iter()
        .map(|c| {
            (
                c.id.as_str(),
                c.function.name.as_str(),
                c.function.arguments.as_str(),
            )
        })
        .collect();
    // Missing id: call_<index>. Blank arguments: an empty object.
    assert_eq!(calls, [("call_0", "a", "{\"k\":1}"), ("call_1", "b", "{}")]);
    assert_eq!(turn.content, None);
}

#[test]
fn tool_calls_without_index_are_told_apart_by_id() {
    let (parser, _, _) = feed(&[
        r#"data: {"choices":[{"delta":{"tool_calls":[{"id":"a","function":{"name":"x","arguments":"{\"n\":"}}]}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"id":"a","function":{"arguments":"1}"}}]}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"id":"b","function":{"name":"y","arguments":"{}"}}]}}]}"#,
    ]);
    let turn = parser.finish().unwrap();
    let calls: Vec<(&str, &str, &str)> = turn
        .tool_calls
        .iter()
        .map(|c| {
            (
                c.id.as_str(),
                c.function.name.as_str(),
                c.function.arguments.as_str(),
            )
        })
        .collect();
    assert_eq!(calls, [("a", "x", "{\"n\":1}"), ("b", "y", "{}")]);
}

#[test]
fn tool_call_without_name_fails_the_turn() {
    let (parser, deltas, results) = feed(&[
        r#"data: {"choices":[{"delta":{"content":"a","tool_calls":[{"index":2,"id":"c","function":{"arguments":"{}"}}]}}]}"#,
    ]);
    assert!(matches!(results[0], Ok(false)));
    assert_eq!(deltas, [(DeltaKind::Content, "a".to_string())]);
    match parser.finish() {
        Err(LlmError::Parse(msg)) => {
            assert_eq!(msg, "appel d'outil 2 sans nom (réponse tronquée ?)")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn non_array_tool_calls_are_ignored() {
    let (parser, deltas, _) = feed(&[
        r#"data: {"choices":[{"delta":{"content":"a","tool_calls":null}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":{"index":0,"function":{"name":"x"}}}}]}"#,
    ]);
    assert_eq!(deltas, [(DeltaKind::Content, "a".to_string())]);
    assert!(parser.finish().unwrap().tool_calls.is_empty());
}

#[tokio::test]
async fn a_key_that_is_missing_or_refused_is_said_in_plain_words() {
    let params = ChatParams {
        temperature: 0.3,
        top_p: 0.9,
        max_tokens: 10,
        reasoning_effort: "none".into(),
        grammar: None,
    };
    let messages = [json!({"role": "user", "content": "Bonjour"})];
    let told = async |status: &'static str, key: &str, own: &[(&str, &str)], provider: bool| {
        let (url, _server) = serve(vec![(status, "non")]).await;
        let profile = crate::config::ApiProfile {
            name: "Mon service".into(),
            base_url: url,
            model: "m".into(),
            api_key: key.into(),
            headers: own
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            models: provider.then(Vec::new),
            ..Default::default()
        };
        let client = ChatClient::for_profile(
            &profile,
            reqwest::Client::new(),
            std::path::Path::new("."),
            "",
        )
        .unwrap();
        let cancel = AtomicBool::new(false);
        client
            .stream_chat(&messages, &[], &params, &cancel, &mut |_, _| {})
            .await
            .unwrap_err()
            .to_string()
    };
    let missing = |page: &str| {
        format!("Il manque l'API key de « Mon service » : colle-la dans Réglages, « {page} », puis relance.")
    };
    assert_eq!(
        told("401 Unauthorized", "", &[], true).await,
        missing("Providers")
    );
    assert_eq!(
        told("403 Forbidden", "", &[("api-key", "{key}")], false).await,
        missing("Models")
    );
    assert!(told("401 Unauthorized", "fausse", &[], true)
        .await
        .starts_with("L'API key de « Mon service » est refusée"));
    // Its key sits in a header of its own.
    assert!(
        told("401 Unauthorized", "", &[("x-api-key", "secret")], true)
            .await
            .contains("est refusée")
    );
    // Neither is about the key.
    assert_eq!(
        told("403 Forbidden", "bonne", &[], true).await,
        "le serveur a répondu 403 : non"
    );
    assert_eq!(
        told("402 Payment Required", "", &[], true).await,
        "le serveur a répondu 402 : non"
    );
}

#[tokio::test]
async fn the_last_request_is_sent_again_as_it_was_for_one_token() {
    let done = r#"{"content":[],"usage":{"input_tokens":4,"cache_read_input_tokens":96,"output_tokens":1}}"#;
    let (url, server) = serve(vec![("200 OK", done)]).await;
    let profile = crate::config::ApiProfile {
        base_url: url,
        model: "claude-x".into(),
        messages_api: true,
        ..Default::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let client =
        ChatClient::for_profile(&profile, reqwest::Client::new(), dir.path(), "s").unwrap();
    let params = ChatParams {
        temperature: 0.3,
        top_p: 0.9,
        max_tokens: 4000,
        reasoning_effort: "high".into(),
        grammar: None,
    };
    let messages = [
        json!({"role": "system", "content": "règles"}),
        json!({"role": "user", "content": "Bonjour"}),
    ];
    assert!(client.asked_at().is_none());
    client.keep_asked(&messages, &[], &params);
    assert!(client.asked_at().is_some());
    let usage = client.read_again().await.unwrap();
    assert_eq!((usage.prompt_tokens, usage.cached_tokens), (100, 96));
    let mut expected = client.chat_body(&messages, &[], &params);
    expected["max_tokens"] = json!(1);
    expected["stream"] = json!(false);
    assert_eq!(server.await.unwrap(), [expected]);
}

/// The test of a connection: a refused key fails, a model that only thought passes,
/// and an error said to be a success does not.
#[tokio::test]
async fn a_ping_tells_a_good_key_from_a_bad_one() {
    let thought = r#"{"choices":[{"message":{"content":""},"finish_reason":"length"}],"usage":{"prompt_tokens":5,"completion_tokens":16,"total_tokens":21}}"#;
    let (url, _server) = serve(vec![
        ("401 Unauthorized", r#"{"error":"invalid api key"}"#),
        ("200 OK", thought),
        ("200 OK", r#"{"error":{"message":"no credit"}}"#),
    ])
    .await;
    let client = ChatClient::from_url(url, reqwest::Client::new());
    assert!(client.ping().await.is_err());
    assert!(client.ping().await.is_ok());
    assert!(client.ping().await.is_err());
}

#[test]
fn a_used_up_plan_is_told_from_a_busy_service() {
    let refused = |status, body: &str, retry_after| LlmError::Api {
        status,
        body: body.into(),
        retry_after,
    };
    let weekly = refused(
        429,
        r#"{"message":"You've reached your weekly usage limit for your plan. Your limit resets at 2999-01-05T22:07:13.075Z.","code":"RATE_LIMITED"}"#,
        None,
    );
    assert!(weekly.is_used_up());
    assert_eq!(weekly.retries(), 0);
    let date: jiff::Timestamp = "2999-01-05T22:07:13Z".parse().unwrap();
    assert_eq!(weekly.back_at(), Some(date.as_second()));

    let unpaid = refused(402, "Your balance is empty", None);
    assert!(unpaid.is_used_up() && unpaid.back_at().is_none());
    assert!(refused(429, "", Some(3600)).is_used_up());

    for busy in [
        refused(429, "Too many requests", None),
        refused(429, "usage limit per minute", Some(20)),
        refused(503, "usage limit", None),
    ] {
        assert!(!busy.is_used_up(), "{busy}");
        assert_eq!(busy.retries(), 5);
    }
}
