//! Questions asked to the user in the middle of a run.

use super::*;

impl<'a> Run<'a> {
    /// `ask_user`: shows a question with its answers to click, or a free one.
    pub(super) async fn question(&self, session_id: &str, args: &Value) -> Result<Value, String> {
        let question = crate::tools::str_arg(args, "question")?;
        let choices: Vec<Choice> = args["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| {
                option
                    .as_str()
                    .map(str::trim)
                    .filter(|option| !option.is_empty())
            })
            .map(|option| Choice {
                value: option.to_string(),
                label: option.to_string(),
            })
            .collect();
        if question.trim().is_empty() || !(2..=6).contains(&choices.len()) {
            return Err("ask_user demande une question et 2 à 6 options".into());
        }
        let answer = self
            .ask(
                ApprovalRequest {
                    session_id: session_id.to_string(),
                    call_id: uuid::Uuid::new_v4().to_string(),
                    name: ASK_USER.to_string(),
                    args: json!({"content": question}),
                    risk: Risk::Read,
                    summary: "Question d'Agion".to_string(),
                    reason: "Agion a besoin de ta réponse pour continuer.".to_string(),
                    always: None,
                },
                choices,
            )
            .await
            .filter(|answer| !answer.trim().is_empty());
        Ok(match answer {
            Some(answer) => json!({"answer": answer}),
            None => json!({
                "answer": null,
                "note": "L'utilisateur n'a pas répondu. Ne repose pas la question : fais le travail avec l'option la plus prudente et dis laquelle. Si toutes sont irréversibles, arrête-toi là."
            }),
        })
    }

    pub(super) async fn ask_user(
        &self,
        session: &Session,
        call: &ToolCall,
        args: &Value,
        assessment: &crate::tools::Assessment,
        always: Option<AllowRule>,
    ) -> bool {
        self.ask(
            ApprovalRequest {
                session_id: session.id.clone(),
                // Unique across sessions: the host keys pending approvals on it.
                call_id: uuid::Uuid::new_v4().to_string(),
                name: call.function.name.clone(),
                args: args.clone(),
                risk: assessment.risk,
                summary: assessment.summary.clone(),
                reason: assessment
                    .why
                    .clone()
                    .unwrap_or_else(|| "Chaque action attend ton accord dans ce mode.".into()),
                always,
            },
            Vec::new(),
        )
        .await
        .is_some()
    }

    /// Asks the user a question an MCP server sends during a call, in the
    /// approval dialog. A sub-agent has nobody to ask.
    pub(super) async fn ask_mcp(
        &self,
        session_id: &str,
        name: &str,
        assessment: &crate::tools::Assessment,
        question: String,
        choices: Vec<Choice>,
    ) -> Option<String> {
        if self.mode == Mode::SubAgent {
            return None;
        }
        self.ask(
            ApprovalRequest {
                session_id: session_id.to_string(),
                call_id: uuid::Uuid::new_v4().to_string(),
                name: name.to_string(),
                // The dialog shows a "content" argument as text.
                args: json!({ "content": question }),
                risk: assessment.risk,
                summary: assessment.summary.clone(),
                reason: format!("Le serveur de le tool {name} demande ton accord."),
                always: None,
            },
            choices,
        )
        .await
    }

    pub(super) async fn ask(
        &self,
        request: ApprovalRequest,
        choices: Vec<Choice>,
    ) -> Option<String> {
        ask(self.host, request, choices).await
    }
}

/// Shows `request` to the user and waits for the answer: the value picked
/// among `choices`, empty for a plain approval, None for a refusal.
pub(super) async fn ask(
    host: &dyn AgentHost,
    request: ApprovalRequest,
    choices: Vec<Choice>,
) -> Option<String> {
    host.emit(AgentEvent::ApprovalRequest {
        session_id: request.session_id.clone(),
        call_id: request.call_id.clone(),
        name: request.name.clone(),
        args: request.args.clone(),
        risk: request.risk,
        summary: request.summary.clone(),
        reason: request.reason.clone(),
        choices: choices.clone(),
        always: request.always.clone(),
        patience_ms: host.patience().map(|patience| patience.as_millis() as u64),
    });
    let (session_id, call_id) = (request.session_id.clone(), request.call_id.clone());
    // Only here may the user write an answer of their own.
    let free = request.name == ASK_USER;
    let answer = if choices.is_empty() {
        host.approve(request).await.then(String::new)
    } else {
        // Seule une valeur proposée par le serveur compte, pour lui comme pour le journal.
        host.choose(request, &choices)
            .await
            .filter(|value| free || choices.iter().any(|choice| choice.value == *value))
    };
    host.emit(AgentEvent::ApprovalResolved {
        session_id,
        call_id,
        allowed: answer.is_some(),
        choice: answer.clone().filter(|value| !value.is_empty()),
    });
    answer
}
