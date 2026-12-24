//! Where agents on this computer come in: a socket in the `profile` folder, which only this user of the computer can
//! open. `9flow mcp` and the commands of `cli.rs` are thin clients of the 9Flow that is running, so they share its
//! window, sign-ins, flows and the person's decisions. If none is running, they start one without a window.
//!
//! Left out on purpose: a network port. Any website open on this computer could try to reach one.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rmcp::ServiceExt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use winit::event_loop::EventLoopProxy;

use crate::AppEvent;
use crate::limits::{Limits, Permissions};
use crate::mcp::Server;

/// Short, because the system allows about 100 letters. The home folder is the current one.
const SOCKET: &str = "profile/9flow.sock";
const STARTS_WITHIN: Duration = Duration::from_secs(30);
const HELLO_MAX: u64 = 4 * 1024 * 1024;

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hello {
    pub wants: Wants,
    /// The name an agent gives itself. MCP clients give it later.
    pub who: String,
    /// Limits for this visit. They can only narrow what the person allows.
    pub local: Vec<url::Url>,
    pub permissions: Permissions,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Wants {
    /// To see the window.
    #[default]
    Show,
    Mcp,
    Call {
        tool: String,
        args: Map<String, Value>,
    },
}

/// Names of agents the person has let in until 9Flow quits.
pub type LetIn = Arc<Mutex<HashSet<String>>>;

/// Waits for visitors until 9Flow quits. Only the window that has the profile may call this.
pub async fn listen(proxy: EventLoopProxy<AppEvent>) -> Result<(), String> {
    // Left over from a crash. The lock on the profile makes sure that no other 9Flow is using it.
    let _ = std::fs::remove_file(SOCKET);
    let socket = tokio::net::UnixListener::bind(SOCKET).map_err(|e| format!("{SOCKET}: {e}"))?;
    let let_in = LetIn::default();
    loop {
        let (stream, _) = socket.accept().await.map_err(|e| format!("{SOCKET}: {e}"))?;
        tokio::spawn(visit(stream, proxy.clone(), let_in.clone()));
    }
}

async fn visit(stream: tokio::net::UnixStream, proxy: EventLoopProxy<AppEvent>, let_in: LetIn) {
    let (from, mut to) = stream.into_split();
    let mut from = tokio::io::BufReader::new(from);
    let mut line = String::new();
    if (&mut from).take(HELLO_MAX).read_line(&mut line).await.is_err() {
        return;
    }
    let hello: Hello = match serde_json::from_str(&line) {
        Ok(hello) => hello,
        Err(e) => {
            let _ =
                to.write_all(answer(Err(format!("9Flow and this command do not fit together: {e}"))).as_bytes()).await;
            return;
        }
    };
    let limits = Limits { local: hello.local, permissions: hello.permissions, ..Default::default() };
    let server = Server::new(proxy.clone(), limits.into(), hello.who, let_in);
    match hello.wants {
        Wants::Show => drop(proxy.send_event(AppEvent::Show)),
        Wants::Mcp => {
            let ended = match server.clone().serve((from, to)).await {
                Ok(service) => service.waiting().await.map(drop).map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            if let Err(e) = ended {
                eprintln!("MCP connection ended: {e}");
            }
            server.leave();
        }
        Wants::Call { tool, args } => {
            let mut more = [0];
            let result = tokio::select! {
                result = server.call(&tool, args) => result,
                // The command was stopped, so nobody waits for the answer.
                _ = from.read(&mut more) => return,
            };
            let _ = to.write_all(answer(result).as_bytes()).await;
        }
    }
}

fn answer(result: Result<String, String>) -> String {
    let body = match result {
        // Some answers are JSON already. As text inside JSON they would be hard to use.
        Ok(text) => {
            let value = serde_json::from_str(&text).ok().filter(|v: &Value| v.is_object() || v.is_array());
            json!({"ok": true, "result": value.unwrap_or(Value::String(text))})
        }
        Err(e) => json!({"ok": false, "error": e}),
    };
    body.to_string() + "\n"
}

/// Shows the window of the 9Flow that is running already, if there is one.
pub fn show_running() -> bool {
    UnixStream::connect(SOCKET).is_ok_and(|mut s| greet(&mut s, &Hello::default()).is_ok())
}

fn greet(stream: &mut UnixStream, hello: &Hello) -> Result<(), String> {
    let line = serde_json::to_string(hello).map_err(|e| e.to_string())? + "\n";
    stream.write_all(line.as_bytes()).map_err(|e| e.to_string())
}

/// Reaches the running 9Flow, or starts it.
fn enter(hello: &Hello) -> Result<UnixStream, String> {
    let mut stream = match UnixStream::connect(SOCKET) {
        Ok(stream) => stream,
        Err(_) => start()?,
    };
    greet(&mut stream, hello)?;
    Ok(stream)
}

fn start() -> Result<UnixStream, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let home = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut command = Command::new(exe);
    command.arg("--background").arg("--home").arg(home);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // It goes on when the agent's own terminal closes.
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|e| format!("9Flow could not start: {e}"))?;
    let since = Instant::now();
    while since.elapsed() < STARTS_WITHIN {
        if let Ok(stream) = UnixStream::connect(SOCKET) {
            return Ok(stream);
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("9Flow could not start ({status})"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("9Flow did not start in time".into())
}

/// `9flow mcp`: joins stdin and stdout to the running 9Flow.
pub fn mcp(hello: &Hello) -> Result<(), String> {
    crate::codex::join(enter(hello)?).map_err(|e| e.to_string())
}

/// One command, and its answer as a line of JSON.
pub fn call(hello: &Hello) -> Result<Value, String> {
    let mut line = String::new();
    BufReader::new(enter(hello)?).read_line(&mut line).map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|_| "9Flow was closed before it answered".into())
}
