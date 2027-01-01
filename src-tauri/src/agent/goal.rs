//! Pursuit of the goal set with `/goal`: the agent goes back to work until it
//! says itself that the goal is reached or cannot be. No other model judges it.

use crate::events::AgentEvent;
use crate::sessions::Session;

use super::AgentHost;

/// Times in a row the agent may end without acting before it is left alone.
const IDLE: u32 = 3;
/// A goal takes more work than a message: the step limit is raised by this much.
pub(super) const STEPS: u32 = 10;

const REACHED: &str = "objectif atteint";
const BLOCKED: &str = "objectif bloqué";

#[derive(Debug, PartialEq)]
enum Verdict {
    Reached,
    Blocked(String),
    GoOn,
}

/// What the last line of the answer says of the goal.
fn verdict(answer: &str) -> Verdict {
    let last = answer
        .lines()
        .rev()
        .map(|line| line.trim_matches(|c: char| !c.is_alphanumeric()))
        .find(|line| !line.is_empty());
    let last = last.unwrap_or_default();
    let low = last.to_lowercase();
    if low == REACHED {
        Verdict::Reached
    } else if low.starts_with(BLOCKED) {
        let why = last.split_once(':').map_or("", |(_, why)| why.trim());
        Verdict::Blocked(why.into())
    } else {
        Verdict::GoOn
    }
}

pub(super) fn current(session: &Session) -> Option<&str> {
    session
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|goal| !goal.is_empty())
}

/// The rule given with the goal, at every step.
pub(super) fn rule(goal: &str) -> String {
    format!(
        "# Objectif de la conversation\n{goal}\n\nTravaille jusqu'à ce qu'il soit atteint, sans t'arrêter pour demander s'il faut continuer. Vérifie-le par toi-même (tests, relecture, commande) avant de conclure. Termine alors ta réponse par une dernière ligne, seule : « Objectif atteint ». Si seul l'utilisateur peut débloquer la suite, termine par « Objectif bloqué : <raison> ». Sans l'une de ces lignes, tu es remis au travail."
    )
}

pub(super) enum Next {
    /// No goal, or one that is over: the run ends.
    End { reached: bool },
    /// What to tell the agent, back to work.
    Again(String),
}

#[derive(Default)]
pub(super) struct Pursuit {
    idle: u32,
    /// Tool results in the conversation at the last look.
    acted: usize,
}

impl Pursuit {
    pub(super) fn new(session: &Session) -> Self {
        Self {
            idle: 0,
            acted: acted(session),
        }
    }

    /// Called when the agent is about to end. Reads the goal of the host first:
    /// the user may have cleared or changed it meanwhile.
    pub(super) async fn next(&mut self, host: &dyn AgentHost, session: &mut Session) -> Next {
        session.goal = host.goal(session).await;
        let Some(goal) = current(session).map(str::to_string) else {
            return Next::End { reached: false };
        };
        let answer = session
            .messages
            .iter()
            .rev()
            .find(|message| message.role == "assistant")
            .and_then(|message| message.content.as_deref());
        let told = match verdict(answer.unwrap_or_default()) {
            Verdict::Reached => return Next::End { reached: true },
            Verdict::Blocked(why) => Some(format!(
                "L'agent est bloqué sur l'objectif{}. Réponds-lui pour qu'il reprenne.",
                if why.is_empty() {
                    String::new()
                } else {
                    format!(" : {why}")
                }
            )),
            Verdict::GoOn => {
                let acted = acted(session);
                self.idle = if acted > self.acted { 1 } else { self.idle + 1 };
                self.acted = acted;
                (self.idle > IDLE).then(|| "L'agent n'avance plus vers l'objectif : il a répondu plusieurs fois sans agir. L'objectif reste fixé, écris-lui pour qu'il reprenne.".into())
            }
        };
        if let Some(message) = told {
            host.emit(AgentEvent::Warning {
                session_id: session.id.clone(),
                message,
            });
            return Next::End { reached: false };
        }
        Next::Again(format!(
            "(Agion) L'objectif n'est pas déclaré atteint : {goal}\n\nContinue. S'il est atteint et vérifié, termine par la ligne « Objectif atteint ». Si tu ne peux rien faire de plus sans l'utilisateur, termine par « Objectif bloqué : <raison> »."
        ))
    }
}

fn acted(session: &Session) -> usize {
    session
        .messages
        .iter()
        .filter(|message| message.role == "tool")
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_line_ends_the_goal() {
        assert_eq!(
            verdict("Tests verts.\n\n**Objectif atteint.**\n"),
            Verdict::Reached
        );
        assert_eq!(
            verdict("« Objectif bloqué : il me faut la clé »"),
            Verdict::Blocked("il me faut la clé".into())
        );
        for text in [
            "",
            "Objectif atteint\nJe continue",
            "Objectif atteint à moitié",
            "L'objectif n'est pas atteint",
        ] {
            assert_eq!(verdict(text), Verdict::GoOn, "{text}");
        }
    }
}
