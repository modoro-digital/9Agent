//! What the person chose for the whole app, in `settings.toml`: flows that run by themselves need it after a restart.
//! The API keys are not here; see `keychain.rs`.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::providers::Provider;

const FILE: &str = "settings.toml";

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// `None` until the person chooses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    /// Works where the limit of the first is reached. `None` for nobody.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<Provider>,
    /// Where these two were kept before there were more than two providers. Only read.
    #[serde(skip_serializing)]
    claude_model: String,
    #[serde(skip_serializing)]
    gpt_model: String,
    /// Lets the computer fall asleep while a flow runs.
    pub let_sleep: bool,
    /// Agents outside 9Flow may come in without a question.
    pub agents_always: bool,
    /// They may also put a flow they have tested on a schedule.
    pub agents_schedule: bool,
    /// Pages do not load known ads and trackers. See `blocklist.rs`.
    pub block_ads: bool,
    /// Seconds between two pages agents open on one site. `None` for the usual one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_gap: Option<u32>,
    /// After how many days a run is forgotten, with its pictures. 0 for never, `None` for the usual time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_runs: Option<u32>,
    /// The code of the language of the window, or "computer" for that of the computer. `None` for English.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub chat: ChatMode,
    /// Of the chat at the right side, in points. `None` for the usual width.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_width: Option<u32>,
    /// The chosen model of each provider, where the person chose one.
    pub models: BTreeMap<Provider, String>,
}

/// Where the chat is when it is open.
#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatMode {
    /// A window over the page.
    #[default]
    Float,
    /// A bar that takes its room from the page.
    Right,
    /// In a window of its own. See `chat_window.rs`.
    #[serde(alias = "full")]
    Window,
}

impl Settings {
    /// Empty if none is chosen and there is no usual one.
    pub fn model(&self, provider: Provider) -> String {
        self.models.get(&provider).map(String::as_str).or(provider.usual_model()).unwrap_or_default().to_owned()
    }

    pub fn choose_model(&mut self, provider: Provider, id: &str) {
        if provider.usual_model() == Some(id) {
            self.models.remove(&provider);
        } else {
            self.models.insert(provider, id.to_owned());
        }
    }

    fn move_old_models(mut self) -> Self {
        let old = [(Provider::Claude, &mut self.claude_model), (Provider::Codex, &mut self.gpt_model)];
        let old = old.map(|(provider, id)| (provider, std::mem::take(id)));
        for (provider, id) in old {
            if !id.is_empty() && !self.models.contains_key(&provider) {
                self.choose_model(provider, &id);
            }
        }
        self
    }

    pub fn page_gap(&self) -> u32 {
        self.page_gap.unwrap_or(1)
    }

    pub fn keep_runs(&self) -> u32 {
        self.keep_runs.unwrap_or(30)
    }
}

pub fn load(home: &Path) -> Result<Settings, String> {
    match std::fs::read_to_string(home.join(FILE)) {
        Ok(text) => toml::from_str(&text).map(Settings::move_old_models).map_err(|e| format!("{FILE}: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(format!("{FILE}: {e}")),
    }
}

pub fn save(home: &Path, settings: &Settings) -> Result<(), String> {
    let text = toml::to_string(settings).map_err(|e| e.to_string())?;
    std::fs::write(home.join(FILE), text).map_err(|e| format!("{FILE}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_chosen_before_there_were_more_providers_stays_chosen() {
        let home = std::env::temp_dir().join(format!("9flow-settings-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let old = "provider = \"gpt\"\nclaude_model = \"claude-opus-5-6\"\ngpt_model = \"gpt-x\"\nlet_sleep = true\n";
        std::fs::write(home.join(FILE), old).unwrap();
        let mut settings = load(&home).unwrap();
        assert_eq!((settings.provider, settings.model(Provider::Codex).as_str()), (Some(Provider::Codex), "gpt-x"));
        assert_eq!(settings.models.len(), 1, "the usual one is not a choice, so it can change with 9Flow");
        settings.choose_model(Provider::OpenRouter, "a/b");
        save(&home, &settings).unwrap();
        let again = load(&home);
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(again.unwrap(), settings);
    }
}
