//! Flow files: what the person wants done, in their own words. One `[[agent]]` per tab.
//!
//! Left out on purpose: schedules, branching and variables. The steps are prose for the model.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::motion::Motion;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flow {
    pub name: String,
    #[serde(default)]
    pub motion: Motion,
    #[serde(rename = "agent")]
    pub agents: Vec<AgentSpec>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSpec {
    pub name: String,
    /// Page the agent's tab opens first.
    pub start: String,
    pub steps: Vec<String>,
    /// Fixed tool calls that replace the model: a run with no API key and no cost.
    #[serde(default)]
    pub script: Vec<ScriptStep>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptStep {
    pub tool: String,
    /// Finds the element by its label, since element numbers change on every page.
    pub label: Option<String>,
    #[serde(default)]
    pub input: serde_json::Map<String, serde_json::Value>,
}

pub fn parse(text: &str) -> Result<Flow, String> {
    let flow: Flow = toml::from_str(text).map_err(|e| e.to_string())?;
    if flow.agents.is_empty() {
        return Err("a flow needs at least one [[agent]]".into());
    }
    flow.motion.check()?;
    for a in &flow.agents {
        crate::web_url(&a.start).map_err(|e| format!("agent \"{}\": {e}", a.name))?;
        if a.steps.is_empty() && a.script.is_empty() {
            return Err(format!("agent \"{}\" has no steps", a.name));
        }
    }
    Ok(flow)
}

/// Writes only the motion setting, so the person's comments and layout stay as they are.
pub fn save_motion(path: &Path, motion: Motion) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    std::fs::write(path, with_motion(&text, motion)?).map_err(|e| e.to_string())
}

fn with_motion(text: &str, motion: Motion) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let mut table = toml_edit::InlineTable::new();
    table.insert("style", motion.style.name().into());
    // Through text, or 1.2 would be written as 1.2000000476837158.
    table.insert("speed", format!("{:.1}", motion.speed).parse::<f64>().expect("a number").into());
    doc["motion"] = toml_edit::value(table);
    Ok(doc.to_string())
}

/// Every flow in `dir`, with broken files kept as errors so the UI can show them.
pub fn load_dir(dir: &Path) -> Vec<(PathBuf, Result<Flow, String>)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut paths: Vec<_> =
        entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "toml")).collect();
    paths.sort();
    paths
        .into_iter()
        .map(|p| {
            let flow = std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| parse(&t));
            (p, flow)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_flows_are_valid() {
        let flows = load_dir(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/flows")));
        assert!(!flows.is_empty());
        for (path, flow) in flows {
            assert!(flow.is_ok(), "{}: {flow:?}", path.display());
        }
    }

    #[test]
    fn a_flow_cannot_open_local_files() {
        let text = "name='x'\n[[agent]]\nname='a'\nstart='file:///etc/passwd'\nsteps=['read it']";
        assert!(parse(text).unwrap_err().contains("http"));
    }

    #[test]
    fn saving_the_motion_keeps_the_rest_of_the_file() {
        use crate::motion::Style;
        let agent = "[[agent]]\nname = 'a' # mine\nstart = 'https://a.com'\nsteps = ['x']\n";
        let motion = Motion { style: Style::Fast, speed: 1.2 };
        for before in ["", "motion = { speed = 3 }\n", "[motion]\nstyle = 'natural'\n"] {
            let text = with_motion(&format!("# Note\nname = 'x'\n{before}\n{agent}"), motion).unwrap();
            assert_eq!(parse(&text).unwrap().motion, motion, "{text}");
            assert!(text.starts_with("# Note\nname = 'x'\n") && text.ends_with(agent), "{text}");
        }
        assert!(parse(&format!("name = 'x'\nmotion = {{ speed = 0 }}\n{agent}")).is_err());
    }

    #[test]
    fn a_misspelt_key_is_an_error_not_a_silent_skip() {
        let text = "name='x'\n[[agent]]\nname='a'\nstart='https://a.com'\nstep=['typo']";
        assert!(parse(text).is_err());
    }
}
