//! What happened in earlier runs, one line of JSON each in `runs.jsonl`, so the person can see whether a flow that runs
//! by itself still works and what it costs.

use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

const FILE: &str = "runs.jsonl";

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Run {
    /// The flow's file.
    pub flow: PathBuf,
    /// Which agent of the flow.
    pub agent: String,
    /// "you", "schedule", or an agent outside 9Flow.
    pub by: String,
    pub started: DateTime<Local>,
    pub seconds: u64,
    /// `None` if it worked.
    pub error: Option<String>,
    pub report: Option<PathBuf>,
    pub calls: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    /// Which version of the flow ran, see `Flow::version`.
    pub version: u64,
}

pub fn add(home: &Path, run: &Run) -> Result<(), String> {
    let line = serde_json::to_string(run).map_err(|e| e.to_string())? + "\n";
    let file = std::fs::OpenOptions::new().create(true).append(true).open(home.join(FILE));
    file.and_then(|mut f| f.write_all(line.as_bytes())).map_err(|e| format!("{FILE}: {e}"))
}

/// Oldest first. A line that cannot be read, such as half of one after a crash, is left out.
pub fn load(home: &Path) -> Vec<Run> {
    let text = std::fs::read_to_string(home.join(FILE)).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// For people, about the last runs of one flow.
pub fn summary(runs: &[&Run]) -> Option<String> {
    let last = runs.last()?;
    let recent = &runs[runs.len().saturating_sub(10)..];
    let good = recent.iter().filter(|r| r.error.is_none()).count();
    let how = if last.error.is_none() { "worked" } else { "failed" };
    let when = last.started.format("%d %b %H:%M");
    Some(format!(
        "Last run {when} {how}, {} s, {} tokens. {good} of the last {} worked.",
        last.seconds,
        last.tokens_in + last.tokens_out,
        recent.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_line_does_not_hide_the_other_runs() {
        let home = std::env::temp_dir().join(format!("9flow-history-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let run = Run {
            flow: "a.toml".into(),
            agent: "9Flow".into(),
            by: "schedule".into(),
            started: Local::now(),
            seconds: 4,
            error: None,
            report: None,
            calls: 0,
            tokens_in: 0,
            tokens_out: 0,
            version: 7,
        };
        add(&home, &run).unwrap();
        std::fs::OpenOptions::new().append(true).open(home.join(FILE)).unwrap().write_all(b"{\"flow\":\n").unwrap();
        add(&home, &Run { error: Some("gone".into()), ..run.clone() }).unwrap();
        let runs = load(&home);
        assert_eq!((runs.len(), &runs[0]), (2, &run));
        let words = summary(&runs.iter().collect::<Vec<_>>()).unwrap();
        assert!(words.contains("failed") && words.contains("1 of the last 2"), "{words}");
        std::fs::remove_dir_all(home).unwrap();
    }
}
