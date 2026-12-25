//! What the person chose for the whole app, in `settings.toml`: flows that run by themselves need it after a restart.
//! The API key is not here; see `keychain.rs`.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::agent::Provider;

const FILE: &str = "settings.toml";

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// `None` until the person chooses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    /// Empty means the usual one.
    pub claude_model: String,
    pub gpt_model: String,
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
}

impl Settings {
    pub fn page_gap(&self) -> u32 {
        self.page_gap.unwrap_or(1)
    }
}

pub fn load(home: &Path) -> Result<Settings, String> {
    match std::fs::read_to_string(home.join(FILE)) {
        Ok(text) => toml::from_str(&text).map_err(|e| format!("{FILE}: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(format!("{FILE}: {e}")),
    }
}

pub fn save(home: &Path, settings: &Settings) -> Result<(), String> {
    let text = toml::to_string(settings).map_err(|e| e.to_string())?;
    std::fs::write(home.join(FILE), text).map_err(|e| format!("{FILE}: {e}"))
}
