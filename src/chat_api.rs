//! Models that speak OpenAI's chat format, which Gemini, Grok, DeepSeek, OpenRouter and Ollama all do. One way for all of
//! them, so another one is a line in `providers.rs`.
//!
//! Left out on purpose: switches that only one of them has, and answers in pieces, since nobody reads along.

use std::time::Duration;

use serde_json::{Value, json};

use crate::agent::{Kit, ToolCall, ToolResult, Usage, tools};
use crate::providers::Provider;

/// Waits before a call that was turned away for now is sent again.
const AGAIN: [Duration; 2] = [Duration::from_secs(3), Duration::from_secs(12)];

pub struct Chat {
    provider: Provider,
    base: String,
    key: String,
    kit: Kit,
    body: Value,
    /// The ids of the calls in the last answer, each of which needs a result. Only the first is done.
    open: Vec<Value>,
    pub used: Usage,
}

fn client() -> Result<reqwest::Client, String> {
    let client = reqwest::Client::builder()
        // A redirect could lead anywhere, with the page and the key.
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        // A model on this computer may take minutes to read a long page.
        .timeout(Duration::from_secs(600));
    client.build().map_err(|e| e.to_string())
}

/// The answer to one request, or why there is none, in words for the person.
async fn ask(provider: Provider, request: reqwest::RequestBuilder, key: &str) -> Result<Value, (bool, String)> {
    let name = provider.name();
    let request = if key.is_empty() { request } else { request.bearer_auth(key) };
    let answer = request.send().await.map_err(|e| {
        let hint = if provider == Provider::Ollama { " Is it running on this computer?" } else { "" };
        (e.is_connect() && provider != Provider::Ollama, format!("{name} does not answer.{hint} {}", e.without_url()))
    })?;
    let status = answer.status();
    let text = answer.text().await.map_err(|e| (true, format!("{name} broke off: {}", e.without_url())))?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(body);
    }
    // Google puts the same thing into a list.
    let error = if body.is_array() { &body[0]["error"] } else { &body["error"] };
    let why = error["message"].as_str().or(error.as_str()).unwrap_or_default();
    let why: String = why.chars().filter(|c| !c.is_control()).take(300).collect();
    Err(match status.as_u16() {
        401 | 403 => {
            (false, format!("{name} does not accept the API key. Change it in Settings, under AI models. {why}"))
        }
        402 => (false, format!("There is no credit left at {name}. {why}")),
        429 => (true, format!("The limit at {name} is reached. {why}")),
        code => (code >= 500, format!("{name} says no ({status}). {why}")),
    })
}

pub async fn get(provider: Provider, url: &str, key: &str) -> Result<Value, String> {
    let request = client()?.get(url).timeout(Duration::from_secs(20));
    ask(provider, request, key).await.map_err(|(_, why)| why)
}

impl Chat {
    pub fn new(provider: Provider, base: String, key: &str, model: &str, kit: Kit, task: &str) -> Self {
        let mut body = json!({"model": model, "messages": [
            {"role": "system", "content": kit.system()}, {"role": "user", "content": task}]});
        let tools = tools(kit).into_iter().map(|(name, about, mut schema)| {
            // Not every one of them knows this word, and 9Flow checks what comes back anyway.
            schema.as_object_mut().map(|s| s.remove("additionalProperties"));
            json!({"type": "function", "function": {"name": name, "description": about, "parameters": schema}})
        });
        let tools: Vec<_> = tools.collect();
        if !tools.is_empty() {
            body["tools"] = tools.into();
        }
        Self { provider, base, key: key.into(), kit, body, open: vec![], used: Usage::default() }
    }

    pub async fn next(&mut self, results: Vec<ToolResult>) -> Result<ToolCall, String> {
        let mut results = results.into_iter();
        for id in std::mem::take(&mut self.open) {
            let text = match results.next() {
                Some((_, Ok(text))) => text,
                Some((_, Err(why))) => format!("Error: {why}"),
                // The cursor can do one thing at a time.
                None => "Not run: send one tool call at a time.".into(),
            };
            self.add(json!({"role": "tool", "tool_call_id": id, "content": text}));
        }
        let answer = self.send().await?;
        let usage = &answer["usage"];
        let count = |v: &Value| v.as_u64().unwrap_or(0);
        self.used += Usage {
            calls: 1,
            input: count(&usage["prompt_tokens"]),
            cached: count(&usage["prompt_tokens_details"]["cached_tokens"]),
            output: count(&usage["completion_tokens"]),
        };
        let choice = &answer["choices"][0];
        let message = &choice["message"];
        // After a cut-off, a tool call can be incomplete.
        if let Some(why @ ("length" | "content_filter")) = choice["finish_reason"].as_str() {
            return Err(format!("The model stopped: {why}"));
        }
        let calls = message["tool_calls"].as_array().cloned().unwrap_or_default();
        let Some(call) = calls.first() else {
            let text = message["content"].as_str().unwrap_or_default().trim();
            if text.is_empty() && self.kit != Kit::Teach {
                return Err("The model ended without an answer".into());
            }
            return Ok(ToolCall { id: String::new(), name: "reply".into(), input: json!({"message": text}) });
        };
        let arguments = &call["function"]["arguments"];
        let input = match arguments.as_str() {
            // What is not JSON fails the check of the arguments, and the model hears of it.
            Some(text) => serde_json::from_str(text).unwrap_or(json!({})),
            None => arguments.clone(),
        };
        let name = call["function"]["name"].as_str().unwrap_or_default().to_owned();
        self.open = calls.iter().map(|c| c["id"].clone()).collect();
        // As it came: some want their own notes on how they got there back.
        self.add(message.clone());
        Ok(ToolCall { id: String::new(), name, input })
    }

    fn add(&mut self, message: Value) {
        self.body["messages"].as_array_mut().expect("made as a list").push(message);
    }

    async fn send(&self) -> Result<Value, String> {
        let url = format!("{}/chat/completions", self.base);
        let mut waits = AGAIN.iter();
        loop {
            let request = client()?.post(&url).header("content-type", "application/json").body(self.body.to_string());
            match (ask(self.provider, request, &self.key).await, waits.next()) {
                (Ok(answer), _) => return Ok(answer),
                (Err((true, _)), Some(wait)) => tokio::time::sleep(*wait).await,
                (Err((_, why)), _) => return Err(why),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sends::tests::once;

    fn http(status: &str, body: &str) -> &'static str {
        format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n{body}", body.len()).leak()
    }

    async fn chat(answer: &'static str) -> (Chat, tokio::task::JoinHandle<String>) {
        let (url, got) = once(answer).await;
        let base = url.as_str().trim_end_matches("/hook").to_owned();
        (Chat::new(Provider::Gemini, base, "k-1", "m", Kit::Flow, "Do it"), got)
    }

    #[tokio::test]
    async fn every_call_gets_a_result_and_the_models_notes_go_back() {
        let answer = r#"{"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","extra":"note","tool_calls":[
            {"id":"a","type":"function","function":{"name":"navigate","arguments":"{\"url\":\"https://x.test\"}"}},
            {"id":"b","type":"function","function":{"name":"read_page","arguments":"{}"}}]}}],
            "usage":{"prompt_tokens":9,"completion_tokens":2,"prompt_tokens_details":{"cached_tokens":4}}}"#;
        let (mut chat, got) = chat(http("200 OK", answer)).await;
        let call = chat.next(vec![]).await.unwrap();
        assert_eq!((call.name.as_str(), &call.input["url"]), ("navigate", &json!("https://x.test")));
        assert_eq!(chat.used, Usage { calls: 1, input: 9, cached: 4, output: 2 });
        let got = got.await.unwrap();
        assert!(got.contains("authorization: Bearer k-1") && got.starts_with("POST /chat/completions"), "{got}");

        let done = r#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"Report"}}]}"#;
        let (url, got) = once(http("200 OK", done)).await;
        chat.base = url.as_str().trim_end_matches("/hook").into();
        let call = chat.next(vec![(String::new(), Err("no such page".into()))]).await.unwrap();
        assert_eq!((call.name.as_str(), &call.input["message"]), ("reply", &json!("Report")));
        let got = got.await.unwrap();
        let sent: Value = serde_json::from_str(got.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(sent["messages"][2]["extra"], "note");
        assert_eq!(sent["messages"][3], json!({"role": "tool", "tool_call_id": "a", "content": "Error: no such page"}));
        assert_eq!(sent["messages"][4]["tool_call_id"], "b");
    }

    #[tokio::test]
    async fn a_refused_key_is_told_and_not_tried_again() {
        let (mut chat, _got) = chat(http("401 Unauthorized", r#"[{"error":{"message":"bad key"}}]"#)).await;
        let why = chat.next(vec![]).await.unwrap_err();
        assert!(why.contains("Gemini does not accept the API key") && why.contains("bad key"), "{why}");
    }

    #[tokio::test]
    async fn an_answer_that_was_cut_off_is_not_carried_out() {
        let cut = r#"{"choices":[{"finish_reason":"length","message":{"tool_calls":[{"id":"a","function":{"name":"click","arguments":"{"}}]}}]}"#;
        let (mut chat, _got) = chat(http("200 OK", cut)).await;
        assert!(chat.next(vec![]).await.is_err());
    }
}
