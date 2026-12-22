//! The models a sub-agent may run on: the local one, and those of the
//! connections of the user. The model of the conversation picks among them.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::commands::{fetch_models, ApiProbe};
use crate::config::{ApiProfile, Config, ModelProvider};

/// A service that publishes more is a reseller: hundreds of models, at any
/// price. Only the one the user chose there is offered.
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
    /// How it is described: connection, window, price.
    about: String,
}

impl Choice {
    /// Settings of a run on this model.
    pub fn apply(&self, cfg: &mut Config) {
        let Some(id) = &self.profile else {
            cfg.model.provider = ModelProvider::Local;
            return;
        };
        cfg.model.provider = ModelProvider::Api;
        cfg.model.active_profile = id.clone();
        if let Some(profile) = cfg.model.profiles.iter_mut().find(|profile| profile.id == *id) {
            // Set by the user for their own model: another may not read images.
            profile.vision &= profile.model == self.model;
            profile.model = self.model.clone();
            profile.context_window = self.window;
        }
    }
}

/// Models of a service, asked once and then kept: the list is part of what is
/// sent at each step, and a change would cost the prompt cache.
async fn published(profile: &ApiProfile, http: &reqwest::Client) -> Option<ApiProbe> {
    type Known = HashMap<String, (Instant, Option<ApiProbe>)>;
    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
    let lock = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let id = format!("{}\n{}\n{:?}", profile.base_url, profile.api_key, profile.headers);
    if let Some((at, probe)) = lock().get_or_insert_with(Known::new).get(&id) {
        if probe.is_some() || at.elapsed() < RETRY_AFTER {
            return probe.clone();
        }
    }
    let probe = fetch_models(http, &profile.base_url, &profile.api_key, &profile.headers, PROBE_TIMEOUT).await.ok();
    lock().get_or_insert_with(Known::new).insert(id, (Instant::now(), probe.clone()));
    probe
}

/// Every model a sub-agent of this run may use. Empty when there is nothing to
/// choose: the only one is that of the conversation.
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
        .filter(|profile| !profile.base_url.is_empty() && (!stays || profile.is_local()))
        .collect();
    let probes = futures_util::future::join_all(profiles.iter().map(|profile| published(profile, http))).await;

    let mut found = Vec::new();
    // Its server must be on, or start by itself: a sub-agent does not start it.
    let served = cfg.server.auto_start || cfg.model.provider == ModelProvider::Local;
    if let Some(path) = cfg.model_path.as_deref().filter(|path| served && Path::new(path).is_file()) {
        let name = Path::new(path).file_stem().unwrap_or_default().to_string_lossy().to_string();
        found.push(Choice {
            key: name.clone(),
            profile: None,
            model: name,
            window: cfg.server.ctx,
            about: "sur cet ordinateur, gratuit".into(),
        });
    }
    for (profile, probe) in profiles.into_iter().zip(probes) {
        found.extend(of_service(profile, probe, &crate::usage::prices(data_dir, &profile.id)));
    }
    // The same name through two connections: each says which one it goes through.
    let names: Vec<String> = found.iter().map(|choice| choice.key.clone()).collect();
    for choice in &mut found {
        if names.iter().filter(|name| **name == choice.key).count() > 1 {
            let place = choice.profile.as_deref().and_then(|id| cfg.model.profiles.iter().find(|p| p.id == id));
            choice.key = format!("{} ({})", choice.key, place.map_or("local", |profile| profile.name.as_str()));
        }
    }
    let mut keys = std::collections::HashSet::new();
    found.retain(|choice| keys.insert(choice.key.clone()));
    if found.len() < 2 {
        found.clear();
    }
    found
}

fn of_service(
    profile: &ApiProfile,
    probe: Option<ApiProbe>,
    prices: &std::collections::BTreeMap<String, String>,
) -> Vec<Choice> {
    // A server of this computer that does not answer is not running.
    if probe.is_none() && profile.is_local() {
        return Vec::new();
    }
    let probe = probe.unwrap_or_default();
    let mut models = probe.models;
    if models.len() > MAX_PER_SERVICE {
        models.clear();
    }
    if !profile.model.is_empty() && !models.contains(&profile.model) {
        models.insert(0, profile.model.clone());
    }
    models
        .into_iter()
        .map(|model| {
            let served = probe.context_windows.get(&model).map(|&window| window.min(2_000_000) as u32);
            // The window the user set holds for the model they set it for, unless
            // the server of this computer was started with less.
            let window = match served {
                Some(served) if model != profile.model => served,
                Some(served) if profile.is_local() => served.min(profile.context_window),
                _ => profile.context_window,
            };
            let price = prices.get(&model).map(|price| format!(", {price}")).unwrap_or_default();
            Choice {
                key: model.clone(),
                profile: Some(profile.id.clone()),
                about: format!("{}, contexte {window}{price}", profile.name),
                model,
                window,
            }
        })
        .collect()
}

/// Adds the choice of the model to the definition of `delegate`.
pub(super) fn describe(definitions: &mut [Value], choices: &[Choice], current: &str) {
    let Some(tool) = definitions.iter_mut().find(|tool| tool["function"]["name"] == "delegate") else {
        return;
    };
    if choices.is_empty() {
        return;
    }
    let list: Vec<String> = choices.iter().map(|choice| format!("- {} : {}", choice.key, choice.about)).collect();
    let keys: Vec<&str> = choices.iter().map(|choice| choice.key.as_str()).collect();
    tool["function"]["parameters"]["properties"]["model"] = json!({
        "type": "string",
        "enum": keys,
        "description": format!(
            "Modèle du sous-agent, à choisir selon la mission : un petit modèle rapide pour chercher, lire ou trier ; un plus fort pour un raisonnement difficile. Sans model : {current}, celui de cette conversation.\n{}",
            list.join("\n")
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
            context_windows: [("petit".to_string(), 32_000), ("grand".to_string(), 1_000_000)].into(),
            models,
            ..Default::default()
        };
        let prices = [("petit".to_string(), "1 €".to_string())].into();
        let found = of_service(&connection, Some(probe(vec!["petit".into(), "grand".into()])), &prices);
        // The window of the user's own model stays the one they set.
        let seen: Vec<_> = found.iter().map(|choice| (choice.key.as_str(), choice.window)).collect();
        assert_eq!(seen, [("petit", 32_000), ("grand", 64_000)]);
        assert_eq!(found[0].about, "Service a, contexte 32000, 1 €");

        let many = (0..=MAX_PER_SERVICE).map(|index| format!("m{index}")).collect();
        let found = of_service(&connection, Some(probe(many)), &prices);
        assert_eq!(found.iter().map(|choice| choice.key.as_str()).collect::<Vec<_>>(), ["grand"]);

        // Not answering: a remote service still has its model, a server here is off.
        assert_eq!(of_service(&connection, None, &prices).len(), 1);
        let here = ApiProfile { base_url: "http://127.0.0.1:9/v1".into(), ..connection };
        assert!(of_service(&here, None, &prices).is_empty());
    }

    #[tokio::test]
    async fn a_local_conversation_is_never_handed_to_a_service() {
        let dir = tempfile::tempdir().unwrap();
        let gguf = dir.path().join("maison.gguf");
        std::fs::write(&gguf, "x").unwrap();
        let mut cfg = Config { model_path: Some(gguf.to_string_lossy().to_string()), ..Default::default() };
        cfg.model.profiles = vec![profile("a", "grand"), profile("b", "grand")];
        let http = reqwest::Client::new();
        let keys = |found: Vec<Choice>| found.into_iter().map(|choice| choice.key).collect::<Vec<_>>();
        cfg.model.provider = ModelProvider::Local;
        assert!(choices(&cfg, &http, dir.path()).await.is_empty());

        cfg.model.provider = ModelProvider::Api;
        cfg.model.active_profile = "a".into();
        let found = choices(&cfg, &http, dir.path()).await;
        cfg.model.profiles[1].vision = true;
        found[2].apply(&mut cfg);
        assert_eq!(cfg.model.active_profile, "b");
        assert!(cfg.model.profiles[1].vision);
        // What the user said of their model says nothing of another.
        Choice { model: "petit".into(), ..found[2].clone() }.apply(&mut cfg);
        assert!(!cfg.model.profiles[1].vision);
        found[0].apply(&mut cfg);
        assert_eq!(cfg.model.provider, ModelProvider::Local);
        // The same name twice says through which connection.
        assert_eq!(keys(found), ["maison", "grand (Service a)", "grand (Service b)"]);

        cfg.agent.subagents_enabled = false;
        cfg.model.provider = ModelProvider::Api;
        assert!(choices(&cfg, &http, dir.path()).await.is_empty());
    }
}
