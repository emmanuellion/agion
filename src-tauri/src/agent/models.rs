//! The models a sub-agent may run on: the local one, and those of the
//! connections of the user. The model of the conversation picks among them.

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::commands::{fetch_models, ApiProbe};
use crate::config::{
    ApiProfile, Config, CustomAgent, ModelProvider, SubagentModel, LOCAL_CONNECTION,
};
use crate::llm::LlmError;

/// A service that publishes more is a reseller: hundreds of models, at any
/// price. Only the one the user chose there is offered, and those they allow in
/// the settings. The interface holds the same number.
const MAX_PER_SERVICE: usize = 30;
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// A service that did not answer is asked again after this.
const RETRY_AFTER: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Choice {
    /// What the model writes to pick it.
    pub key: String,
    /// Connection it goes through; None for the local model.
    profile: Option<String>,
    model: String,
    window: u32,
    text_only: bool,
    messages_api: bool,
    responses_api: bool,
    /// How it is described: connection, window, price.
    about: String,
}

impl Choice {
    /// Whether it is that model of that connection, as the settings name them.
    pub fn is(&self, profile: &str, model: &str) -> bool {
        match &self.profile {
            Some(id) => id == profile && self.model == model,
            // Its file is the whole path there.
            None => profile == LOCAL_CONNECTION,
        }
    }

    /// Settings of a run on this model.
    pub fn apply(&self, cfg: &mut Config) {
        let Some(id) = &self.profile else {
            cfg.model.provider = ModelProvider::Local;
            return;
        };
        cfg.model.provider = ModelProvider::Api;
        cfg.model.active_profile = id.clone();
        if let Some(profile) = cfg
            .model
            .profiles
            .iter_mut()
            .find(|profile| profile.id == *id)
        {
            profile.model = self.model.clone();
            profile.context_window = self.window;
            profile.text_only = self.text_only;
            profile.messages_api = self.messages_api;
            profile.responses_api = self.responses_api;
        }
    }
}

/// What the user said of a model for the sub-agents, if anything.
fn ruled(rules: &[SubagentModel], profile: &str, model: &str) -> Option<bool> {
    rules
        .iter()
        .find(|rule| rule.profile == profile && rule.model == model)
        .map(|rule| rule.allowed)
}

/// Whether a sub-agent may run on the model of the conversation, which it takes
/// when none is named.
pub(super) fn current_allowed(cfg: &Config) -> bool {
    let (profile, model) = match (cfg.model.provider, cfg.model.active()) {
        // It holds whole conversations, and the settings offer it to no sub-agent.
        (ModelProvider::Api, Some(active)) if active.program().is_some() => return false,
        (ModelProvider::Api, Some(active)) => (active.id.as_str(), active.model.as_str()),
        _ => (
            LOCAL_CONNECTION,
            cfg.model_path.as_deref().unwrap_or_default(),
        ),
    };
    ruled(&cfg.agent.subagent_models, profile, model) != Some(false)
}

type Known = HashMap<String, (Instant, Option<ApiProbe>)>;
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

/// The user refreshed a list: the services are asked again at the next message.
pub(crate) fn forget() {
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    SPENT.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// Models whose plan or credit is used up: until when they are left alone, and
/// what is said of them. By model: a service may still give its free ones.
static SPENT: Mutex<BTreeMap<String, (Instant, String)>> = Mutex::new(BTreeMap::new());
/// The user may pay or change plan meanwhile: asked again after this at most.
const SPENT_FOR: Duration = Duration::from_secs(3600);
/// Same, when the service does not say when it comes back.
const SPENT_UNKNOWN: Duration = Duration::from_secs(600);

/// A service with its key: another address or another key is another account.
fn account(profile: &ApiProfile) -> String {
    format!(
        "{}\n{}\n{:?}",
        profile.base_url, profile.api_key, profile.headers
    )
}

/// The connection of a choice; None for the local model.
fn connection<'c>(cfg: &'c Config, choice: &Choice) -> Option<&'c ApiProfile> {
    let id = choice.profile.as_deref()?;
    cfg.model.profiles.iter().find(|profile| profile.id == id)
}

fn spent_key(cfg: &Config, choice: &Choice) -> Option<String> {
    let profile = connection(cfg, choice)?;
    Some(format!("{}\n{}", account(profile), choice.model))
}

/// Keeps in mind that a model is used up, and gives what to say of it.
pub(super) fn note_spent(cfg: &Config, choice: &Choice, error: &LlmError) -> String {
    let back = error.back_at();
    let name = connection(cfg, choice).map_or("", |profile| profile.name.as_str());
    let said = match back {
        Some(end) => format!(
            "{} est épuisé chez {name}, retour {}",
            choice.model,
            super::moment(end)
        ),
        None => format!("{} est épuisé chez {name} : {error}", choice.model),
    };
    let wait = back.map_or(SPENT_UNKNOWN, |end| {
        let left = end.saturating_sub(crate::sessions::now_ms() / 1000);
        Duration::from_secs(left.max(0) as u64).min(SPENT_FOR)
    });
    if let Some(key) = spent_key(cfg, choice) {
        SPENT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, (Instant::now() + wait, said.clone()));
    }
    said
}

/// What is said of a model known to be used up.
pub(super) fn spent(cfg: &Config, choice: &Choice) -> Option<String> {
    let key = spent_key(cfg, choice)?;
    let spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
    let (until, said) = spent.get(&key)?;
    (Instant::now() < *until).then(|| said.clone())
}

/// The models other than `choice` that are not known to be used up.
pub(super) fn free<'c>(cfg: &Config, choices: &'c [Choice], choice: &Choice) -> Vec<&'c Choice> {
    choices
        .iter()
        .filter(|other| other.key != choice.key && spent(cfg, other).is_none())
        .collect()
}

/// The same model through another service: one writes `deepseek/deepseek-flash`,
/// the other `deepseek-flash`.
pub(super) fn elsewhere<'c>(
    cfg: &Config,
    choices: &'c [Choice],
    choice: &Choice,
) -> Option<&'c Choice> {
    let name = |choice: &Choice| {
        let model = choice.model.rsplit('/').next().unwrap_or_default();
        model.to_lowercase()
    };
    free(cfg, choices, choice)
        .into_iter()
        .find(|other| other.profile.is_some() && name(other) == name(choice))
}

/// Models of a service, asked once and then kept: the list is part of what is
/// sent at each step, and a change would cost the prompt cache.
async fn published(profile: &ApiProfile, http: &reqwest::Client) -> Option<ApiProbe> {
    let lock = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let id = account(profile);
    if let Some((at, probe)) = lock().get_or_insert_with(Known::new).get(&id) {
        if probe.is_some() || at.elapsed() < RETRY_AFTER {
            return probe.clone();
        }
    }
    let probe = fetch_models(
        http,
        &profile.base_url,
        &profile.api_key,
        &profile.headers,
        PROBE_TIMEOUT,
    )
    .await
    .ok();
    lock()
        .get_or_insert_with(Known::new)
        .insert(id, (Instant::now(), probe.clone()));
    probe
}

/// Every model a sub-agent of this run may use. Empty when there is nothing to
/// choose: the only one is that of the conversation, or the user allows none.
pub(super) async fn choices(cfg: &Config, http: &reqwest::Client, data_dir: &Path) -> Vec<Choice> {
    if !cfg.agent.subagents_enabled {
        return Vec::new();
    }
    // A conversation held on this computer stays on it: a sub-agent must not
    // send it to a service.
    let stays = cfg.local_model();
    let profiles: Vec<&ApiProfile> = cfg
        .model
        .profiles
        .iter()
        // Such an agent holds a whole conversation, not the calls of another one.
        .filter(|profile| {
            !profile.base_url.is_empty()
                && profile.program().is_none()
                && (!stays || profile.is_local())
        })
        .collect();
    let probes =
        futures_util::future::join_all(profiles.iter().map(|profile| published(profile, http)))
            .await;

    let mut found = Vec::new();
    // Its server must be on, or start by itself: a sub-agent does not start it.
    let rules = &cfg.agent.subagent_models;
    let served = cfg.server.auto_start || cfg.model.provider == ModelProvider::Local;
    if let Some(path) = cfg.model_path.as_deref().filter(|path| {
        served && ruled(rules, LOCAL_CONNECTION, path) != Some(false) && Path::new(path).is_file()
    }) {
        let name = Path::new(path)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        found.push(Choice {
            key: name.clone(),
            profile: None,
            model: name,
            window: cfg.server.ctx,
            text_only: false,
            messages_api: false,
            responses_api: false,
            about: "sur cet ordinateur, gratuit".into(),
        });
    }
    for (profile, probe) in profiles.into_iter().zip(probes) {
        found.extend(of_service(
            profile,
            probe,
            &crate::usage::prices(data_dir, &profile.id),
            rules,
        ));
    }
    // The same name through two connections: each says which one it goes through.
    let names: Vec<String> = found.iter().map(|choice| choice.key.clone()).collect();
    for choice in &mut found {
        if names.iter().filter(|name| **name == choice.key).count() > 1 {
            let place = connection(cfg, choice);
            choice.key = format!(
                "{} ({})",
                choice.key,
                place.map_or("local", |profile| profile.name.as_str())
            );
        }
    }
    let mut keys = std::collections::HashSet::new();
    found.retain(|choice| keys.insert(choice.key.clone()));
    if found.len() < 2 && current_allowed(cfg) {
        found.clear();
    }
    found
}

fn of_service(
    profile: &ApiProfile,
    probe: Option<ApiProbe>,
    prices: &BTreeMap<String, String>,
    rules: &[SubagentModel],
) -> Vec<Choice> {
    // A server of this computer that does not answer is not running.
    if probe.is_none() && profile.is_local() {
        return Vec::new();
    }
    let answered = probe.is_some();
    let probe = probe.unwrap_or_default();
    let mut models = probe.models;
    if !answered {
        // Not answering for now: what the user allowed there is still known.
        models.extend(
            rules
                .iter()
                .filter(|rule| rule.allowed && rule.profile == profile.id)
                .map(|rule| rule.model.clone()),
        );
    }
    // Named by the user at a provider that does not list them.
    models.extend(
        profile
            .models
            .iter()
            .flatten()
            .map(|model| model.name.clone()),
    );
    if !profile.model.is_empty() && !models.contains(&profile.model) {
        models.insert(0, profile.model.clone());
    }
    let mut seen = std::collections::HashSet::new();
    models.retain(|model| seen.insert(model.clone()));
    let reseller = models.len() > MAX_PER_SERVICE;
    models.retain(|model| {
        ruled(rules, &profile.id, model).unwrap_or(!reseller || *model == profile.model)
    });
    models
        .into_iter()
        .map(|model| {
            let own = model == profile.model;
            let set = profile
                .models
                .iter()
                .flatten()
                .find(|set| set.name == model);
            let served = probe
                .context_windows
                .get(&model)
                .map(|&window| window.min(2_000_000) as u32);
            // The window the user set holds for the model they set it for, unless
            // the server of this computer was started with less.
            let window = match served {
                _ if set.is_some() => set.map_or(0, |set| set.context_window),
                Some(served) if !own => served,
                Some(served) if profile.is_local() => served.min(profile.context_window),
                _ => profile.context_window,
            };
            let price = prices
                .get(&model)
                .map(|price| format!(", {price}"))
                .unwrap_or_default();
            Choice {
                key: model.clone(),
                profile: Some(profile.id.clone()),
                about: format!("{}, contexte {window}{price}", profile.name),
                text_only: own && profile.text_only || probe.text_only.contains(&model),
                messages_api: own && profile.messages_api || probe.messages_only.contains(&model),
                responses_api: own && profile.responses_api
                    || probe.responses_only.contains(&model),
                model,
                window,
            }
        })
        .collect()
}

/// Adds the choice of the model to the definition of `delegate`. `current` is
/// the model of the conversation, None when the user keeps it from sub-agents.
pub(super) fn describe(definitions: &mut [Value], choices: &[Choice], current: Option<&str>) {
    let Some(tool) = definitions
        .iter_mut()
        .find(|tool| tool["function"]["name"] == "delegate")
    else {
        return;
    };
    if choices.is_empty() {
        return;
    }
    let list: Vec<String> = choices
        .iter()
        .map(|choice| format!("- {} : {}", choice.key, choice.about))
        .collect();
    let keys: Vec<&str> = choices.iter().map(|choice| choice.key.as_str()).collect();
    let default = match current {
        Some(current) => format!("Sans model : {current}, celui de cette conversation."),
        None => {
            // Left out, the sub-agent would take the model kept from it.
            if let Some(required) = tool["function"]["parameters"]["required"].as_array_mut() {
                required.push(json!("model"));
            }
            "Obligatoire : l'utilisateur exclut des sous-agents le modèle de cette conversation."
                .into()
        }
    };
    tool["function"]["parameters"]["properties"]["model"] = json!({
        "type": "string",
        "enum": keys,
        "description": format!(
            "Modèle du sous-agent, à choisir selon la mission : un petit modèle rapide pour chercher, lire ou trier ; un plus fort pour un raisonnement difficile. Si l'utilisateur demande de confier le travail à un modèle ou à un service, prends celui-là, avec write: true s'il doit agir, puis relis ce qu'il rend ; s'il n'est pas dans la liste, dis-le. {default}\n{}",
            list.join("\n")
        )
    });
}

/// Adds the sub-agents the user wrote to the definition of `delegate`.
pub(super) fn describe_agents(definitions: &mut [Value], agents: &[CustomAgent]) {
    let agents: Vec<&CustomAgent> = agents
        .iter()
        .filter(|agent| !agent.name.trim().is_empty())
        .collect();
    let Some(tool) = definitions
        .iter_mut()
        .find(|tool| tool["function"]["name"] == "delegate")
        .filter(|_| !agents.is_empty())
    else {
        return;
    };
    let parameters = &mut tool["function"]["parameters"];
    // The agent may set the model itself: `take_role` fills it in before the check.
    let list: Vec<String> = agents
        .iter()
        .map(|agent| format!("- {} : {}", agent.name.trim(), agent.description.trim()))
        .collect();
    let names: Vec<&str> = agents.iter().map(|agent| agent.name.trim()).collect();
    parameters["properties"]["agent"] = json!({
        "type": "string",
        "enum": names,
        "description": format!(
            "Sous-agent préparé par l'utilisateur, avec son rôle, ses droits, et parfois son modèle et son effort, qui remplacent ceux de l'appel. Prends celui dont la description correspond à la mission.\n{}",
            list.join("\n")
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProviderModel;

    fn profile(id: &str, model: &str) -> ApiProfile {
        ApiProfile {
            id: id.into(),
            name: format!("Service {id}"),
            // Nothing answers there: the choice is the model of the connection.
            base_url: format!("http://{id}.invalid/v1"),
            model: model.into(),
            context_window: 64_000,
            ..Default::default()
        }
    }

    #[test]
    fn a_service_offers_its_models_unless_it_resells_hundreds() {
        let connection = profile("a", "grand");
        let probe = |models: Vec<String>| ApiProbe {
            context_windows: [
                ("petit".to_string(), 32_000),
                ("grand".to_string(), 1_000_000),
            ]
            .into(),
            models,
            ..Default::default()
        };
        let prices = [("petit".to_string(), "1 €".to_string())].into();
        let found = of_service(
            &connection,
            Some(probe(vec!["petit".into(), "grand".into()])),
            &prices,
            &[],
        );
        // The window of the user's own model stays the one they set.
        let seen: Vec<_> = found
            .iter()
            .map(|choice| (choice.key.as_str(), choice.window))
            .collect();
        assert_eq!(seen, [("petit", 32_000), ("grand", 64_000)]);
        assert_eq!(found[0].about, "Service a, contexte 32000, 1 €");

        let many = (0..=MAX_PER_SERVICE)
            .map(|index| format!("m{index}"))
            .collect();
        let found = of_service(&connection, Some(probe(many)), &prices, &[]);
        assert_eq!(
            found
                .iter()
                .map(|choice| choice.key.as_str())
                .collect::<Vec<_>>(),
            ["grand"]
        );

        // The user's word wins over both defaults, on that connection only.
        let rule = |profile: &str, model: &str, allowed| SubagentModel {
            profile: profile.into(),
            model: model.into(),
            allowed,
        };
        let rules = [
            rule("a", "m3", true),
            rule("a", "grand", false),
            rule("b", "m4", true),
        ];
        let many: Vec<String> = (0..=MAX_PER_SERVICE)
            .map(|index| format!("m{index}"))
            .collect();
        let keys = |probe| {
            of_service(&connection, probe, &prices, &rules)
                .into_iter()
                .map(|choice| choice.key)
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(Some(probe(many))), ["m3"]);
        assert_eq!(keys(None), ["m3"]);

        // A provider: all of its models, each with what was set for it or published.
        let picked = |name: &str| ProviderModel {
            name: name.into(),
            context_window: 9_000,
        };
        let provider = ApiProfile {
            models: Some(vec![picked("petit"), picked("cache")]),
            ..connection.clone()
        };
        let published = ApiProbe {
            messages_only: vec!["grand".into()],
            text_only: vec!["petit".into()],
            ..probe(vec!["petit".into(), "grand".into()])
        };
        let seen: Vec<_> = of_service(&provider, Some(published), &prices, &[])
            .into_iter()
            .map(|choice| {
                (
                    choice.key,
                    choice.window,
                    choice.text_only,
                    choice.messages_api,
                )
            })
            .collect();
        let expected = [
            ("petit", 9_000, true, false),
            ("grand", 64_000, false, true),
            ("cache", 9_000, false, false),
        ];
        assert_eq!(
            seen,
            expected.map(|(key, window, text_only, messages)| (
                key.to_string(),
                window,
                text_only,
                messages
            ))
        );

        // Not answering: a remote service still has its model, a server here is off.
        assert_eq!(of_service(&connection, None, &prices, &[]).len(), 1);
        let here = ApiProfile {
            base_url: "http://127.0.0.1:9/v1".into(),
            ..connection
        };
        assert!(of_service(&here, None, &prices, &[]).is_empty());
    }

    #[tokio::test]
    async fn a_local_conversation_is_never_handed_to_a_service() {
        let dir = tempfile::tempdir().unwrap();
        let gguf = dir.path().join("maison.gguf");
        std::fs::write(&gguf, "x").unwrap();
        let mut cfg = Config {
            model_path: Some(gguf.to_string_lossy().to_string()),
            ..Default::default()
        };
        cfg.model.profiles = vec![profile("a", "grand"), profile("b", "grand")];
        let http = reqwest::Client::new();
        let keys = |found: Vec<Choice>| {
            found
                .into_iter()
                .map(|choice| choice.key)
                .collect::<Vec<_>>()
        };
        cfg.model.provider = ModelProvider::Local;
        assert!(choices(&cfg, &http, dir.path()).await.is_empty());

        cfg.model.provider = ModelProvider::Api;
        cfg.model.active_profile = "a".into();
        cfg.model.profiles[1].text_only = true;
        let found = choices(&cfg, &http, dir.path()).await;
        found[2].apply(&mut cfg);
        assert_eq!(cfg.model.active_profile, "b");
        assert!(cfg.model.profiles[1].text_only);
        found[0].apply(&mut cfg);
        assert_eq!(cfg.model.provider, ModelProvider::Local);
        // The same name twice says through which connection.
        assert_eq!(
            keys(found),
            ["maison", "grand (Service a)", "grand (Service b)"]
        );

        cfg.agent.subagents_enabled = false;
        cfg.model.provider = ModelProvider::Api;
        assert!(choices(&cfg, &http, dir.path()).await.is_empty());
    }
}
