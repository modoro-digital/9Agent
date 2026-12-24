//! Runs an agent on GPT through the person's own Codex CLI and ChatGPT sign-in, so no API key is needed.
//!
//! Codex keeps the conversation; 9Agent gives it one tab. Codex starts `9agent bridge SOCKET` as an MCP server,
//! which only passes bytes to this process, where `TabServer` answers for that tab alone.
//!
//! Left out on purpose: reading Codex's sign-in files. Only the official CLI touches them.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
    Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData, ServerHandler, ServiceExt};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use winit::event_loop::EventLoopProxy;

use crate::AppEvent;
use crate::agent::{self, End, Job, Kit, Outcome, ToolCall};

/// Websites can steer the model, so it gets the tab and nothing else of this computer: no commands, files,
/// images, plugins, or other agents. The read-only sandbox stays on underneath in case one is missed.
const OFF: &[&str] = &[
    "shell_tool",
    "unified_exec",
    "view_image",
    "apps",
    "plugins",
    "remote_plugin",
    "hooks",
    "memories",
    "multi_agent",
    "goals",
    "image_generation",
    "browser_use",
    "browser_use_external",
    "browser_use_full_cdp_access",
    "in_app_browser",
    "computer_use",
    "skill_search",
    "skill_mcp_dependency_install",
    "tool_suggest",
    "sleep_tool",
    "workspace_dependencies",
];

#[derive(Clone)]
struct TabServer {
    job: Job,
    proxy: EventLoopProxy<AppEvent>,
    steps: Arc<AtomicUsize>,
    /// Gets the report or reply that ends the run.
    end: mpsc::UnboundedSender<Result<End, String>>,
}

impl ServerHandler for TabServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = agent::tools(self.job.kit).into_iter();
        let tools = tools.map(|(name, about, s)| Tool::new(name, about, s.as_object().cloned().unwrap_or_default()));
        Ok(ListToolsResult::with_all_items(tools.collect()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if self.steps.fetch_add(1, Ordering::Relaxed) >= self.job.kit.max_steps() {
            let _ = self.end.send(Err(agent::out_of_steps(self.job.kit)));
        }
        let input = request.arguments.unwrap_or_default().into();
        let call = ToolCall { id: String::new(), name: request.name.into_owned(), input };
        let _wake = crate::mcp::WakeOnDrop(self.proxy.clone());
        // Without this, a step Codex withdrew would still wait for a yes, and run on it.
        let outcome = tokio::select! {
            outcome = agent::carry_out(&self.job, &call, &self.proxy) => outcome,
            () = context.ct.cancelled() => Outcome::Answer(Err("Cancelled".into())),
        };
        let result = match outcome {
            Outcome::Answer(result) => result,
            Outcome::End(end) => {
                let _ = self.end.send(Ok(end));
                Ok("The task is finished.".into())
            }
        };
        Ok(crate::mcp::reply(result))
    }
}

/// A folder only this user can open, holding the socket. Removed with everything in it at the end.
struct PrivateDir(PathBuf);

impl PrivateDir {
    fn new() -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("9agent-{}-{n}", std::process::id()));
        // Fails if it exists, so nobody can prepare a folder for us.
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("could not remove {}: {e}", self.0.display());
        }
    }
}

/// Ends Codex and the programs it started. The `codex` command is a wrapper, so ending only it is not enough.
struct Group(u32);

impl Drop for Group {
    fn drop(&mut self) {
        let _ = std::process::Command::new("/bin/kill")
            .args(["-TERM", "--", &format!("-{}", self.0)])
            .stderr(Stdio::null())
            .status();
    }
}

pub async fn run(job: &Job, prompt: &str, model: &str, proxy: &EventLoopProxy<AppEvent>) -> Result<End, String> {
    let dir = PrivateDir::new().map_err(|e| format!("No private folder for Codex: {e}"))?;
    let socket = dir.0.join("s");
    let listener = tokio::net::UnixListener::bind(&socket).map_err(|e| e.to_string())?;
    let (end, mut done) = mpsc::unbounded_channel();
    let server = TabServer { job: job.clone(), proxy: proxy.clone(), steps: Arc::default(), end };
    let serve = async {
        // Dropping the set ends every connection with this run.
        let mut connections = tokio::task::JoinSet::new();
        while let Ok((stream, _)) = listener.accept().await {
            let server = server.clone();
            connections.spawn(async move {
                if let Ok(service) = server.serve(stream).await {
                    let _ = service.waiting().await;
                }
            });
        }
    };

    let mut child = command(&dir.0, &socket, model)?.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "Codex is not installed. See https://developers.openai.com/codex/cli".into(),
        _ => format!("Codex did not start: {e}"),
    })?;
    let _group = child.id().map(Group);
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(prompt.as_bytes()).await.map_err(|e| e.to_string())?;
    }
    tokio::select! {
        biased;
        Some(result) = done.recv() => result,
        output = child.wait_with_output() => {
            let output = output.map_err(|e| e.to_string())?;
            let words = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            // It may answer in plain words instead of calling reply.
            if job.kit == Kit::Teach && output.status.success() && !words.is_empty() {
                return Ok(End::Reply(words));
            }
            // The last words are the model's answer, or else Codex's own error.
            let text = if output.stdout.trim_ascii().is_empty() { output.stderr } else { output.stdout };
            let text = String::from_utf8_lossy(&text);
            let tail: Vec<_> = text.trim().chars().rev().take(400).collect();
            Err(format!("Codex ended early: {}", tail.into_iter().rev().collect::<String>()))
        }
        () = serve => Err("The link to Codex broke".into()),
    }
}

fn command(dir: &Path, socket: &Path, model: &str) -> Result<tokio::process::Command, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // JSON strings are valid TOML strings, which is what -c expects.
    let text = |p: &Path| serde_json::Value::from(p.to_string_lossy()).to_string();
    let mut codex = tokio::process::Command::new("codex");
    // The person's own config may add tools and servers, so it is ignored; the sign-in still works.
    codex.args(["exec", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check"]);
    codex.args(["--sandbox", "read-only", "--color", "never", "--cd"]).arg(dir);
    let mut set = |value: String| {
        codex.args(["-c", &value]);
    };
    for feature in OFF {
        set(format!("features.{feature}=false"));
    }
    set("web_search=\"disabled\"".into());
    set(format!("mcp_servers.tab.command={}", text(&exe)));
    set(format!("mcp_servers.tab.args=[\"bridge\",{}]", text(socket)));
    set("mcp_servers.tab.required=true".into());
    // 9Agent asks the person itself, in its window, and they may take a while.
    set("mcp_servers.tab.default_tools_approval_mode=\"approve\"".into());
    set("mcp_servers.tab.tool_timeout_sec=3600".into());
    if !model.is_empty() {
        codex.args(["--model", model]);
    }
    codex.arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    codex.process_group(0).kill_on_drop(true);
    Ok(codex)
}

/// `9agent bridge SOCKET`: joins stdin and stdout to the window's socket.
pub fn bridge(socket: &str) -> std::io::Result<()> {
    let stream = std::os::unix::net::UnixStream::connect(socket)?;
    let (mut from, mut to) = (stream.try_clone()?, stream);
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut to);
        let _ = to.shutdown(std::net::Shutdown::Write);
    });
    let mut out = std::io::stdout();
    let mut buffer = [0; 16 * 1024];
    loop {
        let n = std::io::Read::read(&mut from, &mut buffer)?;
        if n == 0 {
            return Ok(());
        }
        std::io::Write::write_all(&mut out, &buffer[..n])?;
        std::io::Write::flush(&mut out)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_gets_no_tools_beyond_the_tab() {
        let command = command(Path::new("/tmp/x"), Path::new("/tmp/x/s"), "").unwrap();
        let args: Vec<_> = command.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        for needed in [
            "--ignore-user-config",
            "read-only",
            "features.shell_tool=false",
            "features.unified_exec=false",
            "features.view_image=false",
            "features.apps=false",
            "web_search=\"disabled\"",
        ] {
            assert!(args.iter().any(|a| a == needed), "{needed}");
        }
        assert!(!args.iter().any(|a| a.contains("dangerously") || a == "--approve-for-me"));
    }

    #[test]
    fn the_socket_folder_is_private_and_removed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = PrivateDir::new().unwrap();
        let path = dir.0.clone();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o700);
        drop(dir);
        assert!(!path.exists());
    }
}
