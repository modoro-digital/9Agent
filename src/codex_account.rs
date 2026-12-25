//! The person's ChatGPT account, through `codex app-server`, which OpenAI made for other programs: who is signed in, how
//! much of the plan is used, which models there are, and signing in.
//!
//! Left out on purpose: signing out, because Codex elsewhere on this computer uses the same sign-in; and touching its
//! files or codes, which stay with Codex.

use std::process::Stdio;
use std::time::Duration;

use chrono::{DateTime, Local, TimeZone};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

use crate::codex::Group;
use crate::providers::Model;

const ANSWER: Duration = Duration::from_secs(25);
/// As long as the person may take in their browser.
const SIGN_IN: Duration = Duration::from_secs(600);
/// Nothing else is opened, whatever the program answers.
const SIGN_IN_PAGE: &str = "https://auth.openai.com/";

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub who: String,
    pub plan: String,
    pub limits: Vec<Limit>,
    /// Whether OpenAI takes no more work for now.
    pub reached: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub minutes: u64,
    /// In percent.
    pub used: u64,
    pub resets: Option<DateTime<Local>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    NotInstalled,
    SignedOut,
    SignedIn(Account),
}

struct Server {
    /// Dropped first, so that the wrapper and what it started end together.
    _group: Option<Group>,
    _child: Child,
    to: ChildStdin,
    from: Lines<BufReader<ChildStdout>>,
    asked: u64,
}

impl Server {
    /// `None` if Codex is not installed.
    async fn start() -> Result<Option<Self>, String> {
        let mut codex = tokio::process::Command::new("codex");
        codex.arg("app-server").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        // Not the person's projects, whose settings Codex would read.
        codex.current_dir(std::env::temp_dir()).process_group(0).kill_on_drop(true);
        let mut child = match codex.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            other => other.map_err(|e| format!("Codex did not start: {e}"))?,
        };
        let to = child.stdin.take().ok_or("Codex cannot be reached")?;
        let from = BufReader::new(child.stdout.take().ok_or("Codex cannot be reached")?).lines();
        let mut server = Self { _group: child.id().map(Group), _child: child, to, from, asked: 0 };
        let who = json!({"name": "9flow", "title": "9Flow", "version": env!("CARGO_PKG_VERSION")});
        server.ask("initialize", json!({"clientInfo": who})).await?;
        server.say(json!({"method": "initialized"})).await?;
        Ok(Some(server))
    }

    async fn say(&mut self, message: Value) -> Result<(), String> {
        self.to.write_all(format!("{message}\n").as_bytes()).await.map_err(|e| format!("Codex ended early: {e}"))
    }

    async fn hear(&mut self) -> Result<Value, String> {
        loop {
            let line = self.from.next_line().await.map_err(|e| e.to_string())?;
            let line = line.ok_or("Codex ended early. It may be too old: run \"codex update\" in a terminal.")?;
            if let Ok(message) = serde_json::from_str(&line) {
                return Ok(message);
            }
        }
    }

    async fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.asked += 1;
        let id = self.asked;
        self.say(json!({"id": id, "method": method, "params": params})).await?;
        let answer = async {
            loop {
                let mut message = self.hear().await?;
                if message["id"] == id && message.get("method").is_none() {
                    return match message["error"]["message"].as_str() {
                        Some(e) => Err(format!("Codex says: {e}")),
                        None => Ok(message["result"].take()),
                    };
                }
            }
        };
        tokio::time::timeout(ANSWER, answer).await.map_err(|_| "Codex does not answer")?
    }
}

pub async fn look() -> Result<(State, Vec<Model>), String> {
    let Some(mut codex) = Server::start().await? else { return Ok((State::NotInstalled, vec![])) };
    let account = codex.ask("account/read", json!({"refreshToken": false})).await?["account"].take();
    if account.is_null() {
        return Ok((State::SignedOut, vec![]));
    }
    // Shown without them if they cannot be had, as with an API key of OpenAI.
    let limits = codex.ask("account/rateLimits/read", Value::Null).await.unwrap_or_default();
    let models = codex.ask("model/list", json!({"limit": 100})).await?;
    Ok((State::SignedIn(read_account(&account, &limits)), read_models(&models)))
}

/// `opens` gets the page of OpenAI where the person signs in. Codex itself waits for them to come back from there.
pub async fn sign_in(opens: impl FnOnce(String) -> Result<(), String>) -> Result<(), String> {
    let mut codex = Server::start().await?.ok_or("Codex is not installed")?;
    let start = codex.ask("account/login/start", json!({"type": "chatgpt"})).await?;
    let page = start["authUrl"].as_str().filter(|u| u.starts_with(SIGN_IN_PAGE));
    opens(page.ok_or("Codex gave no sign-in page of OpenAI")?.to_owned())?;
    let done = async {
        loop {
            let message = codex.hear().await?;
            if message["method"] == "account/login/completed" && message["params"]["loginId"] == start["loginId"] {
                return match message["params"]["success"].as_bool() {
                    Some(true) => Ok(()),
                    _ => Err(message["params"]["error"].as_str().unwrap_or("The sign-in did not work").to_owned()),
                };
            }
        }
    };
    tokio::time::timeout(SIGN_IN, done).await.map_err(|_| "Nobody signed in for ten minutes")?
}

fn read_account(account: &Value, limits: &Value) -> Account {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let who = match account["type"].as_str() {
        Some("chatgpt") => text(&account["email"]),
        _ => "An API key of OpenAI, not a ChatGPT plan".into(),
    };
    let now = &limits["rateLimits"];
    let all = [&now["primary"], &now["secondary"]].into_iter().filter_map(|l| {
        Some(Limit {
            minutes: l["windowDurationMins"].as_u64()?,
            used: l["usedPercent"].as_f64()?.round() as u64,
            resets: l["resetsAt"].as_i64().and_then(|t| Local.timestamp_opt(t, 0).single()),
        })
    });
    let reached = !now["rateLimitReachedType"].is_null() || limits["ordinaryUsageAllowed"] == false;
    Account { who, plan: text(&account["planType"]), limits: all.collect(), reached }
}

fn read_models(list: &Value) -> Vec<Model> {
    let all = list["data"].as_array().map(Vec::as_slice).unwrap_or_default();
    let shown = all.iter().filter(|m| m["hidden"] != true);
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    shown
        .map(|m| Model { id: text(&m["model"]), name: text(&m["displayName"]), about: text(&m["description"]) })
        .filter(|m| !m.id.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_used_up_plan_is_told_from_one_with_room() {
        let account = json!({"type": "chatgpt", "email": "a@b.test", "planType": "team"});
        let week = json!({"usedPercent": 100, "windowDurationMins": 10080, "resetsAt": 1798325114});
        let hours = json!({"usedPercent": 0.4, "windowDurationMins": 300, "resetsAt": null});
        let mut limits = json!({"rateLimits": {"primary": hours, "secondary": week, "rateLimitReachedType": "x"}});
        let read = read_account(&account, &limits);
        assert_eq!((read.who.as_str(), read.reached), ("a@b.test", true));
        assert_eq!(read.limits.iter().map(|l| (l.minutes, l.used)).collect::<Vec<_>>(), [(300, 0), (10080, 100)]);
        limits["rateLimits"]["rateLimitReachedType"] = Value::Null;
        assert!(!read_account(&account, &limits).reached);
        assert!(!read_account(&account, &Value::Null).reached, "not known is not used up");
    }

    #[test]
    fn hidden_models_are_not_offered() {
        let list = json!({"data": [{"model": "a", "displayName": "A", "description": "x", "hidden": false},
            {"model": "b", "displayName": "B", "description": "y", "hidden": true}]});
        assert_eq!(read_models(&list), [Model { id: "a".into(), name: "A".into(), about: "x".into() }]);
    }
}
