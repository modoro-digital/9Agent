//! Sending a report somewhere: a folder, a webhook, or an app through Composio.
//!
//! The person chooses the place in 9Flow's own window. It is kept in `sends.toml` beside the flows and not inside them,
//! so a flow somebody else made never brings its own, and no website or model can choose one. Choosing is the approval.
//!
//! Left out on purpose: sending a second time to be sure. If it is unclear whether a message arrived, the run says so.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::composio;

const FILE: &str = "sends.toml";
/// Waits before another try, only if there was no connection and so nothing was sent.
const TRIES_AGAIN: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(20)];
const UNCLEAR: &str = "There was no answer, so it is unclear whether the report arrived. 9Flow does not send it twice.";

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase", tag = "to", deny_unknown_fields)]
pub enum Place {
    Folder {
        folder: PathBuf,
    },
    /// Its address is often a secret by itself, so it is shown only in part.
    Webhook {
        url: Url,
    },
    Composio(composio::Call),
}

/// What there is to send.
pub struct Report {
    pub title: String,
    pub text: String,
}

impl Place {
    pub fn check(&self) -> Result<(), String> {
        match self {
            Self::Folder { folder } if !folder.is_absolute() => Err("Give the whole path of the folder.".into()),
            Self::Webhook { url } => {
                let own = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
                let safe = url.scheme() == "https" || url.scheme() == "http" && own;
                if safe { Ok(()) } else { Err("The address must start with https://.".into()) }
            }
            _ => Ok(()),
        }
    }

    /// For the person, without what is secret.
    pub fn words(&self) -> String {
        match self {
            Self::Folder { folder } => format!("Folder {}", folder.display()),
            Self::Webhook { url } => format!("Webhook at {}", url.host_str().unwrap_or_default()),
            Self::Composio(call) => {
                // Where in the app, such as the channel. The rest is filled in on the day.
                let fixed = call.fields.iter().filter_map(|(k, v)| Some((k, v.as_str()?)));
                let fixed: Vec<_> =
                    fixed.filter(|(_, v)| !v.contains('{')).map(|(k, v)| format!(", {k}: {}", cut(v, 80))).collect();
                format!("{} through Composio{}", call.app, fixed.concat())
            }
        }
    }

    /// A name for the step. It stays in the flow file, which may be given away.
    pub fn step_name(&self) -> String {
        match self {
            Self::Folder { .. } => "Save to a folder".into(),
            Self::Webhook { url } if is_slack(url) => "Send to Slack".into(),
            Self::Webhook { url } if is_discord(url) => "Send to Discord".into(),
            Self::Webhook { .. } => "Send to a webhook".into(),
            Self::Composio(call) => format!("Send to {}", call.app),
        }
    }
}

/// By the flow's file, then by the step's name.
type All = BTreeMap<PathBuf, BTreeMap<String, Place>>;

/// A file that cannot be read sends nothing: the steps then have no place.
pub fn load(home: &Path, flow: &Path) -> BTreeMap<String, Place> {
    let all = read(home).unwrap_or_else(|e| {
        eprintln!("{e}. Nothing will be sent.");
        All::new()
    });
    key(flow).ok().and_then(|k| all.get(&k).cloned()).unwrap_or_default()
}

pub fn save(home: &Path, flow: &Path, step: &str, place: Option<Place>) -> Result<(), String> {
    let mut all = read(home)?;
    let places = all.entry(key(flow)?).or_default();
    match place {
        Some(place) => {
            place.check()?;
            places.insert(step.to_owned(), place);
        }
        None => drop(places.remove(step)),
    }
    write(home, all)
}

/// For a new flow at a place where another one was: it must not send where that one did.
pub fn forget(home: &Path, flow: &Path) -> Result<(), String> {
    let mut all = read(home)?;
    if all.remove(&key(flow)?).is_some() { write(home, all) } else { Ok(()) }
}

fn key(flow: &Path) -> Result<PathBuf, String> {
    std::path::absolute(flow).map_err(|e| e.to_string())
}

fn read(home: &Path) -> Result<All, String> {
    match std::fs::read_to_string(home.join(FILE)) {
        // The error of the parser would show the line, and with it perhaps a secret address.
        Ok(text) => toml::from_str(&text).map_err(|_| format!("{FILE} is damaged")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(All::new()),
        Err(e) => Err(format!("{FILE}: {e}")),
    }
}

fn write(home: &Path, mut all: All) -> Result<(), String> {
    all.retain(|_, places| !places.is_empty());
    let text = toml::to_string(&all).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // Webhook addresses let anyone who has them send.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(home.join(FILE));
    file.and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes())).map_err(|e| format!("{FILE}: {e}"))
}

/// Returns a line for the run's log.
pub async fn deliver(place: &Place, report: &Report) -> Result<String, String> {
    match place {
        Place::Folder { folder } => {
            let path = crate::flow::write_new(folder, &report.title, "md", &report.text)
                .map_err(|e| format!("Could not save to {}: {e}", folder.display()))?;
            Ok(format!("Saved {}", path.display()))
        }
        Place::Webhook { url } => {
            let body = body(url, report);
            let answer = post(|client| client.post(url.clone()).body(body.to_string())).await?;
            answer.map(|_| format!("Sent to {}", url.host_str().unwrap_or_default()))
        }
        Place::Composio(call) => {
            composio::Client::saved()?.execute(call, report).await?;
            Ok(format!("Sent to {} through Composio", call.app))
        }
    }
}

fn is_slack(url: &Url) -> bool {
    url.host_str() == Some("hooks.slack.com")
}

fn is_discord(url: &Url) -> bool {
    matches!(url.host_str(), Some("discord.com" | "discordapp.com")) && url.path().starts_with("/api/webhooks/")
}

/// Slack and Discord each want their own form. Everything else, such as n8n, Zapier or Make, gets all of it.
fn body(url: &Url, report: &Report) -> Value {
    // Most reports begin with a heading of their own.
    let headed = report.text.starts_with('#');
    let whole = if headed { report.text.clone() } else { format!("{}\n\n{}", report.title, report.text) };
    if is_slack(url) {
        json!({"text": cut(&calm(&whole), 39_000)})
    } else if is_discord(url) {
        json!({"content": cut(&whole, 2_000), "allowed_mentions": {"parse": []}})
    } else {
        json!({"title": report.title, "report": report.text, "rows": rows(&report.text), "sent": chrono::Local::now()})
    }
}

/// Words from a website must not notify a whole channel.
pub fn calm(text: &str) -> String {
    text.replace("<!", "&lt;!").replace("@everyone", "@ everyone").replace("@here", "@ here")
}

fn cut(text: &str, max: usize) -> String {
    const MORE: &str = "\n\n(Cut here. The whole report is in 9Flow.)";
    if text.chars().count() <= max {
        return text.into();
    }
    let more = if max > 1_000 { MORE } else { "…" };
    text.chars().take(max - more.chars().count()).chain(more.chars()).collect()
}

/// The rows of the report's first table, without its head.
pub fn rows(report: &str) -> Vec<Vec<String>> {
    let table = report.lines().skip_while(|l| !l.starts_with('|')).take_while(|l| l.starts_with('|'));
    table.skip(2).map(cells).collect()
}

fn cells(line: &str) -> Vec<String> {
    let (mut out, mut cell) = (vec![], String::new());
    let mut chars = line.trim().trim_start_matches('|').chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => cell.extend(chars.next()),
            '|' => out.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    out.iter().map(|c| c.trim().replace("&lt;", "<").replace("&amp;", "&")).collect()
}

/// Sends once. The outer error means that nobody knows whether it arrived; the inner one is the other side's no.
pub async fn post(
    request: impl Fn(&reqwest::Client) -> reqwest::RequestBuilder,
) -> Result<Result<String, String>, String> {
    let client = client()?;
    let mut waits = TRIES_AGAIN.into_iter();
    let answer = loop {
        match request(&client).header("content-type", "application/json").send().await {
            Ok(answer) => break answer,
            Err(e) if e.is_connect() => match waits.next() {
                Some(wait) => tokio::time::sleep(wait).await,
                None => return Err(format!("No connection, so nothing was sent: {}", e.without_url())),
            },
            Err(_) => return Err(UNCLEAR.into()),
        }
    };
    let status = answer.status();
    let text = answer.text().await.unwrap_or_default();
    if status.is_success() {
        return Ok(Ok(text));
    }
    let why: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
    Ok(Err(format!("The other side did not take it ({status}). {why}")))
}

pub fn client() -> Result<reqwest::Client, String> {
    let client = reqwest::Client::builder()
        // A redirect could lead anywhere, with the report and the key.
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60));
    client.build().map_err(|e| e.to_string())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Answers one request with `answer` and gives back what it got.
    pub async fn once(answer: &'static str) -> (Url, tokio::task::JoinHandle<String>) {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/hook", server.local_addr().unwrap()).parse().unwrap();
        let got = tokio::spawn(async move {
            let (mut stream, _) = server.accept().await.unwrap();
            let mut got = String::new();
            let mut buffer = [0; 4096];
            loop {
                let n = stream.read(&mut buffer).await.unwrap();
                got += &String::from_utf8_lossy(&buffer[..n]);
                let length = got.lines().find_map(|l| l.strip_prefix("content-length: ")?.parse::<usize>().ok());
                if got.split_once("\r\n\r\n").is_some_and(|(_, body)| body.len() >= length.unwrap_or(0)) {
                    break;
                }
            }
            stream.write_all(answer.as_bytes()).await.unwrap();
            got
        });
        (url, got)
    }

    pub fn report() -> Report {
        let text = "| Name | Price |\n|---|---|\n| A \\| B | $1 |\n| &lt;b> \\[x\\] | $2 |\n\nEnd";
        Report { title: "Prices".into(), text: text.into() }
    }

    #[test]
    fn a_table_gives_back_the_websites_own_words() {
        assert_eq!(rows(&report().text), [["A | B", "$1"], ["<b> [x]", "$2"]]);
        assert!(rows("No table").is_empty());
    }

    #[tokio::test]
    async fn a_webhook_gets_the_report_once() {
        let (url, got) = once("HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok").await;
        let place = Place::Webhook { url };
        deliver(&place, &report()).await.unwrap();
        let got = got.await.unwrap();
        let body: Value = serde_json::from_str(got.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!((&body["title"], &body["rows"][0][1]), (&json!("Prices"), &json!("$1")));
    }

    #[tokio::test]
    async fn no_and_no_answer_are_told_apart() {
        let (url, _got) = once("HTTP/1.1 404 Not Found\r\ncontent-length: 7\r\n\r\nno_team").await;
        let e = deliver(&Place::Webhook { url }, &report()).await.unwrap_err();
        assert!(e.contains("404") && e.contains("no_team"), "{e}");
        let (url, _got) = once("").await;
        assert_eq!(deliver(&Place::Webhook { url }, &report()).await.unwrap_err(), UNCLEAR);
        let (url, _got) =
            once("HTTP/1.1 302 Found\r\nlocation: http://127.0.0.1:1/\r\ncontent-length: 0\r\n\r\n").await;
        assert!(deliver(&Place::Webhook { url }, &report()).await.is_err(), "it must not follow");
    }

    #[test]
    fn chat_apps_are_not_woken_by_a_website() {
        let report = Report { title: "T".into(), text: format!("<!channel> @everyone {}", "x".repeat(50_000)) };
        let slack = body(&"https://hooks.slack.com/services/x".parse().unwrap(), &report)["text"].to_string();
        assert!(!slack.contains("<!") && slack.len() < 40_000);
        let discord = body(&"https://discord.com/api/webhooks/1/x".parse().unwrap(), &report);
        assert_eq!(discord["content"].as_str().unwrap().chars().count(), 2_000);
        assert_eq!(discord["allowed_mentions"]["parse"], json!([]));
    }

    #[test]
    fn places_stay_with_their_flow_and_out_of_sight() {
        let home = std::env::temp_dir().join(format!("9flow-sends-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let place = Place::Webhook { url: "https://a.com/secret".parse().unwrap() };
        save(&home, Path::new("/f/a.toml"), "Send", Some(place.clone())).unwrap();
        assert_eq!(load(&home, Path::new("/f/a.toml"))["Send"], place);
        assert!(load(&home, Path::new("/f/b.toml")).is_empty(), "another flow must not get it");
        assert!(!place.words().contains("secret"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(home.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let open = Place::Webhook { url: "http://a.com/".parse().unwrap() };
        assert!(save(&home, Path::new("/f/a.toml"), "Send", Some(open)).is_err(), "readable on the way");
        forget(&home, Path::new("/f/a.toml")).unwrap();
        assert!(load(&home, Path::new("/f/a.toml")).is_empty());
        std::fs::remove_dir_all(&home).unwrap();
    }
}
