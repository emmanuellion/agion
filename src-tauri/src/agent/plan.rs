//! The plan the model keeps for the user, read back from the conversation:
//! the items of the last successful `update_plan` call. The interface shows
//! the same thing; here it serves to remind the model to keep it up to date.

use serde_json::Value;

use crate::sessions::{Message, Session};

/// Steps taken without an update before the model is reminded of its plan.
/// A plan written and never touched again is worse than no plan: the user
/// sees the first step turning forever.
pub const REMIND_AFTER: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub text: String,
    pub status: String,
}

/// The last plan written in the conversation, and the steps taken since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// Assistant turns since the call that wrote it.
    pub age: usize,
}

impl Plan {
    pub fn done(&self) -> usize {
        self.steps
            .iter()
            .filter(|step| step.status == "done")
            .count()
    }

    pub fn active(&self) -> Option<&Step> {
        self.steps.iter().find(|step| step.status == "in_progress")
    }

    /// Nothing left to do: the plan is over.
    pub fn finished(&self) -> bool {
        self.steps.is_empty() || self.done() == self.steps.len()
    }
}

/// Reads the plan from the messages: the last `update_plan` result that succeeded.
pub fn current(messages: &[Message]) -> Option<Plan> {
    let index = messages.iter().rposition(|message| {
        message.meta.as_ref().is_some_and(|meta| {
            meta.get("tool").and_then(Value::as_str) == Some("update_plan")
                && !meta
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
        })
    })?;
    let parsed: Value = serde_json::from_str(messages[index].content.as_deref()?).ok()?;
    let items = parsed.get("result")?.get("items")?.as_array()?;
    let steps: Vec<Step> = items
        .iter()
        .filter_map(|item| {
            Some(Step {
                text: item.get("text")?.as_str()?.to_string(),
                status: item.get("status")?.as_str()?.to_string(),
            })
        })
        .collect();
    if steps.is_empty() {
        return None;
    }
    let age = messages[index + 1..]
        .iter()
        .filter(|message| message.role == "assistant")
        .count();
    Some(Plan { steps, age })
}

/// The plan in one line, for the context note sent with the user's message.
pub fn summary(plan: &Plan) -> String {
    let done = plan.done();
    let total = plan.steps.len();
    match plan.active() {
        Some(step) => format!("{done} sur {total} fait, en cours : « {} »", step.text),
        None => format!("{done} sur {total} fait"),
    }
}

/// The whole plan, a step per line with where it stands.
pub fn lines(plan: &Plan) -> String {
    let mut text = String::new();
    for (index, step) in plan.steps.iter().enumerate() {
        let mark = match step.status.as_str() {
            "done" => "fait",
            "in_progress" => "en cours",
            _ => "à faire",
        };
        text.push_str(&format!("{}. [{}] {}\n", index + 1, mark, step.text));
    }
    text
}

/// The note added to a request when the plan has not moved for a while.
pub fn reminder(plan: &Plan) -> String {
    let mut text = String::from(
        "(Agion) Ton plan pour l'utilisateur n'a pas été mis à jour depuis plusieurs étapes. \
         Ce qu'il affiche encore :\n",
    );
    text.push_str(&lines(plan));
    text.push_str(
        "Appelle update_plan avec toute la liste dès qu'une étape est terminée ou commencée : \
         une étape done, la suivante in_progress. Si le plan ne correspond plus au travail, \
         remplace-le par le bon.",
    );
    text
}

/// The note to add before the next request, when the plan is stale.
pub fn nudge(messages: &[Message]) -> Option<String> {
    let plan = current(messages)?;
    if plan.finished() || plan.age < REMIND_AFTER {
        return None;
    }
    Some(reminder(&plan))
}

/// The plan still under way, for the context note of a new user message.
pub fn pending(session: &Session) -> Option<String> {
    let plan = current(&session.messages)?;
    if plan.finished() {
        return None;
    }
    Some(format!(
        "{} — tiens-le à jour avec update_plan à chaque étape terminée",
        summary(&plan)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plan_message(items: Value, is_error: bool) -> Message {
        Message::tool(
            "c1".into(),
            "update_plan".into(),
            json!({"ok": true, "result": {"items": items}}).to_string(),
        )
        .with_meta(json!({"tool": "update_plan", "is_error": is_error}))
    }

    fn assistant() -> Message {
        Message::assistant(Some("ok".into()), None, Vec::new())
    }

    fn items() -> Value {
        json!([
            {"text": "Lire", "status": "done"},
            {"text": "Écrire", "status": "in_progress"},
            {"text": "Tester", "status": "pending"}
        ])
    }

    #[test]
    fn the_last_successful_plan_is_read_with_its_age() {
        let mut messages = vec![plan_message(items(), false)];
        assert_eq!(current(&messages).unwrap().age, 0);
        messages.push(assistant());
        messages.push(assistant());
        let plan = current(&messages).unwrap();
        assert_eq!((plan.done(), plan.steps.len(), plan.age), (1, 3, 2));
        assert_eq!(plan.active().unwrap().text, "Écrire");
        assert!(!plan.finished());
        assert_eq!(summary(&plan), "1 sur 3 fait, en cours : « Écrire »");
    }

    #[test]
    fn a_failed_call_does_not_replace_the_plan() {
        let messages = vec![plan_message(items(), false), plan_message(json!([]), true)];
        assert_eq!(current(&messages).unwrap().steps.len(), 3);
    }

    #[test]
    fn a_stale_plan_is_reminded_and_a_fresh_one_is_not() {
        let mut messages = vec![plan_message(items(), false)];
        for _ in 0..REMIND_AFTER - 1 {
            messages.push(assistant());
        }
        assert!(nudge(&messages).is_none());
        messages.push(assistant());
        let note = nudge(&messages).unwrap();
        assert!(
            note.contains("2. [en cours] Écrire") && note.contains("update_plan"),
            "{note}"
        );
    }

    #[test]
    fn a_finished_plan_is_never_reminded() {
        let done = json!([{"text": "Lire", "status": "done"}]);
        let mut messages = vec![plan_message(done, false)];
        for _ in 0..10 {
            messages.push(assistant());
        }
        assert!(nudge(&messages).is_none());
        let session = Session::new(None);
        assert!(pending(&session).is_none());
    }

    #[test]
    fn a_pending_plan_is_summarised_for_the_context() {
        let mut session = Session::new(None);
        session.messages.push(plan_message(items(), false));
        let text = pending(&session).unwrap();
        assert!(
            text.contains("1 sur 3 fait") && text.contains("Écrire"),
            "{text}"
        );
    }
}
