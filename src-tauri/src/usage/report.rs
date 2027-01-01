//! What was consumed day by day, by project and by model, for the page « Usage ».

use super::*;

/// Days whose calls are kept by conversation: the longest period of the page.
pub(super) const KEPT_DAYS: i64 = 90;

/// Day, conversation, connection, model.
pub(super) type Journal = BTreeMap<String, BTreeMap<String, Used>>;
type Used = BTreeMap<String, BTreeMap<String, Counters>>;

/// What keeping conversations in the cache took and gave in a day: see `warm.rs`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Warm {
    /// Readings during the pauses, and the tokens they read.
    pub pings: u64,
    pub read: u64,
    /// Messages sent after the cache would have been lost, and the tokens it still held.
    pub resumed: u64,
    pub saved: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub day: String,
    pub profile: String,
    pub model: String,
    /// Empty for a free talk. None when its conversation is not known.
    pub project: Option<String>,
    #[serde(flatten)]
    pub used: Counters,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Priced {
    pub profile: String,
    pub model: String,
    pub price: Price,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WarmDay {
    pub day: String,
    #[serde(flatten)]
    pub warm: Warm,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// The day it is, in local time.
    pub today: String,
    pub lines: Vec<Line>,
    pub prices: Vec<Priced>,
    pub warm: Vec<WarmDay>,
}

fn first_kept(today: jiff::civil::Date) -> String {
    today
        .checked_sub(jiff::Span::new().days(KEPT_DAYS - 1))
        .unwrap_or(today)
        .to_string()
}

impl Ledger {
    /// Counts a call in its day, and lets go of the days no period shows any more.
    pub(super) fn note(
        &mut self,
        day: jiff::civil::Date,
        session: &str,
        profile: &str,
        model: &str,
        call: Counters,
    ) {
        let first = first_kept(day);
        if self.journal.keys().next().is_some_and(|day| *day < first) {
            self.journal = self.journal.split_off(&first);
            self.warm = self.warm.split_off(&first);
            let journal = &self.journal;
            self.gone
                .retain(|id, _| journal.values().any(|sessions| sessions.contains_key(id)));
        }
        self.journal
            .entry(day.to_string())
            .or_default()
            .entry(session.to_string())
            .or_default()
            .entry(profile.to_string())
            .or_default()
            .entry(model.to_string())
            .or_default()
            .add(call);
    }
}

/// A conversation was read again to stay in the cache.
pub fn note_ping(data_dir: &Path, read: u64) {
    note_warm(data_dir, |warm| {
        warm.pings += 1;
        warm.read += read;
    });
}

/// A message found in the cache what it would have lost without that.
pub fn note_resumed(data_dir: &Path, saved: u64) {
    note_warm(data_dir, |warm| {
        warm.resumed += 1;
        warm.saved += saved;
    });
}

fn note_warm(data_dir: &Path, edit: impl FnOnce(&mut Warm)) {
    let day = today().to_string();
    let _ = change(data_dir, |ledger| edit(ledger.warm.entry(day).or_default()));
}

/// The last `KEPT_DAYS` days. `project_of` names the project of a conversation.
pub fn report(data_dir: &Path, project_of: impl Fn(&str) -> Option<String>) -> Report {
    let ledger = {
        let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        load(data_dir)
    };
    build(&ledger, today(), project_of)
}

pub(super) fn build(
    ledger: &Ledger,
    today: jiff::civil::Date,
    project_of: impl Fn(&str) -> Option<String>,
) -> Report {
    let first = first_kept(today);
    // Day, connection, model, project.
    let mut lines: BTreeMap<(&str, &str, &str, Option<String>), Counters> = BTreeMap::new();
    let mut followed: BTreeMap<(&str, &str, &str), Counters> = BTreeMap::new();
    for (day, sessions) in ledger.journal.range(first.clone()..) {
        for (session, used) in sessions {
            let project = project_of(session).or_else(|| ledger.gone.get(session).cloned());
            for (profile, models) in used {
                for (model, counters) in models {
                    let call = (day.as_str(), profile.as_str(), model.as_str());
                    followed.entry(call).or_default().add(*counters);
                    lines
                        .entry((call.0, call.1, call.2, project.clone()))
                        .or_default()
                        .add(*counters);
                }
            }
        }
    }
    // The totals of the connections are the whole: what no conversation tells is the rest.
    for (profile, known) in &ledger.profiles {
        for (day, models) in known.days.range(first.clone()..) {
            for (model, counters) in models {
                let call = (day.as_str(), profile.as_str(), model.as_str());
                let rest = counters.since(followed.get(&call).copied().unwrap_or_default());
                if rest != Counters::default() {
                    lines
                        .entry((call.0, call.1, call.2, None))
                        .or_default()
                        .add(rest);
                }
            }
        }
    }
    Report {
        today: today.to_string(),
        lines: lines
            .into_iter()
            .map(|((day, profile, model, project), used)| Line {
                day: day.into(),
                profile: profile.into(),
                model: model.into(),
                project,
                used,
            })
            .collect(),
        prices: ledger
            .profiles
            .iter()
            .flat_map(|(profile, known)| {
                known.prices.iter().map(move |(model, price)| Priced {
                    profile: profile.clone(),
                    model: model.clone(),
                    price: *price,
                    currency: known.currency.clone().unwrap_or_else(|| "USD".into()),
                })
            })
            .collect(),
        warm: ledger
            .warm
            .range(first..)
            .map(|(day, warm)| WarmDay {
                day: day.clone(),
                warm: *warm,
            })
            .collect(),
    }
}
