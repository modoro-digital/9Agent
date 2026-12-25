//! Bots: each has sign-ins and site data of its own, and the flows that use them. Kept in `bots.toml` beside the flows and
//! not inside them, so a flow that is given away takes neither with it.
//!
//! The first one, `main`, always exists. It has the sign-ins in `profile`; the others have theirs in `bots/<id>`.
//! A flow belongs to one bot. Left out: one flow with two bots. Two copies of it are clearer in the list and in reports.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::profile;

const FILE: &str = "bots.toml";
pub const MAIN: &str = "main";
const NAME_MAX: usize = 40;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bot {
    /// Also the name of its folder, so it never changes.
    pub id: String,
    pub name: String,
    /// File names in `flows`. One that no bot has belongs to the main one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flows: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bots {
    #[serde(rename = "bot")]
    pub all: Vec<Bot>,
}

/// Where a tab keeps its sign-ins.
#[derive(Clone)]
pub struct Seat {
    pub bot: String,
    /// `None` for the engine's own, which is the main bot's.
    pub folder: Option<PathBuf>,
}

impl Default for Bots {
    fn default() -> Self {
        Self { all: vec![Bot { id: MAIN.into(), name: "Main bot".into(), flows: vec![] }] }
    }
}

impl Bots {
    pub fn get(&self, id: &str) -> Option<&Bot> {
        self.all.iter().find(|b| b.id == id)
    }

    pub fn named(&self, name: &str) -> Option<&Bot> {
        self.all.iter().find(|b| b.name == name)
    }

    /// Whose sign-ins a flow uses.
    pub fn of(&self, flow: &Path) -> &Bot {
        let file = file_name(flow);
        self.all.iter().find(|b| b.flows.contains(&file)).unwrap_or(&self.all[0])
    }

    fn check(self) -> Result<Self, String> {
        let plain = |id: &str| !id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        for (i, bot) in self.all.iter().enumerate() {
            if !plain(&bot.id) || self.all[..i].iter().any(|b| b.id == bot.id) {
                return Err(format!("\"{}\" cannot be the id of a bot", bot.id));
            }
        }
        if self.all.first().is_none_or(|b| b.id != MAIN) {
            return Err(format!("the first bot must be \"{MAIN}\""));
        }
        Ok(self)
    }
}

fn file_name(flow: &Path) -> String {
    flow.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// A broken file is an error and not the default: a flow must not run with the wrong bot's sign-ins.
pub fn load(home: &Path) -> Result<Bots, String> {
    let say = |e: &dyn std::fmt::Display| format!("{FILE}: {e}");
    match std::fs::read_to_string(home.join(FILE)) {
        Ok(text) => toml::from_str::<Bots>(&text).map_err(|e| say(&e))?.check().map_err(|e| say(&e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Bots::default()),
        Err(e) => Err(say(&e)),
    }
}

/// The window and agents outside may both write.
fn change<T>(home: &Path, change: impl FnOnce(&mut Bots) -> Result<T, String>) -> Result<T, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut bots = load(home)?;
    let done = change(&mut bots)?;
    let text = toml::to_string(&bots).map_err(|e| e.to_string())?;
    let new = home.join(format!("{FILE}.new"));
    std::fs::write(&new, text)
        .and_then(|()| std::fs::rename(&new, home.join(FILE)))
        .map_err(|e| format!("{FILE}: {e}"))?;
    Ok(done)
}

fn good_name(bots: &Bots, name: &str, id: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
        return Err(format!("Give the bot a name of 1 to {NAME_MAX} letters."));
    }
    match bots.named(name) {
        Some(other) if other.id != id => Err(format!("There is a bot \"{name}\" already.")),
        _ => Ok(name.into()),
    }
}

/// Returns its id.
pub fn add(home: &Path) -> Result<String, String> {
    change(home, |bots| {
        // Never the id of a bot that is gone: its folder may be left, and an agent may still have the person's yes for it.
        let now = chrono::Utc::now().timestamp_millis();
        let id = (now..)
            .map(|n| format!("bot{n}"))
            .find(|id| bots.get(id).is_none() && !home.join("bots").join(id).exists());
        let id = id.expect("there is always a free number");
        let name = (2..).map(|n| format!("Bot {n}")).find(|name| bots.named(name).is_none());
        bots.all.push(Bot { id: id.clone(), name: name.expect("there is always a free number"), flows: vec![] });
        Ok(id)
    })
}

pub fn rename(home: &Path, id: &str, name: &str) -> Result<(), String> {
    change(home, |bots| {
        let name = good_name(bots, name, id)?;
        bots.all.iter_mut().find(|b| b.id == id).ok_or("This bot is gone.")?.name = name;
        Ok(())
    })
}

/// Its sign-ins are for the caller to delete, once no tab uses them.
pub fn remove(home: &Path, id: &str) -> Result<(), String> {
    change(home, |bots| {
        if id == MAIN {
            return Err("The main bot stays.".into());
        }
        let bot = bots.get(id).ok_or("This bot is gone.")?;
        // With the main one they would run as somebody else, perhaps on a schedule.
        if bot.flows.iter().any(|f| home.join("flows").join(f).exists()) {
            return Err(format!("Give the flows of \"{}\" to another bot first.", bot.name));
        }
        bots.all.retain(|b| b.id != id);
        Ok(())
    })
}

pub fn give(home: &Path, flow: &Path, id: &str) -> Result<(), String> {
    change(home, |bots| {
        let file = file_name(flow);
        bots.all.iter_mut().for_each(|b| b.flows.retain(|f| *f != file));
        let bot = bots.all.iter_mut().find(|b| b.id == id).ok_or("This bot is gone.")?;
        if id != MAIN {
            bot.flows.push(file);
        }
        Ok(())
    })
}

/// Makes its folder, which only this user of the computer can open.
pub fn seat(home: &Path, id: &str) -> Result<Seat, String> {
    let folder = match id {
        MAIN => None,
        _ => {
            profile::private_dir(&home.join("bots"))?;
            let folder = home.join("bots").join(id);
            profile::private_dir(&folder)?;
            Some(std::path::absolute(folder).map_err(|e| e.to_string())?)
        }
    };
    Ok(Seat { bot: id.into(), folder })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("9flow-bots-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("flows")).unwrap();
        home
    }

    #[test]
    fn flows_keep_the_sign_ins_they_had() {
        let home = home("old");
        let bots = load(&home).unwrap();
        assert_eq!(bots.of(Path::new("flows/a.toml")).id, MAIN);
        assert!(seat(&home, MAIN).unwrap().folder.is_none(), "the main bot has what was there before bots");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_flow_never_ends_up_with_another_bot_by_itself() {
        let home = home("own");
        let flow = home.join("flows/a.toml");
        std::fs::write(&flow, "").unwrap();
        let (sales, other) = (add(&home).unwrap(), add(&home).unwrap());
        rename(&home, &sales, "Sales").unwrap();
        give(&home, &flow, &sales).unwrap();
        assert_eq!(load(&home).unwrap().of(&flow).name, "Sales");
        assert!(remove(&home, &sales).is_err(), "its flow would go on with the main bot's sign-ins");
        give(&home, &flow, &other).unwrap();
        assert_eq!(load(&home).unwrap().of(&flow).id, other, "one bot at a time");
        remove(&home, &sales).unwrap();
        std::fs::write(home.join(FILE), "[[bot]]\nid = \"../x\"\nname = \"x\"").unwrap();
        assert!(load(&home).is_err(), "neither a broken file nor a way out of the folder counts as the main bot");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn names_tell_bots_apart_and_old_sign_ins_stay_gone() {
        let home = home("names");
        let id = add(&home).unwrap();
        assert!(rename(&home, &id, " Main bot ").is_err());
        assert!(rename(&home, &id, "").is_err());
        assert!(remove(&home, MAIN).is_err());
        seat(&home, &id).unwrap();
        remove(&home, &id).unwrap();
        assert_ne!(add(&home).unwrap(), id, "the folder of the old one is still there");
        std::fs::remove_dir_all(home.join("bots")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        assert_ne!(add(&home).unwrap(), id, "an agent allowed to use the old one is not allowed to use this one");
        std::fs::remove_dir_all(home).unwrap();
    }
}
