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
    record_on(
        path,
        "p1",
        "flash",
        None,
        usage(1000, 400, 50),
        day("2026-10-01"),
    )
    .unwrap();
    record_on(
        path,
        "p1",
        "flash",
        None,
        usage(200, 0, 20),
        day("2026-11-08"),
    )
    .unwrap();
    record_on(
        path,
        "p1",
        "flash",
        None,
        usage(100, 100, 10),
        day("2026-12-07"),
    )
    .unwrap();
    record_on(path, "p1", "pro", None, usage(10, 0, 1), day("2026-12-07")).unwrap();
    record_on(path, "p2", "flash", None, usage(9, 0, 9), day("2026-12-07")).unwrap();

    let summary = summarize(load(path).profiles.get("p1"), day("2026-12-07"));
    let flash = &summary.models[0];
    assert_eq!(flash.model, "flash");
    assert_eq!(
        flash.today,
        Counters {
            requests: 1,
            input: 0,
            cached: 100,
            output: 10
        }
    );
    // 8 November is the first of the 30 days that end on 7 December.
    assert_eq!(
        flash.month,
        Counters {
            requests: 2,
            input: 200,
            cached: 100,
            output: 30
        }
    );
    assert_eq!(
        flash.total,
        Counters {
            requests: 3,
            input: 800,
            cached: 500,
            output: 80
        }
    );
    assert_eq!(
        summary.models[1].total,
        Counters {
            requests: 1,
            input: 10,
            cached: 0,
            output: 1
        }
    );
    assert_eq!(flash.since_reference, None);
    assert!(
        summarize(load(path).profiles.get("absent"), day("2026-12-07"))
            .models
            .is_empty()
    );
}

#[test]
fn a_reference_counts_only_what_came_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    record(path, "p1", "flash", None, usage(1000, 0, 100));
    let at_entry = set_reference(path, "p1", 12.5, " usd ", Some(3.0)).unwrap();
    let reference = at_entry.reference.unwrap();
    assert_eq!(
        (
            reference.amount,
            reference.currency.as_str(),
            reference.spent
        ),
        (12.5, "USD", Some(3.0))
    );
    assert_eq!(
        at_entry.models[0].since_reference,
        Some(Counters::default())
    );

    record(path, "p1", "flash", None, usage(300, 100, 30));
    record(path, "p1", "pro", None, usage(7, 0, 3));
    let later = summary(path, "p1");
    assert_eq!(
        later.models[0].since_reference,
        Some(Counters {
            requests: 1,
            input: 200,
            cached: 100,
            output: 30
        })
    );
    // A model first used after the entry counts in full.
    assert_eq!(
        later.models[1].since_reference,
        Some(Counters {
            requests: 1,
            input: 7,
            cached: 0,
            output: 3
        })
    );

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
    let price = Price {
        input: 0.5,
        cached: Some(0.05),
        output: 1.5,
    };
    let summary = set_price(path, "p1", " flash ", Some(price), None).unwrap();
    // Listed before its first call, so the settings can show the price.
    assert_eq!(
        (summary.models[0].model.as_str(), summary.models[0].price),
        ("flash", Some(price))
    );
    assert!(set_price(
        path,
        "p1",
        "flash",
        Some(Price {
            input: -1.0,
            ..price
        }),
        None
    )
    .is_err());
    assert!(set_price(path, "p1", "", Some(price), None).is_err());
    assert_eq!(
        set_alert(path, "p1", Some(2.5)).unwrap().alert_below,
        Some(2.5)
    );
    assert!(set_alert(path, "p1", Some(-1.0)).is_err());
    assert_eq!(set_alert(path, "p1", None).unwrap().alert_below, None);
    assert!(set_price(path, "p1", "flash", None, None)
        .unwrap()
        .models
        .is_empty());
}

#[test]
fn a_conversation_costs_its_own_calls_at_the_price_of_each_model() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    assert_eq!(session_cost(path, "s1"), SessionCost::default());

    record(
        path,
        "p1",
        "flash",
        Some("s1"),
        usage(1_000_000, 0, 500_000),
    );
    record(path, "p1", "pro", Some("s1"), usage(10, 0, 5));
    record(
        path,
        "p2",
        "autre",
        Some("s1"),
        usage(2_000_000, 1_000_000, 0),
    );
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
            tokens: Counters {
                requests: 1,
                input: 1_000_000,
                cached: 1_000_000,
                output: 0
            }
        }
    );

    let flash = Price {
        input: 2.0,
        cached: None,
        output: 8.0,
    };
    set_price(path, "p1", "flash", Some(flash), Some("eur")).unwrap();
    let autre = Price {
        input: 1.0,
        cached: Some(0.5),
        output: 0.0,
    };
    set_price(path, "p2", "autre", Some(autre), None).unwrap();
    let known = session_cost(path, "s1");
    // 2 + 4 euros with flash; 1 + 0,50 with the other connection, in the default currency.
    assert_eq!(
        known.amounts,
        [
            Amount {
                currency: "EUR".into(),
                amount: 6.0
            },
            Amount {
                currency: "USD".into(),
                amount: 1.5
            }
        ]
    );
    assert_eq!(known.unpriced, ["pro"]);

    forget_session(path, "s1", None);
    assert!(!session_cost(path, "s1").counted);
    // The connection keeps its totals: 3 calls with flash in all.
    assert_eq!(summary(path, "p1").models[0].total.requests, 3);
}

#[test]
fn an_unreadable_file_is_set_aside_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(file(dir.path()), "{ pas du json").unwrap();
    record(dir.path(), "p1", "flash", None, usage(1, 0, 1));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("usage.corrupt.json")).unwrap(),
        "{ pas du json"
    );
    assert_eq!(summary(dir.path(), "p1").models[0].total.requests, 1);
}

#[test]
fn only_known_services_over_https_are_asked() {
    assert_eq!(service("https://api.deepseek.com"), Some(Service::DeepSeek));
    assert_eq!(
        service("https://API.deepseek.com/v1/"),
        Some(Service::DeepSeek)
    );
    assert_eq!(
        service("https://openrouter.ai/api/v1"),
        Some(Service::OpenRouter)
    );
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
    assert_eq!(
        (credit.remaining, credit.currency.as_str(), credit.spent),
        (Some(110.0), "USD", None)
    );
    // Nothing left anywhere: the first currency, at zero.
    let empty = json!({"balance_infos": [{"currency": "CNY", "total_balance": "0.00"}]});
    assert_eq!(parse_deepseek(&empty).unwrap().remaining, Some(0.0));
    assert_eq!(parse_deepseek(&json!({"balance_infos": []})), None);
    assert_eq!(parse_deepseek(&json!({"error": "x"})), None);
}

#[test]
fn reads_what_an_openrouter_key_spent_and_has_left() {
    let capped =
        json!({"data": {"label": "k", "usage": 3.25, "limit": 10, "limit_remaining": 6.75}});
    let credit = parse_openrouter(&capped).unwrap();
    assert_eq!(
        (credit.remaining, credit.spent, credit.currency.as_str()),
        (Some(6.75), Some(3.25), "USD")
    );
    let free = json!({"data": {"usage": 0.5, "limit": null, "limit_remaining": null}});
    assert_eq!(parse_openrouter(&free).unwrap().remaining, None);
    assert_eq!(parse_openrouter(&json!({"data": {}})), None);
    assert_eq!(parse_openrouter(&json!({"error": {"message": "x"}})), None);
}

fn lines_of(path: &Path, today: &str, project: Option<&str>) -> Vec<(String, Option<String>, u64)> {
    let report = report::build(&load(path), day(today), |_| project.map(Into::into));
    report
        .lines
        .into_iter()
        .map(|line| (line.day, line.project, line.used.input))
        .collect()
}

#[test]
fn the_report_tells_projects_and_what_no_conversation_explains() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let at = day("2026-12-07");
    record_on(path, "p1", "flash", None, usage(100, 0, 0), at).unwrap();
    record_on(path, "p1", "flash", Some("s1"), usage(30, 0, 0), at).unwrap();
    // An agent of the computer: in the report, not in the cost of its conversation.
    count_on(path, "p1", "flash", None, Some("s2"), usage(7, 0, 0), at).unwrap();
    assert!(!session_cost(path, "s2").counted);
    let today = "2026-12-07";
    assert_eq!(
        lines_of(path, today, Some("agion")),
        [
            (today.into(), None, 100),
            (today.into(), Some("agion".into()), 37)
        ]
    );
    assert!(lines_of(path, "2027-03-08", None).is_empty());

    // Deleted, a conversation leaves its project behind.
    forget_session(path, "s1", Some("site".into()));
    forget_session(path, "never counted", Some("x".into()));
    assert_eq!(load(path).gone.len(), 1);
    assert_eq!(
        lines_of(path, today, None),
        [
            (today.into(), None, 107),
            (today.into(), Some("site".into()), 30)
        ]
    );
}

#[test]
fn the_journal_lets_go_of_old_days_and_the_totals_stay() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let record = |at: &str| {
        record_on(path, "p1", "flash", Some("s1"), usage(1, 0, 0), day(at)).unwrap();
    };
    record("2026-09-01");
    forget_session(path, "s1", Some("site".into()));
    // The 90th day, then one more.
    record("2026-11-29");
    assert_eq!(load(path).journal.len(), 2);
    record_on(
        path,
        "p1",
        "flash",
        Some("s2"),
        usage(1, 0, 0),
        day("2027-02-27"),
    )
    .unwrap();
    let ledger = load(path);
    assert_eq!(ledger.journal.keys().collect::<Vec<_>>(), ["2027-02-27"]);
    assert!(ledger.gone.is_empty());
    assert_eq!(ledger.profiles["p1"].days.len(), 3);
}

#[test]
fn the_report_counts_what_the_flame_took_and_gave() {
    let dir = tempfile::tempdir().unwrap();
    note_ping(dir.path(), 1000);
    note_ping(dir.path(), 1100);
    note_resumed(dir.path(), 1100);
    let warm = report(dir.path(), |_| None).warm;
    assert_eq!(warm.len(), 1);
    assert_eq!(
        warm[0].warm,
        report::Warm {
            pings: 2,
            read: 2100,
            resumed: 1,
            saved: 1100
        }
    );
}
