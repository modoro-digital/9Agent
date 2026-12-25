//! What happened in earlier runs, one line of JSON each in `runs.jsonl`, so the person can see whether a flow that runs
//! by itself still works and what it costs.

use std::collections::HashSet;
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
    /// In the order they stand in the flow. Empty for runs from before 9Flow kept them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
}

/// What came of one step.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Step {
    /// Its place in the flow. Tabs that work at the same time finish in any order.
    pub ix: usize,
    pub name: String,
    pub problem: Option<String>,
    pub seconds: f32,
    /// The page after it, if the person wanted pictures.
    pub picture: Option<PathBuf>,
}

/// Stands where the reason of a failure does if the person ended the run.
pub const STOPPED: &str = "Stopped by you";

impl Run {
    pub fn stopped(&self) -> bool {
        self.error.as_deref() == Some(STOPPED)
    }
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

/// Forgets the runs that began before `day`, and says whether there were any. Of each flow the last run that worked stays,
/// and the last with a report: schedules and "only what changed" build on them. So does the last run of each agent, or an
/// older one that worked would pass for the newest after a failure.
pub fn forget(home: &Path, day: DateTime<Local>) -> Result<bool, String> {
    let wrong = |e: std::io::Error| format!("{FILE}: {e}");
    let text = match std::fs::read_to_string(home.join(FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        text => text.map_err(wrong)?,
    };
    let (mut last, mut good, mut told) = (HashSet::new(), HashSet::new(), HashSet::new());
    let mut kept: Vec<_> = text.lines().rev().collect();
    let before = kept.len();
    kept.retain(|line| {
        // One that this version cannot read may be from a newer one.
        let Ok(run) = serde_json::from_str::<Run>(line) else { return true };
        let last_good = run.error.is_none() && good.insert(run.flow.clone());
        let last_told = run.report.is_some() && told.insert(run.flow.clone());
        let newest = last.insert((run.flow.clone(), run.agent.clone()));
        newest || last_good || last_told || run.started >= day
    });
    if kept.len() == before {
        return Ok(false);
    }
    let text: String = kept.iter().rev().flat_map(|line| [*line, "\n"]).collect();
    // A crash halfway must not cost the whole history.
    let new = home.join("runs.new");
    std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, home.join(FILE))).map_err(wrong)?;
    Ok(true)
}

/// For people, about the last runs of one flow.
pub fn summary(runs: &[&Run]) -> Option<String> {
    let last = runs.last()?;
    let recent = &runs[runs.len().saturating_sub(10)..];
    let good = recent.iter().filter(|r| r.error.is_none()).count();
    // Whole sentences, and the date in numbers, so that `lang.rs` can translate them.
    let (when, took) = (last.started.format("%Y-%m-%d %H:%M"), last.seconds);
    let (tokens, all) = (last.tokens_in + last.tokens_out, recent.len());
    Some(match &last.error {
        None => format!("Last run {when} worked, {took} s, {tokens} tokens. {good} of the last {all} worked."),
        Some(_) if last.stopped() => {
            format!("Last run {when} was stopped, {took} s, {tokens} tokens. {good} of the last {all} worked.")
        }
        Some(_) => format!("Last run {when} failed, {took} s, {tokens} tokens. {good} of the last {all} worked."),
    })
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
            steps: vec![],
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

    #[test]
    fn old_runs_go_but_not_what_later_runs_build_on() {
        let home = std::env::temp_dir().join(format!("9flow-forget-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let now = Local::now();
        // From before runs had steps.
        let line = |flow: &str, days: i64, error: &str, report: &str| {
            let started = (now - chrono::TimeDelta::days(days)).to_rfc3339();
            format!(
                "{{\"flow\":\"{flow}\",\"agent\":\"\",\"by\":\"you\",\"started\":\"{started}\",\"seconds\":{days},\
                 \"error\":{error},\"report\":{report},\"calls\":0,\"tokens_in\":0,\"tokens_out\":0,\"version\":0}}\n"
            )
        };
        let text = [
            line("a", 90, "null", "\"r.md\""),
            line("a", 80, "null", "null"),
            line("b", 75, "\"gone\"", "null"),
            line("a", 70, "\"gone\"", "null"),
            line("b", 65, "null", "null"),
            line("b", 60, "\"gone\"", "null"),
            "{\"from\":\"a newer version\"}\n".into(),
            line("a", 2, "\"gone\"", "null"),
        ];
        std::fs::write(home.join(FILE), text.concat()).unwrap();
        let day = now - chrono::TimeDelta::days(30);
        assert!(forget(&home, day).unwrap());
        assert_eq!(load(&home).iter().map(|r| r.seconds).collect::<Vec<_>>(), [90, 80, 65, 60, 2]);
        assert!(std::fs::read_to_string(home.join(FILE)).unwrap().contains("newer version"));
        assert!(!forget(&home, day).unwrap());
        std::fs::remove_dir_all(home).unwrap();
    }
}
