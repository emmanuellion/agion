use super::*;

fn write(dir: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

const SKILL: &str = "---\nname: devis\ndescription: >\n  Prépare un devis.\n  À utiliser pour un prix.\n---\nLis ${CLAUDE_PLUGIN_ROOT}/tarifs.csv.\n";

fn sample(dir: &Path) {
    write(
        dir,
        &[
            (
                ".claude-plugin/plugin.json",
                r#"{"name": "Ventes", "version": "1.2.0", "description": "Outils de vente"}"#,
            ),
            ("skills/devis/SKILL.md", SKILL),
            ("skills/devis/references/tva.md", "20 %"),
            (
                "commands/relance.md",
                "---\ndescription: \"Relance: un client\"\n---\nRelance $ARGUMENTS.",
            ),
            ("hooks/hooks.json", "{}"),
            (
                ".mcp.json",
                r#"{"mcpServers": {
                        "crm": {"command": "node", "args": ["${CLAUDE_PLUGIN_ROOT}/s.js", "--mode", "${MODE:-lecture}"], "env": {"KEY": "${CRM_KEY}"}},
                        "web": {"type": "http", "url": "https://mcp.example.com/v1"},
                        "clair": {"type": "http", "url": "http://mcp.example.com/v1"},
                        "vieux": {"type": "sse", "url": "https://mcp.example.com/sse"}
                    }}"#,
            ),
        ],
    );
}

async fn installed(data: &Path, source: &Path) -> Plugin {
    match install(data, &source.display().to_string()).await.unwrap() {
        Installed::Plugin(plugin) => *plugin,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_plugin_brings_its_skills_and_servers_once_enabled() {
    let (data, source) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    sample(source.path());
    let plugin = installed(data.path(), source.path()).await;
    assert_eq!(
        (plugin.name.as_str(), plugin.version.as_str()),
        ("ventes", "1.2.0")
    );
    assert_eq!(
        plugin
            .skills
            .iter()
            .map(|skill| skill.name.as_str())
            .collect::<Vec<_>>(),
        ["devis", "relance"]
    );
    assert_eq!(
        plugin.skills[0].description,
        "Prépare un devis. À utiliser pour un prix."
    );
    assert_eq!(plugin.skills[1].description, "Relance: un client");
    assert_eq!(plugin.variables, ["CRM_KEY"]);
    assert_eq!(
        plugin.servers[0].runs.replace('\\', "/"),
        "node <plugin>/s.js --mode lecture"
    );
    assert!(
        plugin.ignored.contains(&"hooks".to_string()),
        "{:?}",
        plugin.ignored
    );
    assert!(
        plugin.ignored.iter().any(|name| name.contains("clair"))
            && plugin.ignored.iter().any(|name| name.contains("vieux"))
    );

    // Installed is not enabled.
    let mut cfg = Config::default();
    apply(&mut cfg, data.path());
    assert!(cfg.tools.mcp_servers.is_empty() && cfg.agent.enabled_skills.is_empty());

    cfg.plugins = vec![PluginSettings {
        name: "ventes".into(),
        enabled: true,
        ..Default::default()
    }];
    let mut run = cfg.clone();
    let warnings = apply(&mut run, data.path());
    assert!(warnings[0].contains("CRM_KEY"), "{warnings:?}");
    assert_eq!(
        run.tools
            .mcp_servers
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["ventes-web"]
    );

    cfg.plugins[0]
        .variables
        .insert("CRM_KEY".into(), "k".into());
    assert!(apply(&mut cfg, data.path()).is_empty());
    let crm = &cfg.tools.mcp_servers[0];
    assert_eq!(
        (crm.name.as_str(), crm.env["KEY"].as_str()),
        ("ventes-crm", "k")
    );
    assert!(
        Path::new(&crm.args[0]).is_absolute() && Path::new(&crm.cwd).is_dir(),
        "{crm:?}"
    );
    assert_eq!(cfg.agent.enabled_skills, ["ventes:devis", "ventes:relance"]);
}

#[tokio::test]
async fn a_skill_gives_its_text_then_its_files_and_nothing_outside() {
    let (data, source) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    sample(source.path());
    installed(data.path(), source.path()).await;
    std::fs::write(data.path().join("config.json"), "secret").unwrap();
    let skill = load(data.path(), "ventes:devis", None).unwrap();
    assert!(
        !skill["instructions"].as_str().unwrap().contains("${"),
        "{skill}"
    );
    assert_eq!(skill["files"], serde_json::json!(["references/tva.md"]));
    assert_eq!(
        load(data.path(), "ventes:devis", Some("references/tva.md")).unwrap()["content"],
        "20 %"
    );
    for bad in ["../../../../config.json", "../../.mcp.json", "absent.md"] {
        assert!(
            load(data.path(), "ventes:devis", Some(bad)).is_err(),
            "{bad}"
        );
    }
    assert!(load(
        data.path(),
        "ventes:devis",
        Some(&data.path().join("config.json").display().to_string())
    )
    .is_err());
    assert!(load(data.path(), "..:devis", None).is_err());

    // Updated from the same place, never replaced by another of that name.
    installed(data.path(), source.path()).await;
    let other = tempfile::tempdir().unwrap();
    sample(other.path());
    let refused = install(data.path(), &other.path().display().to_string())
        .await
        .unwrap_err();
    assert!(refused.contains("déjà installé"), "{refused}");

    remove(data.path(), "ventes").unwrap();
    assert!(list(data.path()).is_empty() && remove(data.path(), "../x").is_err());
}

#[tokio::test]
async fn the_open_format_replaces_only_its_own_names() {
    let (data, source) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    write(
        source.path(),
        &[
            (
                "plugin.json",
                r#"{"$schema": "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json", "name": "base"}"#,
            ),
            ("bin/run.py", ""),
            (
                "mcp.json",
                r#"{"mcpServers": {"base": {"type": "stdio", "command": "./bin/run.py", "args": ["${PLUGIN_DATA}/x", "${HOME}"], "cwd": "./bin"},
                                 "dehors": {"type": "stdio", "command": "./../../run.py"}}}"#,
            ),
        ],
    );
    let plugin = installed(data.path(), source.path()).await;
    assert_eq!(plugin.servers.len(), 1, "{plugin:?}");
    let mut cfg = Config {
        plugins: vec![PluginSettings {
            name: "base".into(),
            enabled: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(apply(&mut cfg, data.path()).is_empty());
    let server = &cfg.tools.mcp_servers[0];
    assert_eq!(
        (server.name.as_str(), server.args[1].as_str()),
        ("base", "${HOME}")
    );
    assert!(
        Path::new(&server.command).is_file()
            && server.cwd.replace('\\', "/").ends_with("base/./bin"),
        "{server:?}"
    );
}

#[tokio::test]
async fn a_catalogue_offers_its_plugins_and_an_empty_folder_is_refused() {
    let (data, source) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    assert!(install(data.path(), &source.path().display().to_string())
        .await
        .is_err());
    let listed = r#"{"plugins": [
            {"name": "ici", "source": "./plugins/ventes"},
            {"name": "ailleurs", "source": {"source": "git-subdir", "url": "https://github.com/a/b.git", "path": "plugins/x", "ref": "main"}},
            {"name": "piege", "source": {"source": "url", "url": "ext::sh -c x"}}]}"#;
    write(
        source.path(),
        &[
            (".claude-plugin/marketplace.json", listed),
            ("skills/pdf/SKILL.md", SKILL),
        ],
    );
    sample(&source.path().join("plugins/ventes"));
    let Installed::Choose(found) = install(data.path(), &source.path().display().to_string())
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(
        found
            .iter()
            .map(|found| found.name.as_str())
            .collect::<Vec<_>>(),
        ["ventes", "pdf", "ailleurs"]
    );
    assert_eq!(
        found[2].source,
        "https://github.com/a/b/tree/main/plugins/x"
    );
    let Installed::Plugin(plugin) = install(data.path(), &found[1].source).await.unwrap() else {
        panic!()
    };
    assert_eq!((plugin.name.as_str(), plugin.skills.len()), ("pdf", 1));
    // Nothing left behind.
    let left: Vec<_> = std::fs::read_dir(root(data.path()))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(left.len(), 2, "{left:?}");
}

/// Real repositories: the open format, Claude Code's, and a list of skills.
#[tokio::test]
#[ignore = "requires network access"]
async fn live_public_repositories_install() {
    let data = tempfile::tempdir().unwrap();
    for source in [
        "anthropics/skills",
        "anthropics/claude-code",
        "openai/plugins",
    ] {
        let started = std::time::Instant::now();
        let Installed::Choose(found) = install(data.path(), source).await.unwrap() else {
            panic!("{source}")
        };
        println!(
            "{source} : {}",
            found
                .iter()
                .map(|found| found.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let Installed::Plugin(plugin) = install(data.path(), &found[0].source).await.unwrap()
        else {
            panic!("{}", found[0].source)
        };
        println!(
            "{} ({:?}) : {:?} {:?} {:?} {:?}",
            plugin.name,
            started.elapsed(),
            plugin.skills.len(),
            plugin.servers,
            plugin.variables,
            plugin.ignored
        );
    }
}

#[test]
fn sources_are_folders_or_https_repositories() {
    let git = |url: &str, branch: Option<&str>, folder: &str| {
        Ok(Source::Git {
            url: url.into(),
            branch: branch.map(str::to_string),
            folder: folder.into(),
        })
    };
    assert_eq!(parse_source("a/b"), git("https://github.com/a/b", None, ""));
    assert_eq!(
        parse_source("a/b#plugins/x"),
        git("https://github.com/a/b", None, "plugins/x")
    );
    assert_eq!(
        parse_source("https://github.com/a/b/tree/main/plugins/x/"),
        git("https://github.com/a/b", Some("main"), "plugins/x")
    );
    assert_eq!(
        parse_source("https://git.example.com/g/a/b.git"),
        git("https://git.example.com/g/a/b.git", None, "")
    );
    for bad in [
        "",
        "a",
        "--upload-pack=x/y z",
        "http://github.com/a/b",
        "ssh://git@h/a",
        "ext::sh -c x",
        "https://u:p@h.fr/a/b",
        "https://h.fr/a/b/tree/-x",
        "file:///etc",
        "https://h.fr",
    ] {
        assert!(parse_source(bad).is_err(), "{bad}");
    }
    // Refused as a network path, before any access.
    assert!(parse_source("~///hote.invalid/partage")
        .is_err_and(|error| cfg!(not(windows)) || error.contains("réseau")));
    assert_eq!(
        inside(&std::env::temp_dir(), r"\\hote.invalid\partage"),
        None
    );
    assert_eq!(joined("a/b#x", "x", "#y"), "a/b#x/y");
    assert_eq!(
        joined("https://github.com/a/b/tree/main/x", "x", "#y"),
        "https://github.com/a/b/tree/main/x/y"
    );
}

#[test]
fn placeholders_keep_what_is_unknown() {
    let mut missing = Vec::new();
    let value = |name: &str| (name == "A").then(|| "${B}".to_string());
    assert_eq!(
        expand("x${A}-${B}-${C:-d}-${", &value, &mut missing),
        "x${B}-${B}-d-${"
    );
    assert_eq!(missing, ["B"]);
}
