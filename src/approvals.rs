//! Which steps a flow may do without asking. The person decides, for any kind of step, in 9Agent's own window.
//!
//! Kept in `approvals.toml` beside the flows and not inside them, so a flow somebody else made never brings its own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "approvals.toml";

/// One button on one site.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub site: String,
    /// Its words, or those of the field where Enter sends something.
    pub button: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Approvals {
    pub never_ask: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<Step>,
}

impl Approvals {
    /// Exact words on the exact site, so that a changed page asks again.
    pub fn covers(&self, site: &str, button: &str) -> bool {
        self.never_ask || self.allow.iter().any(|s| s.site == site && s.button == button)
    }
}

/// By the flow's file.
type All = BTreeMap<PathBuf, Approvals>;

/// A file that cannot be read grants nothing.
pub fn load(home: &Path, flow: &Path) -> Approvals {
    let all = read(home).unwrap_or_else(|e| {
        eprintln!("{FILE}: {e}. Every flow will ask.");
        All::new()
    });
    key(flow).ok().and_then(|key| all.get(&key).cloned()).unwrap_or_default()
}

pub fn save(home: &Path, flow: &Path, approvals: &Approvals) -> Result<(), String> {
    // Stops here if the file is broken, instead of losing what it says about other flows.
    let mut all = read(home).map_err(|e| format!("{FILE}: {e}"))?;
    if *approvals == Approvals::default() {
        all.remove(&key(flow)?);
    } else {
        all.insert(key(flow)?, approvals.clone());
    }
    let text = toml::to_string(&all).map_err(|e| e.to_string())?;
    std::fs::write(home.join(FILE), text).map_err(|e| e.to_string())
}

fn key(flow: &Path) -> Result<PathBuf, String> {
    std::path::absolute(flow).map_err(|e| e.to_string())
}

fn read(home: &Path) -> Result<All, String> {
    match std::fs::read_to_string(home.join(FILE)) {
        Ok(text) => toml::from_str(&text).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(All::new()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yes_counts_for_one_flow_and_one_button() {
        let home = std::env::temp_dir().join(format!("9agent-approvals-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let (a, b) = (home.join("flows/a.toml"), home.join("flows/b.toml"));
        let buy = Step { site: "shop.com".into(), button: "Buy \"now\"".into() };
        save(&home, &a, &Approvals { never_ask: false, allow: vec![buy] }).unwrap();
        save(&home, &b, &Approvals { never_ask: true, allow: vec![] }).unwrap();
        let of_a = load(&home, &a);
        assert!(of_a.covers("shop.com", "Buy \"now\""));
        assert!(!of_a.covers("shop.com", "Buy all") && !of_a.covers("evil.com", "Buy \"now\""));
        assert!(load(&home, &b).covers("any.com", "Send"));
        assert_eq!(load(&home, &home.join("flows/new.toml")), Approvals::default());

        std::fs::write(home.join(FILE), "broken").unwrap();
        assert_eq!(load(&home, &b), Approvals::default(), "a broken file grants nothing");
        assert!(save(&home, &a, &Approvals::default()).is_err(), "and is not overwritten");
        std::fs::remove_dir_all(home).unwrap();
    }
}
