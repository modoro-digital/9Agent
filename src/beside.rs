//! What the person set for a flow, kept in files beside the flows and not inside them, so a flow somebody else made never
//! brings its own, and one that is given away does not take it along.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// By the flow's file, then by the name of a step or an input.
type All<T> = BTreeMap<PathBuf, BTreeMap<String, T>>;

/// A file that cannot be read counts as nothing set.
pub fn load<T: DeserializeOwned>(home: &Path, file: &str, flow: &Path) -> BTreeMap<String, T> {
    let all: All<T> = read(home, file).unwrap_or_else(|e| {
        eprintln!("{e}. It is left out.");
        All::new()
    });
    key(flow).ok().and_then(|k| all.into_iter().find(|(p, _)| *p == k)).map(|(_, set)| set).unwrap_or_default()
}

pub fn save<T: DeserializeOwned + Serialize>(
    home: &Path,
    file: &str,
    flow: &Path,
    name: &str,
    value: Option<T>,
) -> Result<(), String> {
    let mut all: All<T> = read(home, file)?;
    let set = all.entry(key(flow)?).or_default();
    match value {
        Some(value) => drop(set.insert(name.to_owned(), value)),
        None => drop(set.remove(name)),
    }
    write(home, file, all)
}

/// For a new flow at a place where another one was.
pub fn forget<T: DeserializeOwned + Serialize>(home: &Path, file: &str, flow: &Path) -> Result<(), String> {
    let mut all: All<T> = read(home, file)?;
    if all.remove(&key(flow)?).is_some() { write(home, file, all) } else { Ok(()) }
}

fn key(flow: &Path) -> Result<PathBuf, String> {
    std::path::absolute(flow).map_err(|e| e.to_string())
}

fn read<T: DeserializeOwned>(home: &Path, file: &str) -> Result<All<T>, String> {
    match std::fs::read_to_string(home.join(file)) {
        // The error of the parser would show the line, and with it perhaps a secret address.
        Ok(text) => toml::from_str(&text).map_err(|_| format!("{file} is damaged")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(All::new()),
        Err(e) => Err(format!("{file}: {e}")),
    }
}

fn write<T: Serialize>(home: &Path, file: &str, mut all: All<T>) -> Result<(), String> {
    all.retain(|_, set| !set.is_empty());
    let text = toml::to_string(&all).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // Some of it is secret, such as webhook addresses.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let open = options.open(home.join(file));
    open.and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes())).map_err(|e| format!("{file}: {e}"))
}
