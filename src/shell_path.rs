//! Finds the programs the person has installed, such as Codex. A program started from the Finder or at login gets only
//! macOS's own folders, while version managers such as nvm add theirs in the settings of the shell.

use std::process::{Command, Stdio};
use std::time::Duration;

const MARK: &str = "9flow-path:";
/// Some shells load a lot. 9Flow starts without the answer rather than keep the person waiting.
const WAIT: Duration = Duration::from_secs(4);

/// Must run before any other thread does.
pub fn fix() {
    if crate::app::on_path("codex") {
        return;
    }
    let shell = std::env::var("SHELL").unwrap_or("/bin/zsh".into());
    let (send, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let ask = format!("echo {MARK}$PATH");
        let out = Command::new(shell).args(["-ilc", &ask]).stdin(Stdio::null()).stderr(Stdio::null()).output();
        let _ = send.send(out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default());
    });
    let said = answer.recv_timeout(WAIT).unwrap_or_default();
    if let Some(path) = found(&said) {
        // SAFETY: the only other thread is the one above, which does not touch the environment of this program.
        unsafe { std::env::set_var("PATH", path) };
    }
}

/// The shell's settings may print other things too.
fn found(said: &str) -> Option<&str> {
    said.lines().find_map(|l| l.split_once(MARK)).map(|(_, path)| path.trim()).filter(|p| p.contains('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_greeting_from_the_shell_is_not_a_path() {
        assert_eq!(found("Welcome /home\n\x1b[0m9flow-path:/usr/bin:/opt/bin\nbye"), Some("/usr/bin:/opt/bin"));
        assert_eq!(found("Welcome"), None);
        assert_eq!(found("9flow-path:"), None);
    }
}
