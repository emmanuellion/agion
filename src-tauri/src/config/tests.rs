use super::*;

#[test]
fn repeated_mcp_server_names_get_a_number() {
    let mut cfg = Config::default();
    let named = |name: &str| McpServer {
        name: name.into(),
        ..Default::default()
    };
    cfg.tools.mcp_servers = ["gmail", "gmail", "gmail-2", "gmail", "", ""]
        .map(named)
        .to_vec();
    cfg.normalize();
    let names: Vec<&str> = cfg
        .tools
        .mcp_servers
        .iter()
        .map(|server| server.name.as_str())
        .collect();
    assert_eq!(names, ["gmail", "gmail-3", "gmail-2", "gmail-4", "", ""]);
}

#[test]
fn loads_a_bom_config_and_keeps_an_unreadable_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let mut cfg = Config::default();
    cfg.agent.max_steps = 7;
    let mut data = b"\xEF\xBB\xBF".to_vec();
    data.extend(serde_json::to_vec(&cfg).unwrap());
    std::fs::write(&path, data).unwrap();
    assert_eq!(load(&path).0.agent.max_steps, 7);

    std::fs::write(&path, "{ broken").unwrap();
    let (loaded, safe_to_save) = load(&path);
    assert_eq!(loaded.agent.max_steps, Config::default().agent.max_steps);
    assert!(safe_to_save);
    assert_eq!(
        std::fs::read_to_string(path.with_extension("json.invalid")).unwrap(),
        "{ broken"
    );
}

/// Up to 0.6.0 the settings held a part that is gone: its secret goes with it.
#[test]
fn settings_with_a_part_since_removed_still_load() {
    let old = br#"{"agent":{"max_steps":33},"phone":{"enabled":true,"token":"SECRET"}}"#;
    let cfg = parse(old).unwrap();
    assert_eq!(cfg.agent.max_steps, 33);
    assert!(!serde_json::to_string(&cfg).unwrap().contains("SECRET"));
}

#[test]
fn every_key_is_closed_in_the_file() {
    let map = |name: &str| {
        std::collections::BTreeMap::from([("A".to_string(), format!("SECRET {name}"))])
    };
    let mut cfg = Config::default();
    cfg.tools.brave_api_key = "SECRET brave".into();
    cfg.tools.tavily_api_key = "SECRET tavily".into();
    cfg.model.profiles = vec![ApiProfile {
        api_key: "SECRET api".into(),
        headers: map("header"),
        ..Default::default()
    }];
    let auth = McpAuth {
        token: "SECRET bearer".into(),
        client_secret: "SECRET client".into(),
        ..Default::default()
    };
    cfg.tools.mcp_servers = vec![McpServer {
        env: map("env"),
        headers: map("header"),
        auth,
        ..Default::default()
    }];
    cfg.plugins = vec![crate::plugins::PluginSettings {
        variables: map("plugin"),
        ..Default::default()
    }];
    let written = serde_json::to_string(&cfg)
        .unwrap()
        .matches("SECRET")
        .count();
    assert_eq!((written, cfg.secrets().len()), (9, 9));
    cfg.secrets()
        .into_iter()
        .for_each(|value| *value = String::new());
    assert!(!serde_json::to_string(&cfg).unwrap().contains("SECRET"));
}

#[test]
fn only_a_missing_config_may_be_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    assert!(load(&dir.path().join("absent.json")).1);
    // Un dossier à la place du fichier : la lecture échoue sans NotFound.
    let unreadable = dir.path().join("config.json");
    std::fs::create_dir(&unreadable).unwrap();
    assert!(!load(&unreadable).1);
}

#[test]
fn an_unknown_look_goes_back_to_the_default_one() {
    let mut config = Config::default();
    config.ui.palette = "fluo".into();
    config.ui.accent = "red;}".into();
    config.normalize();
    assert_eq!(
        (config.ui.palette.as_str(), config.ui.accent.as_str()),
        ("sable", "")
    );
    config.ui.speech_rate = 9.0;
    config.ui.palette = "miel".into();
    config.ui.accent = "#3B82c4".into();
    config.normalize();
    assert_eq!(
        (config.ui.palette.as_str(), config.ui.accent.as_str()),
        ("miel", "#3B82c4")
    );
    assert_eq!(config.ui.speech_rate, 2.0);
}

#[test]
fn normalizes_out_of_range_values() {
    let mut cfg = Config::default();
    cfg.server.ctx = 10;
    cfg.server.parallel = 100;
    cfg.agent.max_steps = 0;
    cfg.agent.context_limit = 10;
    cfg.agent.temperature = 5.0;
    cfg.agent.reasoning_effort = "extreme".into();
    cfg.tools.max_results = 99;
    cfg.normalize();
    assert_eq!(cfg.server.ctx, 512);
    assert_eq!(cfg.server.parallel, 16);
    assert_eq!(cfg.agent.max_steps, 1);
    assert_eq!(cfg.agent.temperature, 2.0);
    assert_eq!(cfg.agent.reasoning_effort, "medium");
    assert_eq!(cfg.agent.context_limit, 100_000);
    // A conversation never grows past the limit, nor past the window.
    cfg.server.ctx = 400_000;
    assert_eq!(cfg.context_room(), 100_000);
    cfg.agent.context_limit = 0;
    assert_eq!(cfg.context_room(), 400_000);
    cfg.server.ctx = 8_192;
    cfg.agent.context_limit = 200_000;
    assert_eq!(cfg.context_room(), 8_192);
    assert_eq!(cfg.tools.max_results, 10);
}

#[test]
fn migrates_the_single_endpoint_config() {
    let raw = r#"{"model":{"provider":"api","api_base_url":" https://example.test/v1/ ","api_model":" model-x ","api_key":"k"}}"#;
    let mut cfg: Config = serde_json::from_str(raw).unwrap();
    cfg.normalize();
    let profile = cfg.model.active().expect("profil migré");
    assert_eq!(profile.base_url, "https://example.test/v1");
    assert_eq!(profile.model, "model-x");
    assert_eq!(profile.api_key, "k");
    let saved = serde_json::to_value(&cfg).unwrap();
    assert!(saved["model"].get("api_key").is_none());
}

#[test]
fn keeps_profiles_and_falls_back_to_the_first() {
    let mut cfg = Config::default();
    cfg.model.provider = ModelProvider::Api;
    cfg.model.profiles = vec![
        ApiProfile {
            id: "openai".into(),
            base_url: "https://api.openai.com/v1/".into(),
            model: "gpt-4.1".into(),
            ..ApiProfile::default()
        },
        ApiProfile {
            id: "ollama".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            model: "llama3.1".into(),
            context_window: 8_192,
            ..ApiProfile::default()
        },
    ];
    cfg.model.active_profile = "ollama".into();
    cfg.normalize();
    assert_eq!(cfg.model.active().unwrap().model, "llama3.1");
    assert_eq!(cfg.context_window(), 8_192);
    assert_eq!(cfg.model.profiles[0].base_url, "https://api.openai.com/v1");
    cfg.model.active_profile = "gone".into();
    cfg.normalize();
    assert_eq!(cfg.model.active_profile, "openai");
}

#[test]
fn a_provider_keeps_what_was_set_for_its_models() {
    // Connected as an API before providers existed.
    let raw = r#"{"model":{"provider":"api","active_profile":"c","profiles":[
            {"id":"c","base_url":"https://api.commandcode.ai/provider/v1","model":"petit","context_window":64000,"vision":true},
            {"id":"d","base_url":"https://api.deepseek.com","model":"flash"}]}}"#;
    let mut cfg: Config = serde_json::from_str(raw).unwrap();
    cfg.normalize();
    let petit = ProviderModel {
        name: "petit".into(),
        context_window: 64_000,
    };
    assert_eq!(cfg.model.profiles[0].models, Some(vec![petit.clone()]));
    assert_eq!(cfg.model.profiles[1].models, None);

    let grand = ProviderModel {
        name: " grand ".into(),
        ..Default::default()
    };
    cfg.model.profiles[0].models = Some(vec![grand.clone(), grand]);
    cfg.normalize();
    let used = &cfg.model.profiles[0];
    assert_eq!(used.models.as_ref().unwrap().len(), 1);
    // Nothing is set for the one in use: it stays as it is.
    assert_eq!(
        (used.model.as_str(), used.context_window),
        ("petit", 64_000)
    );
    cfg.model.profiles[0].model = "grand".into();
    cfg.normalize();
    let used = &cfg.model.profiles[0];
    assert_eq!(used.context_window, 128_000);
    // Images were off unless asked for: they are now on everywhere.
    cfg.model.active_profile = "d".into();
    assert!(cfg.vision());
}

#[test]
fn imports_model_into_models_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("Olala-test.gguf");
    std::fs::write(&source, b"fake model").unwrap();
    let models = tmp.path().join("models");
    let dest = import_model(&models, &source).unwrap();
    assert!(dest.is_file());
    assert_eq!(std::fs::read(&dest).unwrap(), b"fake model");
    // Importing twice is idempotent.
    let again = import_model(&models, &source).unwrap();
    assert_eq!(dest, again);
}

#[test]
fn scheduled_tasks_are_cleaned_when_saved() {
    let task = |id: &str| ScheduledTask {
        id: id.into(),
        prompt: "Résume".into(),
        ..Default::default()
    };
    let mut cfg = Config {
        scheduled_tasks: vec![
            ScheduledTask {
                name: "  Veille ".into(),
                repeat: "jamais".into(),
                time: "25:99".into(),
                days: vec![9, 5, 1, 5, 0],
                hours: 0,
                ..task("a")
            },
            // Same id: ambiguous, the first is kept.
            task("a"),
            ScheduledTask {
                days: Vec::new(),
                time: "7:05".into(),
                hours: 9_999,
                repeat: "hours".into(),
                ..task("")
            },
        ],
        ..Default::default()
    };
    cfg.normalize();
    let [first, second] = cfg.scheduled_tasks.as_slice() else {
        panic!("{:?}", cfg.scheduled_tasks);
    };
    assert_eq!(
        (
            first.name.as_str(),
            first.repeat.as_str(),
            first.time.as_str()
        ),
        ("Veille", "days", "09:00")
    );
    assert_eq!((first.days.as_slice(), first.hours), (&[1, 5][..], 1));
    assert!(!second.id.is_empty());
    assert_eq!(
        (second.repeat.as_str(), second.time.as_str(), second.hours),
        ("hours", "7:05", 168)
    );
    assert_eq!(second.days, (1..=7).collect::<Vec<u8>>());
    // A settings file written before tasks existed has none.
    let old: Config = serde_json::from_str("{}").unwrap();
    assert!(old.scheduled_tasks.is_empty());

    // A task follows a project of the settings, or none.
    let project = |name: &str| ProjectConfig {
        name: name.into(),
        ..Default::default()
    };
    cfg.projects = vec![project("Veille")];
    cfg.scheduled_tasks = vec![
        ScheduledTask {
            project: " Veille ".into(),
            ..task("a")
        },
        ScheduledTask {
            project: "Dissous".into(),
            ..task("b")
        },
    ];
    cfg.normalize();
    let followed: Vec<&str> = cfg
        .scheduled_tasks
        .iter()
        .map(|task| task.project.as_str())
        .collect();
    assert_eq!(followed, ["Veille", ""]);
    cfg.scheduled_tasks = (0..30).map(|n| task(&n.to_string())).collect();
    cfg.normalize();
    assert_eq!(cfg.scheduled_tasks.len(), MAX_TASKS);
}

#[test]
fn starters_come_with_defaults_and_are_cleaned_when_saved() {
    let mut cfg = Config::default();
    assert_eq!(cfg.ui.starters.len(), 3);
    // A settings file written before starters existed gets the defaults too.
    let old: UiConfig = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
    assert_eq!(old.starters, cfg.ui.starters);
    // Emptied on purpose: it stays empty.
    let none: UiConfig = serde_json::from_str(r#"{"starters":[]}"#).unwrap();
    assert!(none.starters.is_empty());

    let starter = |label: &str, text: &str| Starter {
        label: label.into(),
        text: text.into(),
    };
    cfg.ui.starters = vec![
        starter("  Veille ", " Cherche. "),
        starter("", "sans bouton"),
        starter("sans demande", " "),
    ];
    cfg.ui
        .starters
        .extend((0..8).map(|n| starter(&format!("n{n}"), "x")));
    cfg.normalize();
    assert_eq!(cfg.ui.starters[0], starter("Veille", "Cherche."));
    assert_eq!(cfg.ui.starters.len(), MAX_STARTERS);
    assert!(cfg
        .ui
        .starters
        .iter()
        .all(|s| !s.label.is_empty() && !s.text.is_empty()));
}

#[test]
fn removed_local_model_stays_removed_with_an_api() {
    let tmp = tempfile::tempdir().unwrap();
    // Sparse file above the 100 MB floor, so it would be imported without the guard.
    let model = std::fs::File::create(tmp.path().join("Olala-q5_k_m.gguf")).unwrap();
    model.set_len(101 * 1024 * 1024).unwrap();
    let mut cfg = Config::default();
    cfg.model.provider = ModelProvider::Api;
    assert!(auto_import_model(tmp.path(), &mut cfg).is_none());
    assert!(cfg.model_path.is_none());
}

/// Reading or writing these folders makes macOS ask for a permission.
#[cfg(target_os = "macos")]
#[test]
fn a_launch_stays_out_of_the_protected_folders() {
    let protected: Vec<_> = [
        dirs::download_dir(),
        dirs::desktop_dir(),
        dirs::document_dir(),
    ]
    .into_iter()
    .flatten()
    .collect();
    assert_eq!(protected.len(), 3);
    let read = |everywhere| -> Vec<_> {
        models::model_roots(&[], everywhere)
            .into_iter()
            .map(|(dir, _, _)| dir)
            .collect()
    };
    let (launch, asked) = (read(false), read(true));
    for dir in &protected {
        assert!(!launch.contains(dir), "{}", dir.display());
        assert!(asked.contains(dir), "{}", dir.display());
        assert!(!default_workspace().starts_with(dir));
    }
}

#[test]
fn quantized_models_use_cpu() {
    let mut cfg = Config::default();
    cfg.server.gpu_layers = 99;
    apply_model_defaults(&mut cfg, std::path::Path::new("Olala-q5_k_m.gguf"));
    assert_eq!(cfg.server.gpu_layers, 0);
    assert_eq!(cfg.server.kv_cache_type, "q8_0");
}

#[test]
fn platform_prefers_the_right_quantization() {
    let bf16 = ModelCandidate {
        path: "/x/Olala-bf16.gguf".into(),
        name: "Olala-bf16.gguf".into(),
        size: 13 * 1024 * 1024 * 1024,
        source: "test".into(),
    };
    let q5 = ModelCandidate {
        path: "/x/Olala-q5_k_m.gguf".into(),
        name: "Olala-q5_k_m.gguf".into(),
        size: 6 * 1024 * 1024 * 1024,
        source: "test".into(),
    };
    let chosen = pick_model_for_platform(&[bf16.clone(), q5.clone()]).unwrap();
    if cfg!(windows) {
        assert_eq!(chosen.name, q5.name);
    } else {
        assert_eq!(chosen.name, bf16.name);
    }
}

#[test]
fn scans_nested_model_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let nested = tmp.path().join("Agion-Mac").join("models");
    std::fs::create_dir_all(&nested).unwrap();
    let model = nested.join("Olala-bf16.gguf");
    let file = std::fs::File::create(&model).unwrap();
    file.set_len(101 * 1024 * 1024).unwrap();
    drop(file);
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    scan_models_in(tmp.path(), 4, "Test", &mut seen, &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].name, "Olala-bf16.gguf");
}

/// Opening Desktop, Documents or Downloads is enough for macOS to ask, even to
/// find nothing: the home folder is read without opening those inside.
#[test]
fn a_folder_too_deep_or_skipped_is_not_opened() {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["Desktop/deep", "Documents", "Library", ".cache"] {
        std::fs::create_dir_all(tmp.path().join(name)).unwrap();
    }
    let opened = |depth| {
        scan_models_in(
            tmp.path(),
            depth,
            "Test",
            &mut Default::default(),
            &mut Vec::new(),
        )
    };
    assert_eq!(opened(1), 1);
    assert_eq!(opened(2), 3);
    assert_eq!(opened(3), 4);
}

#[test]
fn expands_home_paths() {
    let home = dirs::home_dir().unwrap();
    assert_eq!(expand_tilde("~/x"), home.join("x"));
}

#[test]
fn a_profile_on_this_computer_is_local() {
    let local = |url: &str| {
        ApiProfile {
            base_url: url.into(),
            ..ApiProfile::default()
        }
        .is_local()
    };
    assert!(local("http://127.0.0.1:8000/v1"));
    assert!(local("http://localhost:11434/v1"));
    assert!(local("http://[::1]:8080/v1"));
    assert!(!local("https://api.deepseek.com"));
    assert!(!local("http://127.example.com/v1"));
    assert!(local("http://127.0.0.2:9000"));
    assert!(!local("http://192.168.1.10:8000/v1"));
}

#[test]
fn a_local_profile_brings_its_own_limits_and_ignores_the_global_reasoning() {
    let mut cfg = Config::default();
    cfg.model.provider = ModelProvider::Api;
    cfg.agent.max_steps = 10;
    cfg.agent.max_tokens = 2048;
    cfg.agent.preserve_reasoning = true;
    cfg.model.profiles = vec![ApiProfile {
        id: "ds4".into(),
        base_url: "http://127.0.0.1:8000/v1".into(),
        model: "m".into(),
        max_steps: 120,
        max_tokens: 16_384,
        ..ApiProfile::default()
    }];
    cfg.model.active_profile = "ds4".into();
    assert_eq!(cfg.max_steps(), 120);
    assert_eq!(cfg.max_tokens(), 16_384);
    assert!(cfg.local_model());
    assert!(!cfg.preserve_reasoning());
    // 0 on a local profile: its own defaults, not the Agent tab's.
    cfg.model.profiles[0].max_steps = 0;
    cfg.model.profiles[0].max_tokens = 0;
    assert_eq!(cfg.max_steps(), LOCAL_STEPS);
    assert_eq!(cfg.max_tokens(), 0);
    // A remote profile at 0 follows the agent settings and the global reasoning switch.
    cfg.model.profiles[0].base_url = "https://api.example.com/v1".into();
    assert_eq!(cfg.max_steps(), 10);
    assert_eq!(cfg.max_tokens(), 2048);
    assert!(cfg.preserve_reasoning());
    assert!(!cfg.local_model());

    // The bundled model has its limits too, whatever the Agent tab says.
    cfg.model.provider = ModelProvider::Local;
    assert_eq!((cfg.max_steps(), cfg.max_tokens()), (LOCAL_STEPS, 0));
    cfg.server.max_steps = 30;
    cfg.server.max_tokens = 2048;
    assert_eq!((cfg.max_steps(), cfg.max_tokens()), (30, 2048));
}

#[test]
fn a_fallback_is_off_by_default_and_never_the_model_in_use() {
    use crate::sessions::SessionModel;
    let mut cfg = Config::default();
    assert!(cfg.takes_over().is_none() && cfg.agent.reviewer.is_none());
    let current = SessionModel::of(&cfg);
    cfg.agent.fallback = Some(current.clone());
    assert!(cfg.takes_over().is_none());
    cfg.agent.fallback = Some(SessionModel {
        profile: "autre".into(),
        ..current
    });
    assert!(cfg.takes_over().is_some());
}

#[test]
fn the_interface_stays_in_french_for_settings_written_before_the_choice() {
    let language = |json: serde_json::Value| {
        let mut cfg: Config = serde_json::from_value(json).unwrap();
        cfg.normalize();
        cfg.ui.language
    };
    assert_eq!(Config::default().ui.language, "system");
    assert_eq!(
        language(serde_json::json!({ "ui": { "theme": "dark" } })),
        "fr"
    );
    assert_eq!(
        language(serde_json::json!({ "ui": { "language": "en" } })),
        "en"
    );
    assert_eq!(
        language(serde_json::json!({ "ui": { "language": "klingon" } })),
        "system"
    );
}
