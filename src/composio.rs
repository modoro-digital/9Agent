//! Composio, a service of another company that holds the person's sign-ins to apps such as Slack or Gmail and carries out
//! one action there. Optional: a folder or a webhook needs neither an account there nor its key.
//!
//! Written from its public documentation (API v3.1). Apps are connected on Composio's own website, not here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::sends::{self, Report};

const BASE: &str = "https://backend.composio.dev/api/v3.1";
/// Names under which apps take the words of a message, the likeliest first.
const WORDS: [&str; 6] = ["markdown_text", "text", "body", "message", "content", "markdown"];

/// One action, with everything decided beforehand except the report.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub app: String,
    pub account: String,
    pub tool: String,
    /// Kept as it was when the person chose the fields, so that they still fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// `{report}`, `{title}` and `{rows}` stand for what there is to send.
    pub fields: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub id: String,
    pub app: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub slug: String,
    pub about: String,
    pub version: Option<String>,
    /// The needed ones first.
    pub inputs: Vec<Input>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub name: String,
    pub kind: String,
    pub about: String,
    pub needed: bool,
}

/// What came of a question the window asked.
pub enum News {
    Accounts(Result<Vec<Account>, String>),
    Tools(Result<Vec<Tool>, String>),
}

pub struct Client {
    base: String,
    key: String,
}

impl Client {
    /// With the key the person saved.
    pub fn saved() -> Result<Self, String> {
        #[cfg(target_os = "macos")]
        let saved =
            crate::keychain::load_composio().map_err(|e| format!("The saved Composio key could not be read: {e}"))?;
        #[cfg(not(target_os = "macos"))]
        let saved = None;
        let key = saved.or_else(|| std::env::var("COMPOSIO_API_KEY").ok());
        let base = if cfg!(debug_assertions) { std::env::var("NINEFLOW_COMPOSIO").ok() } else { None };
        Ok(Self { base: base.unwrap_or(BASE.into()), key: key.ok_or("Add your Composio API key first.")? })
    }

    async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, String> {
        let url = url::Url::parse_with_params(&format!("{}/{path}", self.base), query).map_err(|e| e.to_string())?;
        let answer = sends::client()?.get(url).header("x-api-key", &self.key).send().await;
        let answer = answer.map_err(|e| format!("Composio does not answer: {}", e.without_url()))?;
        let status = answer.status();
        let body: Value =
            serde_json::from_str(&answer.text().await.unwrap_or_default()).unwrap_or_else(|_| Value::Null);
        if status.is_success() { Ok(body) } else { Err(format!("Composio says no ({status}). {}", why(&body))) }
    }

    pub async fn accounts(&self) -> Result<Vec<Account>, String> {
        let body = self.get("connected_accounts", &[("statuses", "ACTIVE"), ("limit", "100")]).await?;
        Ok(items(&body).iter().filter_map(account).collect())
    }

    pub async fn tools(&self, app: &str, search: &str) -> Result<Vec<Tool>, String> {
        let body = self.get("tools", &[("toolkit_slug", app), ("query", search), ("limit", "20")]).await?;
        Ok(items(&body).iter().filter_map(tool).collect())
    }

    pub async fn execute(&self, call: &Call, report: &Report) -> Result<(), String> {
        let mut body = json!({"connected_account_id": call.account, "arguments": filled(&call.fields, report)});
        body["version"] = call.version.as_deref().unwrap_or("latest").into();
        // The name goes into the address, so nothing but a name may be in it.
        if !call.tool.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')) {
            return Err(format!("\"{}\" is not the name of a Composio action.", call.tool));
        }
        let url = format!("{}/tools/execute/{}", self.base, call.tool);
        let answer = sends::post(|c| c.post(&url).header("x-api-key", &self.key).body(body.to_string())).await?;
        let body: Value = serde_json::from_str(&answer?).unwrap_or_default();
        match body["successful"].as_bool() {
            Some(true) => Ok(()),
            Some(false) => Err(format!("{} did not take it. {}", call.app, why(&body))),
            None => {
                Err("Composio gave an answer 9Flow does not understand. Look in the app whether it arrived.".into())
            }
        }
    }
}

fn items(body: &Value) -> &[Value] {
    body["items"].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn why(body: &Value) -> String {
    let error = &body["error"];
    let text = error.as_str().or(error["message"].as_str()).or(body["message"].as_str()).unwrap_or_default();
    text.chars().filter(|c| !c.is_control()).take(300).collect()
}

fn account(v: &Value) -> Option<Account> {
    let id = v["id"].as_str()?.to_owned();
    let name = v["alias"].as_str().or(v["word_id"].as_str()).filter(|n| !n.is_empty()).unwrap_or(&id).to_owned();
    // Asked for already, but an account that has expired would only fail later.
    (v["status"] == "ACTIVE").then_some(Account { app: v["toolkit"]["slug"].as_str()?.to_owned(), id, name })
}

fn tool(v: &Value) -> Option<Tool> {
    let schema = &v["input_parameters"];
    let empty = Map::new();
    let fields = schema["properties"].as_object().or(schema.as_object()).unwrap_or(&empty);
    let needed: Vec<_> = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut inputs: Vec<_> = fields
        .iter()
        .map(|(name, f)| Input {
            name: name.clone(),
            kind: f["type"].as_str().unwrap_or("string").to_owned(),
            about: f["description"].as_str().unwrap_or_default().to_owned(),
            needed: needed.contains(&name.as_str()),
        })
        .collect();
    inputs.sort_by_key(|i| !i.needed);
    let text = |key: &str| v[key].as_str().map(str::to_owned);
    Some(Tool { slug: text("slug")?, about: text("description").unwrap_or_default(), version: text("version"), inputs })
}

impl Tool {
    /// Where the report most likely goes, for the person to check.
    pub fn first_guess(&self) -> BTreeMap<String, String> {
        let has = |name: &str| self.inputs.iter().any(|i| i.name == name);
        let mut out: BTreeMap<String, String> =
            self.inputs.iter().filter(|i| i.needed).map(|i| (i.name.clone(), String::new())).collect();
        if let Some(name) = WORDS.into_iter().find(|n| has(n)) {
            out.insert(name.into(), "{report}".into());
        }
        for (name, value) in [("subject", "{title}"), ("title", "{title}"), ("values", "{rows}")] {
            if has(name) {
                out.insert(name.into(), value.into());
            }
        }
        out
    }

    /// Turns what the person typed into what the action takes.
    pub fn fields(&self, typed: &BTreeMap<String, String>) -> Result<BTreeMap<String, Value>, String> {
        let mut out = BTreeMap::new();
        for (name, text) in typed {
            let input = self.inputs.iter().find(|i| i.name == *name);
            let text = text.trim();
            if text.is_empty() {
                if input.is_some_and(|i| i.needed) {
                    return Err(format!("Fill in \"{name}\"."));
                }
                continue;
            }
            let words = input.is_none_or(|i| i.kind == "string") || text == "{rows}";
            let value = if words { Ok(text.into()) } else { serde_json::from_str(text) };
            out.insert(name.clone(), value.map_err(|_| format!("\"{name}\" is not a valid value here."))?);
        }
        Ok(out)
    }
}

fn filled(fields: &BTreeMap<String, Value>, report: &Report) -> Map<String, Value> {
    let fill = |value: &Value| match value.as_str() {
        Some("{rows}") => json!(sends::rows(&report.text)),
        // The title first: a report that contains "{title}" stays as it is.
        Some(text) => text.replace("{title}", &report.title).replace("{report}", &sends::calm(&report.text)).into(),
        None => value.clone(),
    };
    fields.iter().map(|(name, value)| (name.clone(), fill(value))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sends::tests::{once, report};

    fn slack() -> Tool {
        tool(&json!({"slug": "SLACK_SEND_MESSAGE", "version": "20251027_00", "input_parameters": {
            "properties": {"channel": {"type": "string"}, "markdown_text": {"type": "string"}, "unfurl": {"type": "boolean"}},
            "required": ["channel"]}}))
        .unwrap()
    }

    #[test]
    fn the_person_fills_in_only_what_the_action_needs() {
        let mut typed = slack().first_guess();
        assert_eq!(typed["markdown_text"], "{report}");
        assert!(slack().fields(&typed).is_err(), "nobody said which channel");
        typed.insert("channel".into(), "news".into());
        typed.insert("unfurl".into(), "false".into());
        assert_eq!(slack().fields(&typed).unwrap()["unfurl"], json!(false));
    }

    #[tokio::test]
    async fn an_action_gets_the_report_and_its_no_is_heard() {
        const NO: &str = "HTTP/1.1 200 OK\r\ncontent-length: 54\r\n\r\n{\"successful\":false,\"error\":\"channel_not_found\",\"d\":1}";
        let (url, got) = once(NO).await;
        let base = url.as_str().trim_end_matches("/hook").to_owned();
        let fields = [("channel".into(), json!("news")), ("rows".into(), json!("{rows}"))].into();
        let call = Call {
            app: "slack".into(),
            account: "ca_1".into(),
            tool: "SLACK_SEND_MESSAGE".into(),
            version: Some("20251027_00".into()),
            fields,
        };
        let e = Client { base, key: "k".into() }.execute(&call, &report()).await.unwrap_err();
        assert!(e.contains("channel_not_found"), "{e}");
        let got = got.await.unwrap();
        assert!(got.starts_with("POST /tools/execute/SLACK_SEND_MESSAGE ") && got.contains("x-api-key: k"), "{got}");
        let body: Value = serde_json::from_str(got.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body["connected_account_id"], "ca_1");
        assert_eq!(body["arguments"], json!({"channel": "news", "rows": [["A | B", "$1"], ["<b> [x]", "$2"]]}));
    }

    #[test]
    fn only_accounts_that_work_are_offered() {
        let of = |status: &str| account(&json!({"id": "ca_1", "status": status, "toolkit": {"slug": "slack"}}));
        assert_eq!(of("ACTIVE").unwrap().name, "ca_1");
        assert_eq!(of("EXPIRED"), None);
    }
}
