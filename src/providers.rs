//! Whose models can work for 9Flow, what each needs to let the person in, and which models it has.
//!
//! Left out on purpose: companies 9Flow cannot run a flow on, and several accounts of one company.

use anthropic::types::models::ModelListParams;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chat_api;
use crate::lang::tr;

/// The names are those in `settings.toml`.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    /// Through the Codex CLI and the person's ChatGPT sign-in.
    #[serde(rename = "gpt")]
    Codex,
    Claude,
    Gemini,
    Grok,
    DeepSeek,
    OpenRouter,
    /// Models on this computer.
    Ollama,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub about: String,
}

impl Provider {
    pub const ALL: [Self; 7] =
        [Self::Codex, Self::Claude, Self::Gemini, Self::Grok, Self::DeepSeek, Self::OpenRouter, Self::Ollama];

    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "GPT",
            Self::Claude => "Claude",
            Self::Gemini => "Gemini",
            Self::Grok => "Grok",
            Self::DeepSeek => "DeepSeek",
            Self::OpenRouter => "OpenRouter",
            Self::Ollama => "Ollama",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Codex => tr!("Your ChatGPT plan, by OpenAI. No API key needed."),
            Self::Claude => tr!("By Anthropic, with your API key."),
            Self::Gemini => tr!("By Google, with your API key."),
            Self::Grok => tr!("By xAI, with your API key."),
            Self::DeepSeek => tr!("By DeepSeek, with your API key."),
            Self::OpenRouter => tr!("Hundreds of models of many companies, with one API key."),
            Self::Ollama => tr!("Models on this computer. Free, and pages stay here."),
        }
    }

    /// Where the person makes a key, and the variable that may hold one. `None` for those without.
    pub fn key(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Self::Claude => ("https://platform.claude.com/settings/keys", "ANTHROPIC_API_KEY"),
            Self::Gemini => ("https://aistudio.google.com/apikey", "GEMINI_API_KEY"),
            Self::Grok => ("https://console.x.ai", "XAI_API_KEY"),
            Self::DeepSeek => ("https://platform.deepseek.com/api_keys", "DEEPSEEK_API_KEY"),
            Self::OpenRouter => ("https://openrouter.ai/settings/keys", "OPENROUTER_API_KEY"),
            Self::Codex | Self::Ollama => return None,
        })
    }

    pub fn key_in_environment(self) -> Option<String> {
        self.key().and_then(|(_, name)| std::env::var(name).ok()).filter(|k| !k.trim().is_empty())
    }

    /// Where those are that speak OpenAI's chat format. `None` for the two with a way of their own.
    pub fn chat_api(self) -> Option<String> {
        Some(match self {
            Self::Codex | Self::Claude => return None,
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai".into(),
            Self::Grok => "https://api.x.ai/v1".into(),
            Self::DeepSeek => "https://api.deepseek.com/v1".into(),
            Self::OpenRouter => "https://openrouter.ai/api/v1".into(),
            Self::Ollama => format!("{}/v1", ollama(std::env::var("OLLAMA_HOST").ok().as_deref())),
        })
    }

    /// Taken when the person has not chosen one. Empty where Codex chooses, `None` where the person must.
    pub fn usual_model(self) -> Option<&'static str> {
        match self {
            Self::Codex => Some(""),
            Self::Claude => Some("claude-opus-5-6"),
            _ => None,
        }
    }
}

/// Whether a model did not work because the plan or the credit is used up, and not because something is wrong.
pub fn is_limit(why: &str) -> bool {
    const WORDS: [&str; 6] =
        ["usage limit", "out of credits", "no credit left", "credit balance is too low", "rate limit", "rate_limit"];
    let why = why.to_lowercase();
    WORDS.iter().any(|w| why.contains(w)) || why.starts_with("the limit at ")
}

/// `OLLAMA_HOST` is made for the server, so it may name every network card, or leave out the port.
fn ollama(host: Option<&str>) -> String {
    let host = host.map(str::trim).filter(|h| !h.is_empty()).unwrap_or("127.0.0.1");
    let (scheme, host) = host.split_once("://").unwrap_or(("http", host));
    let host = host.trim_end_matches('/').replace("0.0.0.0", "127.0.0.1");
    let port = if host.contains(':') || scheme == "https" { "" } else { ":11434" };
    format!("{scheme}://{host}{port}")
}

/// What the person can choose from. Codex tells its models with the account, see `codex_account.rs`.
pub async fn models(provider: Provider, key: &str) -> Result<Vec<Model>, String> {
    if provider == Provider::Claude {
        let client = crate::agent::claude_client(key)?;
        let page = client.models().list(ModelListParams::new().limit(100)).await;
        let page = page.map_err(crate::agent::model_error)?;
        return Ok(page
            .data
            .iter()
            .map(|m| Model { id: m.id.clone(), name: m.display_name.clone(), about: m.id.clone() })
            .collect());
    }
    let Some(base) = provider.chat_api() else { return Ok(vec![]) };
    // Ollama's own list says which models can use tools.
    let url = match provider {
        Provider::Ollama => format!("{}/api/tags", base.trim_end_matches("/v1")),
        _ => format!("{}/models", base),
    };
    let found = read(provider, &chat_api::get(provider, &url, key).await?);
    match found.is_empty() {
        true if provider == Provider::Ollama => {
            Err("Ollama has no model that can use tools yet. Get one from ollama.com, then load the list again.".into())
        }
        true => Err(format!("{} named no model that can run a flow.", provider.name())),
        false => Ok(found),
    }
}

/// Only models that take part in a conversation and can use tools, as far as the list tells.
fn read(provider: Provider, body: &Value) -> Vec<Model> {
    let list = body["data"].as_array().or(body["models"].as_array()).map(Vec::as_slice).unwrap_or_default();
    let has = |v: &Value, word: &str| v.as_array().is_none_or(|all| all.iter().any(|x| x == word));
    let mut all: Vec<Model> = list
        .iter()
        .filter(|m| has(&m["supported_parameters"], "tools") && has(&m["capabilities"], "tools"))
        .filter_map(|m| {
            let id = m["id"].as_str().or(m["name"].as_str())?;
            let id = id.strip_prefix("models/").unwrap_or(id).to_owned();
            let name = m["display_name"].as_str().or(m["name"].as_str()).unwrap_or(&id);
            let name = name.strip_prefix("models/").unwrap_or(name).to_owned();
            let about = if name == id { String::new() } else { id.clone() };
            Some(Model { id, name, about })
        })
        .collect();
    if provider == Provider::Gemini {
        // Its list has every model of Google, and says nothing about what each can do.
        const OTHER: [&str; 8] =
            ["embedding", "image", "tts", "audio", "live", "robotics", "computer-use", "transcribe"];
        all.retain(|m| m.id.starts_with("gemini-") && !OTHER.iter().any(|w| m.id.contains(w)));
    }
    if provider == Provider::Grok {
        all.retain(|m| !["image", "video", "imagine", "voice"].iter().any(|w| m.id.contains(w)));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ollama_is_found_where_its_own_setting_says() {
        assert_eq!(ollama(None), "http://127.0.0.1:11434");
        assert_eq!(ollama(Some("0.0.0.0")), "http://127.0.0.1:11434");
        assert_eq!(ollama(Some("box.lan:9000")), "http://box.lan:9000");
        assert_eq!(ollama(Some("https://ollama.example/")), "https://ollama.example");
    }

    #[test]
    fn a_used_up_plan_is_not_a_mistake() {
        // The first one word for word from Codex.
        assert!(is_limit("Codex ended early: Your workspace is out of credits. Add credits to continue."));
        assert!(is_limit("The limit at Grok is reached. "));
        assert!(!is_limit("Gemini does not accept the API key."));
        assert!(!is_limit("The model stopped: length"));
    }

    #[test]
    fn models_that_cannot_run_a_flow_are_not_offered() {
        let ids = |p, v| read(p, &v).into_iter().map(|m| m.id).collect::<Vec<_>>();
        let tags = json!({"models": [{"name": "nomic", "capabilities": ["embedding"]},
            {"name": "qwen", "capabilities": ["completion", "tools"]}, {"name": "from an old Ollama"}]});
        assert_eq!(ids(Provider::Ollama, tags), ["qwen", "from an old Ollama"]);
        let router = json!({"data": [{"id": "a/chat", "name": "Chat", "supported_parameters": ["tools"]},
            {"id": "a/draw", "name": "Draw", "supported_parameters": ["seed"]}]});
        assert_eq!(ids(Provider::OpenRouter, router), ["a/chat"]);
        let google =
            json!({"data": [{"id": "models/gemini-9-pro"}, {"id": "models/gemini-9-tts"}, {"id": "models/veo-4"}]});
        assert_eq!(ids(Provider::Gemini, google), ["gemini-9-pro"]);
    }
}
