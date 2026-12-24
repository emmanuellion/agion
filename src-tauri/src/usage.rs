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

fn record_on(
    data_dir: &Path,
    profile: &str,
    model: &str,
    session: Option<&str>,
    usage: Usage,
    day: jiff::civil::Date,
) -> Result<(), String> {
    if profile.is_empty() {
        return Ok(());
    }
    let call = Counters {
        requests: 1,
        input: usage.prompt_tokens.saturating_sub(usage.cached_tokens),
        cached: usage.cached_tokens.min(usage.prompt_tokens),
        output: usage.completion_tokens,
    };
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
        if let Some(session) = session {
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
                Some(price) => *sums.entry(currency.clone()).or_default() += cost(*counters, *price),
                None => unpriced.push(model.clone()),
            }
        }
    }
    unpriced.sort();
    unpriced.dedup();
    SessionCost {
        models: tokens.into_iter().map(|(model, tokens)| ModelTokens { model, tokens }).collect(),
        amounts: sums
            .into_iter()
            .map(|(currency, amount)| Amount { currency, amount })
            .collect(),
        unpriced,
        counted: true,
    }
}

/// Drops the count of a deleted conversation. Its calls stay in the totals
/// of their connection.
pub fn forget_session(data_dir: &Path, session: &str) {
    let _ = change(data_dir, |ledger| ledger.sessions.remove(session));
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
                usage.total.since(reference.totals.get(&model).copied().unwrap_or_default())
            });
            usage.price = profile.prices.get(&model).copied();
            usage.model = model;
            usage
        })
        .collect();
    Summary { models, reference: profile.reference.clone(), alert_below: profile.alert_below }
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
    let Some(entry) = ledger.profiles.remove(profile) else { return BTreeMap::new() };
    let currency = entry.currency.unwrap_or_default();
    let words = |price: Price| {
        format!("{} en entrée et {} en sortie par million de tokens {currency}", price.input, price.output)
    };
    entry.prices.into_iter().map(|(model, price)| (model, words(price).trim_end().to_string())).collect()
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
        if amounts.iter().flatten().any(|value| !value.is_finite() || *value < 0.0) {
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
        currency: entry["currency"].as_str().unwrap_or("USD").to_ascii_uppercase(),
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
    Some(Credit { remaining, currency: "USD".into(), spent, source: "OpenRouter".into() })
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
    let body: Value = response.json().await.map_err(|e| format!("réponse illisible : {e}"))?;
    parse(&body).map(Some).ok_or_else(|| "réponse inattendue du service".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn usage(prompt: u64, cached: u64, completion: u64) -> Usage {
        Usage {
            prompt_tokens: prompt,
            completion_tokens: completion,
            total_tokens: prompt + completion,
            cached_tokens: cached,
            ..Default::default()
        }
    }

    fn day(text: &str) -> jiff::civil::Date {
        text.parse().unwrap()
    }

    #[test]
    fn calls_add_up_by_model_and_period() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        record_on(path, "p1", "flash", None, usage(1000, 400, 50), day("2026-10-01")).unwrap();
        record_on(path, "p1", "flash", None, usage(200, 0, 20), day("2026-11-08")).unwrap();
        record_on(path, "p1", "flash", None, usage(100, 100, 10), day("2026-12-07")).unwrap();
        record_on(path, "p1", "pro", None, usage(10, 0, 1), day("2026-12-07")).unwrap();
        record_on(path, "p2", "flash", None, usage(9, 0, 9), day("2026-12-07")).unwrap();

        let summary = summarize(load(path).profiles.get("p1"), day("2026-12-07"));
        let flash = &summary.models[0];
        assert_eq!(flash.model, "flash");
        assert_eq!(flash.today, Counters { requests: 1, input: 0, cached: 100, output: 10 });
        // 8 November is the first of the 30 days that end on 7 December.
        assert_eq!(flash.month, Counters { requests: 2, input: 200, cached: 100, output: 30 });
        assert_eq!(flash.total, Counters { requests: 3, input: 800, cached: 500, output: 80 });
        assert_eq!(summary.models[1].total, Counters { requests: 1, input: 10, cached: 0, output: 1 });
        assert_eq!(flash.since_reference, None);
        assert!(summarize(load(path).profiles.get("absent"), day("2026-12-07")).models.is_empty());
    }

    #[test]
    fn a_reference_counts_only_what_came_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        record(path, "p1", "flash", None, usage(1000, 0, 100));
        let at_entry = set_reference(path, "p1", 12.5, " usd ", Some(3.0)).unwrap();
        let reference = at_entry.reference.unwrap();
        assert_eq!((reference.amount, reference.currency.as_str(), reference.spent), (12.5, "USD", Some(3.0)));
        assert_eq!(at_entry.models[0].since_reference, Some(Counters::default()));

        record(path, "p1", "flash", None, usage(300, 100, 30));
        record(path, "p1", "pro", None, usage(7, 0, 3));
        let later = summary(path, "p1");
        assert_eq!(later.models[0].since_reference, Some(Counters { requests: 1, input: 200, cached: 100, output: 30 }));
        // A model first used after the entry counts in full.
        assert_eq!(later.models[1].since_reference, Some(Counters { requests: 1, input: 7, cached: 0, output: 3 }));

        assert!(set_reference(path, "p1", -1.0, "USD", None).is_err());
        assert!(set_reference(path, "p1", f64::NAN, "USD", None).is_err());
        assert!(set_reference(path, "p1", 1.0, " ", None).is_err());
        assert_eq!(clear_reference(path, "p1").unwrap().reference, None);
        assert_eq!(summary(path, "p1").models[0].since_reference, None);
    }

    #[test]
    fn prices_are_kept_by_model_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let price = Price { input: 0.5, cached: Some(0.05), output: 1.5 };
        let summary = set_price(path, "p1", " flash ", Some(price), None).unwrap();
        // Listed before its first call, so the settings can show the price.
        assert_eq!((summary.models[0].model.as_str(), summary.models[0].price), ("flash", Some(price)));
        assert!(set_price(path, "p1", "flash", Some(Price { input: -1.0, ..price }), None).is_err());
        assert!(set_price(path, "p1", "", Some(price), None).is_err());
        assert_eq!(set_alert(path, "p1", Some(2.5)).unwrap().alert_below, Some(2.5));
        assert!(set_alert(path, "p1", Some(-1.0)).is_err());
        assert_eq!(set_alert(path, "p1", None).unwrap().alert_below, None);
        assert!(set_price(path, "p1", "flash", None, None).unwrap().models.is_empty());
    }

    #[test]
    fn a_conversation_costs_its_own_calls_at_the_price_of_each_model() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        assert_eq!(session_cost(path, "s1"), SessionCost::default());

        record(path, "p1", "flash", Some("s1"), usage(1_000_000, 0, 500_000));
        record(path, "p1", "pro", Some("s1"), usage(10, 0, 5));
        record(path, "p2", "autre", Some("s1"), usage(2_000_000, 1_000_000, 0));
        record(path, "p1", "flash", Some("s2"), usage(9, 0, 9));
        record(path, "p1", "flash", None, usage(9, 0, 9));
        // Counted, but nothing has a price yet.
        let unpriced = session_cost(path, "s1");
        assert!(unpriced.counted && unpriced.amounts.is_empty());
        assert_eq!(unpriced.unpriced, ["autre", "flash", "pro"]);
        // Each model with its own tokens, without those of the other conversation.
        assert_eq!(unpriced.models.len(), 3);
        assert_eq!(
            unpriced.models[0],
            ModelTokens {
                model: "autre".into(),
                tokens: Counters { requests: 1, input: 1_000_000, cached: 1_000_000, output: 0 }
            }
        );

        let flash = Price { input: 2.0, cached: None, output: 8.0 };
        set_price(path, "p1", "flash", Some(flash), Some("eur")).unwrap();
        let autre = Price { input: 1.0, cached: Some(0.5), output: 0.0 };
        set_price(path, "p2", "autre", Some(autre), None).unwrap();
        let known = session_cost(path, "s1");
        // 2 + 4 euros with flash; 1 + 0,50 with the other connection, in the default currency.
        assert_eq!(
            known.amounts,
            [
                Amount { currency: "EUR".into(), amount: 6.0 },
                Amount { currency: "USD".into(), amount: 1.5 }
            ]
        );
        assert_eq!(known.unpriced, ["pro"]);

        forget_session(path, "s1");
        assert!(!session_cost(path, "s1").counted);
        // The connection keeps its totals: 3 calls with flash in all.
        assert_eq!(summary(path, "p1").models[0].total.requests, 3);
    }

    #[test]
    fn an_unreadable_file_is_set_aside_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(file(dir.path()), "{ pas du json").unwrap();
        record(dir.path(), "p1", "flash", None, usage(1, 0, 1));
        assert_eq!(std::fs::read_to_string(dir.path().join("usage.corrupt.json")).unwrap(), "{ pas du json");
        assert_eq!(summary(dir.path(), "p1").models[0].total.requests, 1);
    }

    #[test]
    fn only_known_services_over_https_are_asked() {
        assert_eq!(service("https://api.deepseek.com"), Some(Service::DeepSeek));
        assert_eq!(service("https://API.deepseek.com/v1/"), Some(Service::DeepSeek));
        assert_eq!(service("https://openrouter.ai/api/v1"), Some(Service::OpenRouter));
        assert_eq!(service("http://api.deepseek.com"), None);
        assert_eq!(service("https://api.deepseek.com.evil.example"), None);
        assert_eq!(service("https://api.openai.com/v1"), None);
        assert_eq!(service("http://127.0.0.1:11434/v1"), None);
        assert!(tells_credit("https://openrouter.ai/api/v1") && !tells_credit(""));
    }

    #[test]
    fn reads_the_balance_of_deepseek() {
        let body = json!({"is_available": true, "balance_infos": [
            {"currency": "CNY", "total_balance": "0.00", "granted_balance": "0.00", "topped_up_balance": "0.00"},
            {"currency": "USD", "total_balance": "110.00", "granted_balance": "10.00", "topped_up_balance": "100.00"},
        ]});
        let credit = parse_deepseek(&body).unwrap();
        assert_eq!((credit.remaining, credit.currency.as_str(), credit.spent), (Some(110.0), "USD", None));
        // Nothing left anywhere: the first currency, at zero.
        let empty = json!({"balance_infos": [{"currency": "CNY", "total_balance": "0.00"}]});
        assert_eq!(parse_deepseek(&empty).unwrap().remaining, Some(0.0));
        assert_eq!(parse_deepseek(&json!({"balance_infos": []})), None);
        assert_eq!(parse_deepseek(&json!({"error": "x"})), None);
    }

    #[test]
    fn reads_what_an_openrouter_key_spent_and_has_left() {
        let capped = json!({"data": {"label": "k", "usage": 3.25, "limit": 10, "limit_remaining": 6.75}});
        let credit = parse_openrouter(&capped).unwrap();
        assert_eq!((credit.remaining, credit.spent, credit.currency.as_str()), (Some(6.75), Some(3.25), "USD"));
        let free = json!({"data": {"usage": 0.5, "limit": null, "limit_remaining": null}});
        assert_eq!(parse_openrouter(&free).unwrap().remaining, None);
        assert_eq!(parse_openrouter(&json!({"data": {}})), None);
        assert_eq!(parse_openrouter(&json!({"error": {"message": "x"}})), None);
    }
}
