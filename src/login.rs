//! Starting 9Flow with the computer, as a login item of macOS that only this user has. Off until the person turns it on.

use std::path::{Path, PathBuf};

const NAME: &str = "com.modoro.9flow";

fn file() -> Result<PathBuf, String> {
    let home = std::env::home_dir().ok_or("there is no home folder")?;
    Ok(home.join("Library/LaunchAgents").join(format!("{NAME}.plist")))
}

pub fn is_on() -> bool {
    file().is_ok_and(|f| f.exists())
}

pub fn set(on: bool) -> Result<(), String> {
    let file = file()?;
    if !on {
        return std::fs::remove_file(&file).map_err(|e| e.to_string());
    }
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let home = std::env::current_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(file.parent().expect("it is in a folder")).map_err(|e| e.to_string())?;
    std::fs::write(&file, item(&program, &home)).map_err(|e| e.to_string())
}

/// Follows 9Flow if it was moved since. A second 9Flow, with a home folder of its own, leaves the login item alone.
pub fn refresh() -> Result<(), String> {
    let home = std::env::current_dir().map_err(|e| e.to_string())?;
    let now = std::fs::read_to_string(file()?).unwrap_or_default();
    if now.contains(&format!("<string>{}</string>", text(&home))) { set(true) } else { Ok(()) }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn item(program: &Path, home: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{NAME}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{}</string>
		<string>--background</string>
		<string>--home</string>
		<string>{}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>ProcessType</key>
	<string>Interactive</string>
</dict>
</plist>
"#,
        text(program),
        text(home)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_accepts_the_login_item() {
        let file = std::env::temp_dir().join(format!("9flow-login-{}.plist", std::process::id()));
        std::fs::write(&file, item(Path::new("/Applications/A & B.app/9flow"), Path::new("/Users/x/<home>"))).unwrap();
        let ok = std::process::Command::new("/usr/bin/plutil").arg("-lint").arg(&file).status().unwrap();
        let args = std::process::Command::new("/usr/bin/plutil")
            .args(["-extract", "ProgramArguments", "json", "-o", "-"])
            .arg(&file)
            .output()
            .unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(ok.success());
        let args: Vec<String> = serde_json::from_slice(&args.stdout).unwrap();
        assert_eq!(args, ["/Applications/A & B.app/9flow", "--background", "--home", "/Users/x/<home>"]);
    }
}
