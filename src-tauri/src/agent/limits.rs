//! The limits of the settings, looked at before each request to the model: an
//! amount that warns the user, another that ends the work.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use crate::config::{Config, ModelProvider, SpendLimit};
use crate::sessions::{Session, Usage};
use crate::usage::{self, Spent};

use super::{goal, AgentHost};

/// Alerts already told since the app started: one is told once, not at each step.
static TOLD: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

pub(super) struct Watch<'a> {
    host: &'a dyn AgentHost,
    cfg: &'a Config,
    data_dir: &'a Path,
    /// Conversation the calls are counted under, the one of its parent for a sub-agent.
    session: String,
    sub_agent: bool,
    /// What the conversation had used when the run started.
    start: Spent,
    since: Instant,
    id: uuid::Uuid,
}

/// A limit that is passed.
pub(super) struct Over {
    what: String,
}

impl Over {
    /// The run was already under way: it answers, then ends.
    pub(super) fn ending(&self) -> String {
        format!(
            "Limite atteinte : {}. L'agent conclut avec ce qu'il a.",
            self.what
        )
    }

    pub(super) fn stopped(&self) -> String {
        format!("Limite atteinte : {}. Le travail fait est conservé. Relève-la dans Réglages > Réponses et limites pour continuer.", self.what)
    }

    /// Nothing was started.
    pub(super) fn refusal(&self) -> String {
        format!(
            "Limite atteinte : {}. Relève-la dans Réglages > Réponses et limites pour continuer.",
            self.what
        )
    }
}

impl<'a> Watch<'a> {
    pub(super) fn new(
        host: &'a dyn AgentHost,
        cfg: &'a Config,
        data_dir: &'a Path,
        session: &Session,
        id: &str,
        sub_agent: bool,
    ) -> Self {
        let mut watch = Self {
            host,
            cfg,
            data_dir,
            session: id.into(),
            sub_agent,
            start: Spent::default(),
            since: Instant::now(),
            id: uuid::Uuid::new_v4(),
        };
        if !cfg.limits.is_empty() {
            watch.start = watch.conversation(session, 0);
        }
        watch
    }

    /// `extra`: tokens used but not counted yet. Claude Code's calls are not
    /// filed under their conversation, which keeps their count itself.
    fn conversation(&self, session: &Session, extra: u64) -> Spent {
        let mut spent = usage::spent_by_session(self.data_dir, &self.session);
        if !self.sub_agent {
            spent.tokens = spent.tokens.max(session.usage.total_tokens + extra);
        }
        spent
    }

    fn spent(
        &self,
        limit: &SpendLimit,
        session: &Session,
        own: Usage,
        extra: u64,
    ) -> Option<(String, Spent)> {
        let run = || self.id.to_string();
        let since_start = || self.conversation(session, extra).since(&self.start);
        match limit.scope.as_str() {
            "conversation" => Some((self.session.clone(), self.conversation(session, extra))),
            "day" => {
                let mut spent = usage::spent_today(self.data_dir);
                spent.tokens += extra;
                Some((jiff::Zoned::now().date().to_string(), spent))
            }
            "subagent" if self.sub_agent => {
                let api = self
                    .cfg
                    .model
                    .active()
                    .filter(|_| self.cfg.model.provider == ModelProvider::Api);
                let (profile, model) =
                    api.map_or(("local", ""), |profile| (&profile.id, &profile.model));
                Some((
                    run(),
                    usage::spent_by_run(self.data_dir, profile, model, own),
                ))
            }
            "goal" if !self.sub_agent && goal::current(session).is_some() => {
                Some((run(), since_start()))
            }
            "task" if !self.sub_agent && self.host.unattended() => Some((run(), since_start())),
            _ => None,
        }
    }

    /// Tells the alerts that are passed, and answers the first limit that is.
    /// `own`: what this run used, for a sub-agent.
    pub(super) fn check(&self, session: &Session, own: Usage) -> Option<Over> {
        self.check_with(session, own, 0)
    }

    pub(super) fn check_with(&self, session: &Session, own: Usage, extra: u64) -> Option<Over> {
        let mut over = None;
        for limit in &self.cfg.limits {
            let Some((key, spent)) = self.spent(limit, session, own, extra) else {
                continue;
            };
            let Some((used, unit)) = self.used(limit, &spent) else {
                continue;
            };
            let what = |bound: f64| {
                format!(
                    "{} a utilisé {} {unit} sur {} {unit}",
                    name(&limit.scope),
                    number(used),
                    number(bound)
                )
            };
            if limit.stop > 0.0 && used >= limit.stop {
                over = over.or(Some(Over {
                    what: what(limit.stop),
                }));
            } else if limit.alert > 0.0 && used >= limit.alert {
                let key = format!("{} {key} {} {}", limit.scope, limit.unit, limit.alert);
                if TOLD.lock().unwrap_or_else(|e| e.into_inner()).insert(key) {
                    self.host
                        .alert(&self.session, format!("Alerte : {}.", what(limit.alert)));
                }
            }
        }
        over
    }

    /// The amount a limit compares, and its unit. Of several currencies, the
    /// one that is furthest along.
    fn used(&self, limit: &SpendLimit, spent: &Spent) -> Option<(f64, String)> {
        match limit.unit.as_str() {
            "tokens" => Some((spent.tokens as f64, "tokens".into())),
            "minutes" => Some((self.since.elapsed().as_secs_f64() / 60.0, "minutes".into())),
            _ => {
                let most = spent.amounts.iter().max_by(|a, b| a.1.total_cmp(b.1))?;
                Some((*most.1, most.0.clone()))
            }
        }
    }
}

/// Whether a limit of the settings stops this conversation. The alerts are left
/// for its next run, which tells them.
pub(crate) fn is_passed(cfg: &Config, data_dir: &Path, session: &Session) -> bool {
    let mut cfg = cfg.clone();
    for limit in &mut cfg.limits {
        limit.alert = 0.0;
    }
    Watch::new(&super::Nobody, &cfg, data_dir, session, &session.id, false)
        .check(session, Usage::default())
        .is_some()
}

fn name(scope: &str) -> &'static str {
    match scope {
        "conversation" => "cette conversation",
        "day" => "la journée",
        "subagent" => "un subagent",
        "goal" => "le travail sur l'objectif",
        _ => "la tâche planifiée",
    }
}

/// 1234567 as « 1 234 567 », 1.5 as « 1,50 ».
fn number(value: f64) -> String {
    if value < 1000.0 && value.fract() != 0.0 {
        return format!("{value:.2}").replace('.', ",");
    }
    let digits = format!("{value:.0}");
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_read_as_in_french() {
        assert_eq!(
            [number(1.5), number(3.0), number(950.0), number(1_234_567.0)],
            ["1,50", "3", "950", "1\u{202f}234\u{202f}567"]
        );
    }
}
