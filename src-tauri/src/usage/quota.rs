//! The windows a service counts usage in: how full each one is and when it
//! starts again, as told with its answers.

use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Window {
    /// Share used, from 0 to 1.
    pub used: Option<f64>,
    pub left: Option<f64>,
    pub limit: Option<f64>,
    /// Seconds since the epoch.
    pub resets_at: Option<i64>,
    /// When the service said so, in milliseconds since the epoch.
    pub at: i64,
}

/// By the name the service gives them: `five_hour`, `tokens`…
pub type Windows = BTreeMap<String, Window>;

/// The `rate_limit_info` Claude Code sends with its answers.
pub fn of_claude(info: &Value, at: i64) -> Windows {
    let window = |told: &Value| {
        let used = told["utilization"]
            .as_f64()
            .or_else(|| (told["status"] == "rejected").then_some(1.0));
        Window {
            used,
            resets_at: told["resetsAt"].as_i64(),
            at,
            ..Default::default()
        }
    };
    if let Some(all) = info["unifiedWindows"].as_object() {
        return all
            .iter()
            .map(|(name, told)| (name.clone(), window(told)))
            .collect();
    }
    // An older version tells the one window that counts.
    let name = info["rateLimitType"].as_str();
    name.map(|name| (name.to_string(), window(info)))
        .into_iter()
        .collect()
}

/// `x-ratelimit-remaining-tokens` (OpenAI and those that follow it) or
/// `anthropic-ratelimit-tokens-remaining`, with their limit and their reset.
pub fn of_headers(headers: &HeaderMap, at: i64) -> Windows {
    let mut windows = Windows::new();
    for (header, value) in headers {
        let Ok(value) = value.to_str() else { continue };
        let Some((name, field)) = split(header.as_str()) else {
            continue;
        };
        let window = windows.entry(name.to_string()).or_insert(Window {
            at,
            ..Default::default()
        });
        match field {
            "limit" => window.limit = number(value),
            "remaining" => window.left = number(value),
            _ => window.resets_at = instant(value, at),
        }
    }
    windows.retain(|_, window| {
        if let (Some(left), Some(limit)) = (window.left, window.limit.filter(|limit| *limit > 0.0))
        {
            window.used = Some((1.0 - left / limit).clamp(0.0, 1.0));
        }
        window.left.is_some()
    });
    windows
}

fn split(header: &str) -> Option<(&str, &str)> {
    let fields = ["limit", "remaining", "reset"];
    if let Some(rest) = header.strip_prefix("anthropic-ratelimit-") {
        return rest
            .rsplit_once('-')
            .filter(|(_, field)| fields.contains(field));
    }
    let rest = header.strip_prefix("x-ratelimit-")?;
    let (field, name) = rest.split_once('-').unwrap_or((rest, "requests"));
    fields.contains(&field).then_some((name, field))
}

fn number(text: &str) -> Option<f64> {
    text.trim()
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite())
}

/// A date, a moment since the epoch, or a wait: `60`, `6m0s`, `8.64s`.
fn instant(text: &str, at: i64) -> Option<i64> {
    let text = text.trim();
    let after = |seconds: f64| (at as f64 / 1000.0 + seconds).ceil() as i64;
    if let Some(number) = number(text) {
        return Some(match number {
            n if n >= 1e12 => (n / 1000.0) as i64,
            n if n >= 1e9 => n as i64,
            n => after(n),
        });
    }
    if let Ok(date) = text.parse::<jiff::Timestamp>() {
        return Some(date.as_second());
    }
    text.parse::<jiff::SignedDuration>()
        .ok()
        .map(|wait| after(wait.as_secs_f64()))
}

/// Keeps what a service just told, for its connection. The windows it did not
/// mention stay as they were. A failure to write never stops the answer.
pub fn note(data_dir: &Path, profile: &str, read: impl FnOnce(i64) -> Windows) {
    let windows = read(jiff::Timestamp::now().as_millisecond());
    if profile.is_empty() || windows.is_empty() {
        return;
    }
    let _ = super::change(data_dir, |ledger| {
        ledger
            .profiles
            .entry(profile.to_string())
            .or_default()
            .windows
            .extend(windows);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_code_tells_each_window() {
        let info = json!({"status": "allowed", "resetsAt": 10, "rateLimitType": "five_hour", "unifiedWindows": {
            "five_hour": {"utilization": 0.67, "resetsAt": 10, "status": "allowed"},
            "seven_day": {"utilization": 0.45, "resetsAt": 20, "status": "allowed"}}});
        let windows = of_claude(&info, 5);
        assert_eq!(
            windows["five_hour"],
            Window {
                used: Some(0.67),
                resets_at: Some(10),
                at: 5,
                ..Default::default()
            }
        );
        assert_eq!(windows["seven_day"].used, Some(0.45));
        let old = of_claude(
            &json!({"status": "rejected", "resetsAt": 10, "rateLimitType": "five_hour"}),
            5,
        );
        assert_eq!((old["five_hour"].used, old.len()), (Some(1.0), 1));
        assert!(of_claude(&json!({"status": "allowed"}), 5).is_empty());
    }

    #[test]
    fn headers_are_read_in_both_forms() {
        let read = |pairs: &[(&'static str, &'static str)]| {
            let headers = pairs
                .iter()
                .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()))
                .collect();
            of_headers(&headers, 1_000_000)
        };
        let openai = read(&[
            ("x-ratelimit-limit-tokens", "1000"),
            ("x-ratelimit-remaining-tokens", "250"),
            ("x-ratelimit-reset-tokens", "6m0s"),
            ("x-ratelimit-reset-requests", "20ms"),
            ("x-request-id", "a"),
        ]);
        // A reset alone tells nothing.
        assert_eq!(openai.len(), 1);
        assert_eq!(
            (openai["tokens"].used, openai["tokens"].resets_at),
            (Some(0.75), Some(1360))
        );
        let anthropic = read(&[
            ("anthropic-ratelimit-input-tokens-limit", "100"),
            ("anthropic-ratelimit-input-tokens-remaining", "100"),
            (
                "anthropic-ratelimit-input-tokens-reset",
                "1970-01-01T01:00:00Z",
            ),
        ]);
        assert_eq!(
            (
                anthropic["input-tokens"].used,
                anthropic["input-tokens"].resets_at
            ),
            (Some(0.0), Some(3600))
        );
        let bare = read(&[
            ("x-ratelimit-remaining", "3"),
            ("x-ratelimit-reset", "1798314600000"),
        ]);
        assert_eq!(
            (bare["requests"].left, bare["requests"].resets_at),
            (Some(3.0), Some(1_798_314_600))
        );
    }

    #[test]
    fn what_is_told_later_joins_what_is_known() {
        let dir = tempfile::tempdir().unwrap();
        let one = |name: &str, used| {
            Windows::from([(
                name.to_string(),
                Window {
                    used: Some(used),
                    ..Default::default()
                },
            )])
        };
        note(dir.path(), "p", |_| one("five_hour", 0.1));
        note(dir.path(), "p", |_| one("seven_day", 0.2));
        note(dir.path(), "p", |_| one("five_hour", 0.3));
        let known = crate::usage::summary(dir.path(), "p").windows;
        assert_eq!(
            (known["five_hour"].used, known["seven_day"].used),
            (Some(0.3), Some(0.2))
        );
    }
}
