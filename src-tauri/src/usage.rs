//! What each API connection consumed, and the credit the user knows it has.
//!
//! Kept in `usage.json`, apart from the conversations: deleting one does not
//! erase what it cost.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::sessions::Usage;

pub mod quota;
mod report;
pub use report::{note_ping, note_resumed, report, Report};

/// Days counted as "the last 30 days", today included.
const MONTH_DAYS: i64 = 30;

/// Tokens of the calls made with one model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counters {
    pub requests: u64,
    /// Prompt tokens the service processed.
    pub input: u64,
    /// Prompt tokens it read from its cache, usually billed less.
    pub cached: u64,
    pub output: u64,
}

impl Counters {
    /// One call.
    fn of(usage: Usage) -> Self {
        Counters {
            requests: 1,
            input: usage.prompt_tokens.saturating_sub(usage.cached_tokens),
            cached: usage.cached_tokens.min(usage.prompt_tokens),
            output: usage.completion_tokens,
        }
    }

    fn add(&mut self, other: Counters) {
        self.requests += other.requests;
        self.input += other.input;
        self.cached += other.cached;
        self.output += other.output;
    }

    /// What was added since `earlier`.
    fn since(self, earlier: Counters) -> Counters {
        Counters {
            requests: self.requests.saturating_sub(earlier.requests),
            input: self.input.saturating_sub(earlier.input),
            cached: self.cached.saturating_sub(earlier.cached),
            output: self.output.saturating_sub(earlier.output),
        }
    }
}

/// Price of one model per million tokens, in the currency of the credit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Price {
    pub input: f64,
    /// None: cached tokens cost the same as the others.
    pub cached: Option<f64>,
    pub output: f64,
}

/// A balance the user read at the service, and the totals at that moment:
/// what was consumed since then comes off it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    pub amount: f64,
    pub currency: String,
    /// Milliseconds since the epoch.
    pub at: i64,
    /// Total of each model when the amount was entered.
    #[serde(default)]
    pub totals: BTreeMap<String, Counters>,
    /// What the service itself said was spent at that moment, when it tells.
    #[serde(default)]
    pub spent: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Profile {
    /// Day in local time ("2026-12-07"), then model.
    days: BTreeMap<String, BTreeMap<String, Counters>>,
    reference: Option<Reference>,
    prices: BTreeMap<String, Price>,
    /// Currency the prices are in: the one of the credit.
    currency: Option<String>,
    /// The user is warned when the credit goes under this; None uses the default.
    alert_below: Option<f64>,
    /// How full its windows of usage are, as the service last told.
    windows: quota::Windows,
}

impl Profile {
    fn totals(&self) -> BTreeMap<String, Counters> {
        let mut totals: BTreeMap<String, Counters> = BTreeMap::new();
        for models in self.days.values() {
            for (model, counters) in models {
                totals.entry(model.clone()).or_default().add(*counters);
            }
        }
        totals
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Ledger {
    profiles: BTreeMap<String, Profile>,
    /// What each conversation consumed: conversation, then connection, then model.
    sessions: BTreeMap<String, BTreeMap<String, BTreeMap<String, Counters>>>,
    /// The same by day, for the last ones: see `report`.
    journal: report::Journal,
    /// Project of the deleted conversations the journal still counts.
    gone: BTreeMap<String, String>,
    warm: BTreeMap<String, report::Warm>,
}

/// A sum of money in one currency.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Amount {
    pub currency: String,
    pub amount: f64,
}

/// Tokens a conversation used with one model.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelTokens {
    pub model: String,
    #[serde(flatten)]
    pub tokens: Counters,
}

/// What a conversation cost, at the prices known today.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SessionCost {
    /// Every model it used online, sub-agents and summaries included.
    pub models: Vec<ModelTokens>,
    /// One sum per currency: connections may be billed in different ones.
    pub amounts: Vec<Amount>,
    /// Models it used that have no price: left out of the sums.
    pub unpriced: Vec<String>,
    /// False when no call of this conversation was counted.
    pub counted: bool,
}

fn cost(counters: Counters, price: Price) -> f64 {
    (counters.input as f64 * price.input
        + counters.cached as f64 * price.cached.unwrap_or(price.input)
        + counters.output as f64 * price.output)
        / 1_000_000.0
}

fn currency_code(text: &str) -> Option<String> {
    let code = text.trim().to_ascii_uppercase();
    (!code.is_empty() && code.len() <= 8).then_some(code)
}

/// One model of a connection, over the periods the settings show.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ModelUsage {
    pub model: String,
    pub today: Counters,
    pub month: Counters,
    pub total: Counters,
    /// Since the balance was entered; None without one.
    pub since_reference: Option<Counters>,
    pub price: Option<Price>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Summary {
    pub models: Vec<ModelUsage>,
    pub reference: Option<Reference>,
    pub alert_below: Option<f64>,
    pub windows: quota::Windows,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("usage.json")
}

/// One writer at a time: two calls ending together must both be counted.
static LOCK: Mutex<()> = Mutex::new(());

fn load(data_dir: &Path) -> Ledger {
    let path = file(data_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return Ledger::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        // Unreadable: keep it aside rather than write a fresh file over it.
        let _ = std::fs::rename(&path, data_dir.join("usage.corrupt.json"));
        Ledger::default()
    })
}

fn save(data_dir: &Path, ledger: &Ledger) -> Result<(), String> {
    let path = file(data_dir);
    let partial = data_dir.join("usage.json.tmp");
    let bytes = serde_json::to_vec_pretty(ledger).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(data_dir)
        .and_then(|_| std::fs::write(&partial, bytes))
        .and_then(|_| std::fs::rename(&partial, &path))
        .map_err(|e| format!("enregistrement de la consommation impossible : {e}"))
}

fn change<T>(data_dir: &Path, edit: impl FnOnce(&mut Ledger) -> T) -> Result<T, String> {
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut ledger = load(data_dir);
    let out = edit(&mut ledger);
    save(data_dir, &ledger)?;
    Ok(out)
}

fn today() -> jiff::civil::Date {
    jiff::Zoned::now().date()
}

/// Counts one call to the model, for its connection and for the conversation
/// it belongs to. A failure to write never stops the answer.
pub fn record(data_dir: &Path, profile: &str, model: &str, session: Option<&str>, usage: Usage) {
    let _ = record_on(data_dir, profile, model, session, usage, today());
}

/// The same for an agent of the computer, whose conversation keeps its own count.
pub fn record_agent(data_dir: &Path, profile: &str, model: &str, session: &str, usage: Usage) {
    let _ = count_on(
        data_dir,
        profile,
        model,
        None,
        Some(session),
        usage,
        today(),
    );
}

fn record_on(
    data_dir: &Path,
    profile: &str,
    model: &str,
    session: Option<&str>,
    usage: Usage,
    day: jiff::civil::Date,
) -> Result<(), String> {
    count_on(data_dir, profile, model, session, session, usage, day)
}

/// `counted` is the conversation whose cost is followed here, `said` the one it is for.
fn count_on(
    data_dir: &Path,
    profile: &str,
    model: &str,
    counted: Option<&str>,
    said: Option<&str>,
    usage: Usage,
    day: jiff::civil::Date,
) -> Result<(), String> {
    if profile.is_empty() {
        return Ok(());
    }
    let call = Counters::of(usage);
    change(data_dir, |ledger| {
        ledger
            .profiles
            .entry(profile.to_string())
            .or_default()
            .days
            .entry(day.to_string())
            .or_default()
            .entry(model.to_string())
            .or_default()
            .add(call);
        if let Some(session) = said {
            ledger.note(day, session, profile, model, call);
        }
        if let Some(session) = counted {
            ledger
                .sessions
                .entry(session.to_string())
                .or_default()
                .entry(profile.to_string())
                .or_default()
                .entry(model.to_string())
                .or_default()
                .add(call);
        }
    })
}

/// What a conversation cost. Prices are today's: changing one changes the sum.
pub fn session_cost(data_dir: &Path, session: &str) -> SessionCost {
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let ledger = load(data_dir);
    let Some(used) = ledger.sessions.get(session) else {
        return SessionCost::default();
    };
    let mut sums: BTreeMap<String, f64> = BTreeMap::new();
    let mut unpriced = Vec::new();
    let mut tokens: BTreeMap<String, Counters> = BTreeMap::new();
    for (profile, models) in used {
        let known = ledger.profiles.get(profile);
        let currency = known
            .and_then(|profile| profile.currency.clone())
            .unwrap_or_else(|| "USD".to_string());
        for (model, counters) in models {
            tokens.entry(model.clone()).or_default().add(*counters);
            match known.and_then(|profile| profile.prices.get(model)) {
                Some(price) => {
                    *sums.entry(currency.clone()).or_default() += cost(*counters, *price)
                }
                None => unpriced.push(model.clone()),
            }
        }
    }
    unpriced.sort();
    unpriced.dedup();
    SessionCost {
        models: tokens
            .into_iter()
            .map(|(model, tokens)| ModelTokens { model, tokens })
            .collect(),
        amounts: sums
            .into_iter()
            .map(|(currency, amount)| Amount { currency, amount })
            .collect(),
        unpriced,
        counted: true,
    }
}

/// What a limit looks at: tokens read and written, and one sum per currency.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Spent {
    pub tokens: u64,
    pub amounts: BTreeMap<String, f64>,
}

impl Spent {
    fn count(&mut self, profile: Option<&Profile>, model: &str, counters: Counters) {
        self.tokens += counters.input + counters.cached + counters.output;
        if let Some(price) = profile.and_then(|profile| profile.prices.get(model)) {
            let currency = profile
                .and_then(|profile| profile.currency.clone())
                .unwrap_or_else(|| "USD".into());
            *self.amounts.entry(currency).or_default() += cost(counters, *price);
        }
    }

    /// What was added since `earlier`.
    pub fn since(mut self, earlier: &Spent) -> Spent {
        self.tokens = self.tokens.saturating_sub(earlier.tokens);
        for (currency, amount) in &mut self.amounts {
            *amount = (*amount - earlier.amounts.get(currency).copied().unwrap_or(0.0)).max(0.0);
        }
        self
    }
}

pub fn spent_by_session(data_dir: &Path, session: &str) -> Spent {
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let ledger = load(data_dir);
    let mut spent = Spent::default();
    for (profile, models) in ledger.sessions.get(session).into_iter().flatten() {
        for (model, counters) in models {
            spent.count(ledger.profiles.get(profile), model, *counters);
        }
    }
    spent
}

/// Every connection together, the local model included.
pub fn spent_today(data_dir: &Path) -> Spent {
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let (ledger, day) = (load(data_dir), today().to_string());
    let mut spent = Spent::default();
    for profile in ledger.profiles.values() {
        for (model, counters) in profile.days.get(&day).into_iter().flatten() {
            spent.count(Some(profile), model, *counters);
        }
    }
    spent
}

/// The same for one run on one model, counted apart from its conversation.
pub fn spent_by_run(data_dir: &Path, profile: &str, model: &str, usage: Usage) -> Spent {
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut spent = Spent::default();
    spent.count(
        load(data_dir).profiles.get(profile),
        model,
        Counters::of(usage),
    );
    spent
}

/// Drops the count of a deleted conversation. Its calls stay in the totals
/// of their connection, and of `project`.
pub fn forget_session(data_dir: &Path, session: &str, project: Option<String>) {
    let _ = change(data_dir, |ledger| {
        ledger.sessions.remove(session);
        let counted = ledger
            .journal
            .values()
            .any(|sessions| sessions.contains_key(session));
        if let Some(project) = project.filter(|_| counted) {
            ledger.gone.insert(session.to_string(), project);
        }
    });
}

pub fn summary(data_dir: &Path, profile: &str) -> Summary {
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    summarize(load(data_dir).profiles.get(profile), today())
}

fn summarize(profile: Option<&Profile>, today: jiff::civil::Date) -> Summary {
    let Some(profile) = profile else {
        return Summary::default();
    };
    let first_of_month = today
        .checked_sub(jiff::Span::new().days(MONTH_DAYS - 1))
        .unwrap_or(today)
        .to_string();
    let today = today.to_string();
    let mut models: BTreeMap<String, ModelUsage> = BTreeMap::new();
    for (day, counted) in &profile.days {
        for (model, counters) in counted {
            let entry = models.entry(model.clone()).or_default();
            entry.total.add(*counters);
            // ISO dates sort like the days they name.
            if *day >= first_of_month && *day <= today {
                entry.month.add(*counters);
            }
            if *day == today {
                entry.today.add(*counters);
            }
        }
    }
    // A priced model is listed even before its first call.
    for model in profile.prices.keys() {
        models.entry(model.clone()).or_default();
    }
    let models = models
        .into_iter()
        .map(|(model, mut usage)| {
            usage.since_reference = profile.reference.as_ref().map(|reference| {
                usage
                    .total
                    .since(reference.totals.get(&model).copied().unwrap_or_default())
            });
            usage.price = profile.prices.get(&model).copied();
            usage.model = model;
            usage
        })
        .collect();
    Summary {
        models,
        reference: profile.reference.clone(),
        alert_below: profile.alert_below,
        windows: profile.windows.clone(),
    }
}

/// Credit under which the user is warned; None goes back to the default.
pub fn set_alert(data_dir: &Path, profile: &str, amount: Option<f64>) -> Result<Summary, String> {
    if amount.is_some_and(|value| !value.is_finite() || value < 0.0) {
        return Err("seuil invalide : un nombre positif est attendu".into());
    }
    change(data_dir, |ledger| {
        let entry = ledger.profiles.entry(profile.to_string()).or_default();
        entry.alert_below = amount;
        summarize(Some(entry), today())
    })
}

/// Remembers the balance the user reads right now at the service.
pub fn set_reference(
    data_dir: &Path,
    profile: &str,
    amount: f64,
    currency: &str,
    spent: Option<f64>,
) -> Result<Summary, String> {
    if !amount.is_finite() || amount < 0.0 {
        return Err("montant invalide : un nombre positif est attendu".into());
    }
    let currency = currency_code(currency).ok_or("devise invalide")?;
    change(data_dir, |ledger| {
        let entry = ledger.profiles.entry(profile.to_string()).or_default();
        entry.currency = Some(currency.clone());
        entry.reference = Some(Reference {
            amount,
            currency,
            at: crate::sessions::now_ms(),
            totals: entry.totals(),
            spent: spent.filter(|value| value.is_finite()),
        });
        summarize(Some(entry), today())
    })
}

pub fn clear_reference(data_dir: &Path, profile: &str) -> Result<Summary, String> {
    change(data_dir, |ledger| {
        let entry = ledger.profiles.entry(profile.to_string()).or_default();
        entry.reference = None;
        summarize(Some(entry), today())
    })
}

/// Prices the user gave for the models of a connection, in words.
pub fn prices(data_dir: &Path, profile: &str) -> BTreeMap<String, String> {
    let mut ledger = {
        let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        load(data_dir)
    };
    let Some(entry) = ledger.profiles.remove(profile) else {
        return BTreeMap::new();
    };
    let currency = entry.currency.unwrap_or_default();
    let words = |price: Price| {
        format!(
            "{} en entrée et {} en sortie par million de tokens {currency}",
            price.input, price.output
        )
    };
    entry
        .prices
        .into_iter()
        .map(|(model, price)| (model, words(price).trim_end().to_string()))
        .collect()
}

/// Price the user gave for a model of a connection, and its currency.
pub fn price(data_dir: &Path, profile: &str, model: &str) -> Option<(Price, String)> {
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let entry = load(data_dir).profiles.remove(profile)?;
    let price = entry.prices.get(model).copied()?;
    Some((price, entry.currency.unwrap_or_default()))
}

/// Sets the price of a model, or forgets it with None. `currency` is the one
/// the prices are in, when the caller knows it.
pub fn set_price(
    data_dir: &Path,
    profile: &str,
    model: &str,
    price: Option<Price>,
    currency: Option<&str>,
) -> Result<Summary, String> {
    let model = model.trim();
    if model.is_empty() {
        return Err("model manquant".into());
    }
    if let Some(price) = price {
        let amounts = [Some(price.input), price.cached, Some(price.output)];
        if amounts
            .iter()
            .flatten()
            .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err("prix invalide : des nombres positifs sont attendus".into());
        }
    }
    change(data_dir, |ledger| {
        let entry = ledger.profiles.entry(profile.to_string()).or_default();
        if let Some(code) = currency.and_then(currency_code) {
            entry.currency = Some(code);
        }
        match price {
            Some(price) => entry.prices.insert(model.to_string(), price),
            None => entry.prices.remove(model),
        };
        summarize(Some(entry), today())
    })
}

/// What a service says about the account behind a key.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Credit {
    /// Money left; None when the service only tells what was spent.
    pub remaining: Option<f64>,
    pub currency: String,
    /// Spent so far with this key, when the service tells.
    pub spent: Option<f64>,
    /// Name of the service, for the label.
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Service {
    DeepSeek,
    OpenRouter,
}

/// The service behind a base URL, when it has an address that tells the credit.
fn service(base_url: &str) -> Option<Service> {
    let url = url::Url::parse(base_url.trim()).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    match url.host_str()?.to_ascii_lowercase().as_str() {
        "api.deepseek.com" => Some(Service::DeepSeek),
        "openrouter.ai" => Some(Service::OpenRouter),
        _ => None,
    }
}

/// True when `fetch_credit` can ask this service.
pub fn tells_credit(base_url: &str) -> bool {
    service(base_url).is_some()
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|number| number.is_finite())
}

/// DeepSeek, GET /user/balance: one entry per currency, amounts as text.
fn parse_deepseek(body: &Value) -> Option<Credit> {
    let balances = body["balance_infos"].as_array()?;
    let amount = |entry: &Value| number(&entry["total_balance"]);
    // An account topped up in one currency lists the other at zero.
    let entry = balances
        .iter()
        .find(|entry| amount(entry).is_some_and(|total| total > 0.0))
        .or_else(|| balances.first())?;
    Some(Credit {
        remaining: Some(amount(entry)?),
        currency: entry["currency"]
            .as_str()
            .unwrap_or("USD")
            .to_ascii_uppercase(),
        spent: None,
        source: "DeepSeek".into(),
    })
}

/// OpenRouter, GET /api/v1/key: what the key spent, and what is left under its
/// own cap when it has one. The balance of the account needs another kind of key.
fn parse_openrouter(body: &Value) -> Option<Credit> {
    let data = body.get("data")?;
    let spent = number(&data["usage"]);
    let remaining = number(&data["limit_remaining"]);
    if spent.is_none() && remaining.is_none() {
        return None;
    }
    Some(Credit {
        remaining,
        currency: "USD".into(),
        spent,
        source: "OpenRouter".into(),
    })
}

/// Asks the service what is left. None when it has no address for that.
pub async fn fetch_credit(
    http: &reqwest::Client,
    base_url: &str,
    api_key: &str,
) -> Result<Option<Credit>, String> {
    let Some(service) = service(base_url) else {
        return Ok(None);
    };
    let (endpoint, parse): (&str, fn(&Value) -> Option<Credit>) = match service {
        Service::DeepSeek => ("https://api.deepseek.com/user/balance", parse_deepseek),
        Service::OpenRouter => ("https://openrouter.ai/api/v1/key", parse_openrouter),
    };
    if crate::vault::is_closed(api_key) {
        return Err(crate::vault::LOCKED.into());
    }
    let response = http
        .get(endpoint)
        .bearer_auth(api_key)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("service injoignable : {e}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 | 403 => "clé refusée par le service".to_string(),
            code => format!("le service a répondu {code}"),
        });
    }
    let body: Value = response
        .json()
        .await
        .map_err(|e| format!("réponse illisible : {e}"))?;
    parse(&body)
        .map(Some)
        .ok_or_else(|| "réponse inattendue du service".to_string())
}

#[cfg(test)]
mod tests;
