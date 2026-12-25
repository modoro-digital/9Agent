//! When flows run by themselves, while 9Flow is open. Kept in `schedules.toml` beside the flows and not inside them, so
//! a flow somebody else made never starts on its own.
//!
//! A time missed because the computer slept or 9Flow was closed is made up for once, not once per missed time.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use chrono::{DateTime, Datelike, Days, Local, NaiveTime, TimeDelta, Weekday};
use serde::{Deserialize, Serialize};

use crate::lang::tr;

const FILE: &str = "schedules.toml";
/// Shorter would load the site more than it helps, and runs would hardly end in between.
const EVERY_MIN: u32 = 5;
/// Later than this, a missed run is left out: yesterday's morning report is of no use tonight.
const LATE_MAX: TimeDelta = TimeDelta::hours(12);

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    /// Times of day, such as "09:00", in the computer's time zone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<String>,
    /// Or every so many minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<u32>,
    /// "mon" to "sun". Empty means every day.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<Weekday>,
    #[serde(default)]
    pub paused: bool,
    /// Shows the window while it runs. Otherwise the window only comes if something is wrong or the person is needed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show: bool,
    /// Who set it: the person, or the name an agent outside 9Flow gave.
    pub by: String,
    /// When it last started a run. At first, when it was set.
    pub last: DateTime<Local>,
}

impl Schedule {
    pub fn check(&self) -> Result<(), String> {
        match (self.at.is_empty(), self.every) {
            (true, None) => return Err("Give a time, such as 09:00.".into()),
            (false, Some(_)) => return Err("Choose times of day or every so many minutes, not both.".into()),
            (true, Some(n)) if !(EVERY_MIN..=24 * 60).contains(&n) => {
                return Err(format!("Choose between {EVERY_MIN} minutes and 24 hours."));
            }
            _ => {}
        }
        self.times().map(|_| ())
    }

    fn times(&self) -> Result<Vec<NaiveTime>, String> {
        let time = |t: &String| {
            NaiveTime::parse_from_str(t.trim(), "%H:%M").map_err(|_| format!("\"{t}\" is not a time such as 09:00"))
        };
        self.at.iter().map(time).collect()
    }

    fn on(&self, day: Weekday) -> bool {
        self.days.is_empty() || self.days.contains(&day)
    }

    /// The first time after `after`, or `None` if it never runs.
    pub fn next(&self, after: DateTime<Local>) -> Option<DateTime<Local>> {
        if let Some(minutes) = self.every {
            let next = after + TimeDelta::minutes(minutes.max(EVERY_MIN).into());
            let day = (0..8).find_map(|n| next.checked_add_days(Days::new(n)).filter(|d| self.on(d.weekday())))?;
            // On a later day, it begins with that day.
            return if day == next { Some(next) } else { local(day.date_naive().and_time(NaiveTime::MIN)) };
        }
        let mut times = self.times().ok()?;
        times.sort();
        (0..=8).find_map(|n| {
            let day = after.date_naive().checked_add_days(Days::new(n))?;
            if !self.on(day.weekday()) {
                return None;
            }
            times.iter().filter_map(|t| local(day.and_time(*t))).find(|t| *t > after)
        })
    }

    /// Whether a run should start now.
    pub fn due(&self, now: DateTime<Local>) -> bool {
        // Of several missed times, only the latest can still count.
        let from = self.last.max(now - LATE_MAX);
        !self.paused && self.next(from).is_some_and(|t| t <= now)
    }

    /// For people, such as "Mon, Tue at 09:00".
    pub fn words(&self) -> String {
        let days: Vec<_> = self.days.iter().map(|d| day(*d)).collect();
        let days = if days.is_empty() { tr!("Every day").to_owned() } else { days.join(", ") };
        match self.every {
            Some(n) if n % 60 == 0 => tr!("{}, every {} h", days, n / 60),
            Some(n) => tr!("{}, every {} min", days, n),
            None => tr!("{} at {}", days, self.at.join(", ")),
        }
    }
}

/// In a few letters.
pub fn day(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => tr!("Mon"),
        Weekday::Tue => tr!("Tue"),
        Weekday::Wed => tr!("Wed"),
        Weekday::Thu => tr!("Thu"),
        Weekday::Fri => tr!("Fri"),
        Weekday::Sat => tr!("Sat"),
        Weekday::Sun => tr!("Sun"),
    }
}

/// Where a clock change skips a time, the hour after it.
fn local(time: chrono::NaiveDateTime) -> Option<DateTime<Local>> {
    let at = |t: chrono::NaiveDateTime| t.and_local_timezone(Local).earliest();
    at(time).or_else(|| at(time + TimeDelta::hours(1)))
}

/// By the flow's file.
pub type All = BTreeMap<PathBuf, Schedule>;

pub fn load(home: &Path) -> Result<All, String> {
    let all: All = match std::fs::read_to_string(home.join(FILE)) {
        Ok(text) => toml::from_str(&text).map_err(|e| format!("{FILE}: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => All::new(),
        Err(e) => return Err(format!("{FILE}: {e}")),
    };
    for (path, s) in &all {
        s.check().map_err(|e| format!("{FILE}: {}: {e}", path.display()))?;
    }
    Ok(all)
}

/// Held while a flow and its schedule are looked at or changed together: agents outside do that on other threads than the
/// window, and a flow that was changed must not start by itself before its next test.
static WRITES: Mutex<()> = Mutex::new(());

pub fn hold() -> MutexGuard<'static, ()> {
    WRITES.lock().expect("never held across a panic")
}

/// Sets, or with `None` removes, the schedule of one flow.
pub fn save(home: &Path, flow: &Path, schedule: Option<Schedule>) -> Result<(), String> {
    let mut all = load(home)?;
    let key = std::path::absolute(flow).map_err(|e| e.to_string())?;
    match schedule {
        Some(s) => {
            s.check()?;
            all.insert(key, s);
        }
        None => drop(all.remove(&key)),
    }
    let text = toml::to_string(&all).map_err(|e| e.to_string())?;
    // Written beside it first: half a file after a crash would stop every schedule.
    let new = home.join(format!("{FILE}.new"));
    std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, home.join(FILE))).map_err(|e| e.to_string())
}

/// For a new flow at a place where another one was: it must not start by itself.
pub fn forget(home: &Path, flow: &Path) -> Result<(), String> {
    let key = std::path::absolute(flow).map_err(|e| e.to_string())?;
    if load(home)?.contains_key(&key) { save(home, flow, None) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(day: u32, hour: u32, minute: u32) -> DateTime<Local> {
        // 7 December 2026 is a Monday.
        Local.with_ymd_and_hms(2026, 12, day, hour, minute, 0).unwrap()
    }

    fn daily(times: &[&str], last: DateTime<Local>) -> Schedule {
        let at = times.iter().map(|t| (*t).to_owned()).collect();
        Schedule { at, every: None, days: vec![], paused: false, show: false, by: "you".into(), last }
    }

    #[test]
    fn it_runs_once_at_its_time() {
        let mut s = daily(&["09:00", "17:30"], at(7, 10, 0));
        assert!(!s.due(at(7, 17, 29)));
        assert!(s.due(at(7, 17, 30)));
        s.last = at(7, 17, 30);
        assert!(!s.due(at(7, 17, 31)), "it has run already");
        assert_eq!(s.next(s.last), Some(at(8, 9, 0)));
        s.paused = true;
        assert!(!s.due(at(8, 9, 0)));
    }

    #[test]
    fn a_time_missed_asleep_is_made_up_for_once_and_not_too_late() {
        let mut s = daily(&["09:00"], at(1, 9, 0));
        assert!(s.due(at(7, 11, 0)), "the computer woke up at eleven");
        s.last = at(7, 11, 0);
        assert!(!s.due(at(7, 11, 1)), "six missed days are not six runs");
        s.last = at(1, 9, 0);
        assert!(!s.due(at(7, 23, 0)), "too late for the morning");
    }

    #[test]
    fn it_keeps_to_its_days() {
        let s = Schedule { days: vec![Weekday::Mon, Weekday::Fri], ..daily(&["09:00"], at(7, 9, 0)) };
        assert_eq!(s.next(at(7, 9, 0)), Some(at(11, 9, 0)));
        let s = Schedule { at: vec![], every: Some(120), ..s };
        assert_eq!(s.next(at(7, 9, 0)), Some(at(7, 11, 0)));
        assert_eq!(s.next(at(7, 23, 0)), Some(at(11, 0, 0)), "Tuesday is not one of its days");
    }

    #[test]
    fn schedules_are_kept_per_flow_and_checked() {
        let home = std::env::temp_dir().join(format!("9flow-schedule-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let flow = home.join("flows/a.toml");
        let s = Schedule { days: vec![Weekday::Tue], ..daily(&["08:15"], at(7, 9, 0)) };
        save(&home, &flow, Some(s.clone())).unwrap();
        assert_eq!(load(&home).unwrap()[&flow], s);
        for bad in [daily(&["25:00"], s.last), daily(&[], s.last), Schedule { every: Some(1), at: vec![], ..s }] {
            assert!(save(&home, &flow, Some(bad)).is_err());
        }
        save(&home, &flow, None).unwrap();
        assert!(load(&home).unwrap().is_empty());
        std::fs::remove_dir_all(home).unwrap();
    }
}
