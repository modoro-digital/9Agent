//! A bot in one file, `.9bot`, for a backup or another computer: its name, its flows with the person's answers to their
//! inputs, and their schedules. Encrypted with a password.
//!
//! Left out on purpose: sign-ins, which would hand every account to whoever learns the password, and what the person allowed
//! or where reports go. A file can come from anybody, so an added bot asks before each step such as buy, and its schedules
//! wait until the person turns them on.

use std::collections::BTreeMap;
use std::path::Path;

use argon2::{Algorithm, Argon2, Params, Version};
use chrono::Local;
use serde::{Deserialize, Serialize};

use crate::bots::{self, Bots};
use crate::flow::Flow;
use crate::schedule::{self, Schedule};
use crate::seal::{self, Key};
use crate::share;

pub const EXTENSION: &str = "9bot";
pub const PASSWORD_MIN: usize = 10;
/// The number changes with anything below that an older 9Flow could not read.
const MAGIC: &[u8] = b"9FLOW-BOT-1\n";
const SALT: usize = 16;
const SIZE_MAX: u64 = 16 * 1024 * 1024;
/// 64 MB and three rounds: a moment for the person, and slow for somebody who tries millions of passwords.
const MEMORY_KB: u32 = 64 * 1024;
const ROUNDS: u32 = 3;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct File {
    name: String,
    #[serde(rename = "flow", default)]
    flows: Vec<Packed>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Packed {
    /// As in a shared flow.
    text: String,
    #[serde(default)]
    answers: BTreeMap<String, String>,
    schedule: Option<Schedule>,
}

/// What a file holds, for the person to look at before it is added.
pub struct Bot {
    pub name: String,
    pub flows: Vec<(Flow, Option<Schedule>)>,
}

pub fn write(bot: &Bot, password: &str) -> Result<Vec<u8>, String> {
    if password.chars().count() < PASSWORD_MIN {
        return Err(format!("Choose a password of at least {PASSWORD_MIN} letters."));
    }
    let pack = |(flow, schedule): &(Flow, Option<Schedule>)| {
        let answers = flow.values.clone();
        Ok(Packed { text: share::export(flow)?, answers, schedule: schedule.clone() })
    };
    let flows = bot.flows.iter().map(pack).collect::<Result<_, String>>()?;
    let text = toml::to_string(&File { name: bot.name.clone(), flows }).map_err(|e| e.to_string())?;
    let mut salt = [0; SALT];
    aws_lc_rs::rand::fill(&mut salt).map_err(|_| "no random numbers")?;
    let sealed = seal::seal(&key(password, &salt)?, EXTENSION, text.into_bytes());
    Ok([MAGIC, &salt, &sealed].concat())
}

pub fn read(path: &Path, password: &str) -> Result<Bot, String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > SIZE_MAX {
        return Err("This file is too large to be a bot.".into());
    }
    parse(&std::fs::read(path).map_err(|e| e.to_string())?, password)
}

fn parse(bytes: &[u8], password: &str) -> Result<Bot, String> {
    let rest = bytes.strip_prefix(MAGIC).ok_or("This is not a bot file, or a newer 9Flow made it.")?;
    let (salt, sealed) = rest.split_at_checked(SALT).ok_or("The file is not complete.")?;
    let text =
        seal::open(&key(password, salt)?, EXTENSION, sealed).ok_or("The password is wrong, or the file is damaged.")?;
    let file: File = String::from_utf8(text)
        .map_err(|e| e.to_string())
        .and_then(|t| toml::from_str(&t).map_err(|e| e.to_string()))?;
    let unpack = |packed: Packed| {
        let mut flow = share::read(&packed.text)?;
        flow.values = packed.answers.into_iter().filter(|(input, _)| flow.inputs.contains(input)).collect();
        // Whoever made the file decided about their own computer, not about this one.
        let ours = |s| Schedule { paused: true, show: false, by: "you".into(), last: Local::now(), ..s };
        let schedule = packed.schedule.map(ours);
        schedule.as_ref().map(Schedule::check).transpose()?;
        Ok((flow, schedule))
    };
    Ok(Bot { name: file.name, flows: file.flows.into_iter().map(unpack).collect::<Result<_, String>>()? })
}

fn key(password: &str, salt: &[u8]) -> Result<Key, String> {
    let mut key = Key::default();
    let params = Params::new(MEMORY_KB, ROUNDS, 1, Some(key.len())).expect("these are allowed");
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    argon.hash_password_into(password.as_bytes(), salt, &mut key).map_err(|e| e.to_string())?;
    Ok(key)
}

/// Makes the bot and its flows here and returns its id. Names that are taken get a number.
pub fn add(bot: &Bot, home: &Path, mut taken: Vec<String>) -> Result<String, String> {
    let id = bots::add(home)?;
    let all: Bots = bots::load(home)?;
    let names: Vec<_> = all.all.iter().filter(|b| b.id != id).map(|b| b.name.clone()).collect();
    bots::rename(home, &id, &free(&bot.name, &names))?;
    for (flow, schedule) in &bot.flows {
        let mut flow = flow.clone();
        flow.name = free(&flow.name, &taken);
        taken.push(flow.name.clone());
        let path = share::add(&flow, &home.join("flows"))?;
        bots::give(home, &path, &id)?;
        for (input, value) in &flow.values {
            share::save_input(home, &path, input, value)?;
        }
        if let Some(schedule) = schedule {
            let _still = schedule::hold();
            schedule::save(home, &path, Some(schedule.clone()))?;
        }
    }
    Ok(id)
}

fn free(name: &str, taken: &[String]) -> String {
    let numbered = (2..).map(|n| format!("{name} {n}"));
    std::iter::once(name.to_owned())
        .chain(numbered)
        .find(|n| !taken.contains(n))
        .expect("there is always a free number")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOW: &str = "name = \"Prices\"\ninputs = [\"City\"]\npictures = true\n[[step]]\ndo = \"open\"\n\
        name = \"Open\"\nurl = \"https://example.com/{City}\"\n[[step]]\ndo = \"read\"\nname = \"Read\"\nprompt = \"Read\"\n";

    fn bot() -> Bot {
        let mut flow = crate::flow::parse(FLOW).unwrap();
        flow.values.insert("City".into(), "Hanoi".into());
        let schedule = Schedule {
            at: vec!["09:00".into()],
            every: None,
            days: vec![],
            paused: false,
            show: false,
            by: "somebody".into(),
            last: Local::now(),
        };
        Bot { name: "Sales".into(), flows: vec![(flow, Some(schedule))] }
    }

    #[test]
    fn only_the_password_opens_it() {
        let bytes = write(&bot(), "a long password").unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("Sales"));
        assert!(parse(&bytes, "another password").is_err());
        let mut changed = bytes.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(parse(&changed, "a long password").is_err());
        assert!(write(&bot(), "short").is_err());
        assert_eq!(parse(&bytes, "a long password").unwrap().name, "Sales");
    }

    #[test]
    fn an_added_bot_does_nothing_the_person_has_not_allowed_here() {
        let bot = parse(&write(&bot(), "a long password").unwrap(), "a long password").unwrap();
        let (flow, schedule) = &bot.flows[0];
        assert!(!flow.pictures && flow.approvals == Default::default());
        assert_eq!(flow.values["City"], "Hanoi");
        let schedule = schedule.as_ref().unwrap();
        assert!(schedule.paused);
        assert_eq!((schedule.by.as_str(), schedule.at[0].as_str()), ("you", "09:00"));
    }

    #[test]
    fn names_stay_apart() {
        let taken = ["Prices".to_owned(), "Prices 2".to_owned()];
        assert_eq!(free("Prices", &taken), "Prices 3");
        assert_eq!(free("News", &taken), "News");
    }
}
