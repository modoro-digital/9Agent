//! Flow files: what the person wants done, in their own words. Either a list of `[[step]]`, as saved from a chat,
//! or one `[[agent]]` per tab.
//!
//! When a flow runs by itself is in `schedule.rs`, and steps that split or run in parallel in `branch.rs`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::approvals::Approvals;
use crate::limits::{Limits, Permissions};
use crate::motion::Motion;
use crate::sends::Place;

/// Which flows agents outside 9Flow made. Beside the flows, since a file could claim anything.
const MAKERS: &str = "makers.toml";
const MAKER: &str = "made by";
const CHANGED: &str = "changed";
/// Anything longer is a second flow with its own schedule: a wait does not outlast 9Flow.
pub const WAIT_MAX: u32 = 24 * 60;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Flow {
    pub name: String,
    /// What differs from person to person: `{City}` in the steps stands for the answer. See `share.rs`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,
    /// What the AI must keep to in every step.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rules: String,
    #[serde(default)]
    pub motion: Motion,
    #[serde(default)]
    pub permissions: Permissions,
    /// Writes the report as plain tables, without a model, when every step read only fields.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plain_report: bool,
    /// Leaves out of a plain report what the last run read too, and sends nothing if nothing is new.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_changes: bool,
    /// Keeps a picture of the page after every step. See `proof.rs`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pictures: bool,
    /// What runs. For a flow of steps, `parse` fills this in from them.
    #[serde(rename = "agent", default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<AgentSpec>,
    #[serde(rename = "step", default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// The file it was read from.
    #[serde(skip)]
    pub path: Option<PathBuf>,
    #[serde(skip)]
    pub approvals: Approvals,
    /// The person's answers, by input.
    #[serde(skip)]
    pub values: BTreeMap<String, String>,
    /// The agent outside 9Flow that made it, if it was not the person.
    #[serde(skip)]
    pub maker: Option<String>,
    /// When an agent outside last changed it.
    #[serde(skip)]
    pub changed: Option<DateTime<Local>>,
}

impl Flow {
    /// Differs once the wording has changed, so a test of the old one no longer counts. What was learned is left out,
    /// because that changes by itself.
    pub fn version(&self) -> u64 {
        // Written out, since Rust's own hash may differ after an update.
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let mut add = |text: &str| {
            for b in text.bytes().chain([0]) {
                hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
        };
        for s in &self.steps {
            add(&format!("{:?}", s.kind));
            for text in [&s.prompt, &s.notes, s.url.as_ref().unwrap_or(&s.name)] {
                add(text);
            }
            // Only where they are used, so that tests from before they existed still count.
            if s.shows.is_some() || s.minutes.is_some() || s.ask_first || s.may_fail {
                add(&format!("{:?}", (&s.shows, s.minutes, s.ask_first, s.may_fail)));
            }
        }
        if !self.rules.is_empty() {
            add(&self.rules);
        }
        for a in self.agents.iter().filter(|_| self.steps.is_empty()) {
            add(&a.start);
            a.steps.iter().for_each(|s| add(s));
        }
        hash
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Open,
    Do,
    Read,
    Fill,
    Ask,
    Report,
    Wait,
    /// Takes one of its paths. This and the next three are explained in `branch.rs`.
    Split,
    /// Does all its paths at once, each in its own tab.
    Parallel,
    Path,
    End,
    /// Passes the report on, to a place that is kept in `sends.toml`.
    Send,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    #[serde(rename = "do")]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The intent, in the person's words.
    #[serde(default)]
    pub prompt: String,
    /// Corrections, exceptions and mistakes to avoid.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    /// Where an `open` step goes, or a path of a parallel part begins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// How long a `wait` step waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    /// Takes this path of a split when the page shows these words, without asking a model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows: Option<String>,
    /// The person looks before it begins.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ask_first: bool,
    /// If it does not work, the flow goes on and the report says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub may_fail: bool,
    /// Whether what to do depends on what the page shows that day, so that a model must look at it every time.
    /// Not said means that nobody knows yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decide: Option<bool>,
    /// How to choose on the day without a model: "first", "last", "lowest" or "highest".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choose: Option<String>,
    /// What a `read` step takes from the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<Take>,
    /// What was done when this last worked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<ScriptStep>,
    /// Where a `send` step goes, once the person has chosen.
    #[serde(skip)]
    pub place: Option<Place>,
}

impl Step {
    pub fn new(kind: Kind, name: &str) -> Self {
        Self {
            kind,
            name: name.into(),
            prompt: String::new(),
            notes: String::new(),
            url: None,
            minutes: None,
            shows: None,
            ask_first: false,
            may_fail: false,
            decide: None,
            choose: None,
            take: None,
            done: vec![],
            place: None,
        }
    }

    /// For messages. By its name, because the file and the editor count differently.
    pub fn called(&self, ix: usize) -> String {
        if self.name.is_empty() { format!("step {} of the file", ix + 1) } else { format!("\"{}\"", self.name) }
    }

    /// Whether it can be done from memory, without a model.
    pub fn repeats(&self) -> bool {
        match self.kind {
            Kind::Report => false,
            Kind::Ask | Kind::Send | Kind::Wait => true,
            Kind::Split | Kind::Parallel | Kind::Path | Kind::End => true,
            Kind::Open if self.url.is_some() => true,
            Kind::Read => self.decide == Some(false),
            Kind::Open | Kind::Do | Kind::Fill if self.done.is_empty() => false,
            Kind::Open | Kind::Do | Kind::Fill => self.decide == Some(false) || self.chooses(),
        }
    }

    /// Whether it ends by choosing from a list, by a rule that is known.
    fn chooses(&self) -> bool {
        self.choose.is_some() && self.done.last().is_some_and(|d| d.rank.is_some())
    }

    /// Turns what was done into the rule the step stands for, if one gives the same result.
    pub fn settle(&mut self) {
        let last = self.done.len().saturating_sub(1);
        for (ix, done) in self.done.iter_mut().enumerate() {
            let ranks = std::mem::take(&mut done.ranks);
            if ix == last && self.choose.is_some() {
                done.rank = ranks.into_iter().find(|r| Some(&r.by) == self.choose.as_ref()).or(done.rank.take());
            }
        }
    }

    /// What the person wants, in their words.
    pub fn wording(&self) -> String {
        let mut out = self.prompt.clone();
        if !self.notes.is_empty() {
            out += &format!(" Notes from the person, which come first: {}", self.notes);
        }
        out
    }

    /// What was done, for the model.
    pub fn recorded(&self) -> String {
        let done: Vec<_> = self.done.iter().map(ScriptStep::words).collect();
        // The words on buttons come from websites.
        format!("<recorded>{}</recorded>", done.join("; ").replace('<', "&lt;"))
    }

    /// What the model is told to do.
    pub fn instructions(&self) -> String {
        let mut out = self.wording();
        if !self.done.is_empty() {
            out += &format!(" What worked last time, if the page is still the same: {}", self.recorded());
        }
        out
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSpec {
    pub name: String,
    /// Page the agent's tab opens first.
    pub start: String,
    pub steps: Vec<String>,
    /// Fixed tool calls that replace the model: a run with no API key and no cost.
    #[serde(default)]
    pub script: Vec<ScriptStep>,
}

/// The fields to read, by their place in the page. See `lists.js`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Take {
    /// Selects the items of a list. Empty means that no fields were found, so the whole text counts.
    pub list: String,
    pub fields: BTreeMap<String, Field>,
    /// Only the first so many.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    /// The person wants some of these rows, by a rule that only a model can follow.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub picked: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Field {
    pub at: String,
    /// Words that always stand before and after the value.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub before: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub after: String,
}

/// One item of a list, by a rule instead of its words.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rank {
    pub list: String,
    /// What to click in the item. Empty for the item itself.
    #[serde(default)]
    pub link: String,
    pub by: String,
    /// The number that is compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
}

/// A part of `lands` that depends on the person's answer. No real address has these signs.
pub const ANY: &str = "{}";

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptStep {
    pub tool: String,
    /// Finds the element by its label, since element numbers change on every page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The words around it, if other elements had the same label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<String>,
    /// Chooses the element on the day, instead of its label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<Rank>,
    /// Every rule that would have chosen the same element, until the step says which one was meant.
    #[serde(skip)]
    pub ranks: Vec<Rank>,
    /// The site and path it led to, with `*` for the parts that hold a number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lands: Option<String>,
    /// Whether the page's address or text was different afterwards.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub changed: bool,
    /// It buys, sends, deletes or the like, so it must never be done a second time to be sure.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub once: bool,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub input: serde_json::Map<String, serde_json::Value>,
}

impl ScriptStep {
    pub fn words(&self) -> String {
        let label = self.label.as_ref().map(|l| format!(" \"{l}\"")).unwrap_or_default();
        let input: Vec<_> = self.input.iter().map(|(k, v)| format!(" {k}={v}")).collect();
        format!("{}{label}{}", self.tool, input.concat())
    }
}

pub fn parse(text: &str) -> Result<Flow, String> {
    let mut flow: Flow = toml::from_str(text).map_err(|e| e.to_string())?;
    match (flow.agents.is_empty(), flow.steps.first()) {
        (true, None) => return Err("a flow needs at least one [[step]] or [[agent]]".into()),
        (false, Some(_)) => return Err("a flow has either [[step]] or [[agent]], not both".into()),
        (true, Some(Step { kind: Kind::Open, url: Some(start), .. })) => {
            let steps = flow.steps.iter().skip(1).map(|s| format!("{}: {}", s.name, s.instructions())).collect();
            flow.agents = vec![AgentSpec { name: "9Flow".into(), start: start.clone(), steps, script: vec![] }];
        }
        (true, Some(_)) => return Err("the first step must be do = \"open\", with a url".into()),
        (false, None) => {}
    }
    crate::branch::check(&flow.steps)?;
    for (ix, step) in flow.steps.iter().enumerate() {
        let wrong = |what: String| Err(format!("{}: {what}", step.called(ix)));
        if let Some(Err(e)) = step.url.as_deref().map(crate::web_url) {
            return wrong(e);
        }
        // They would be passed over in silence.
        if (step.ask_first || step.may_fail) && (ix == 0 || matches!(step.kind, Kind::Path | Kind::End)) {
            return wrong("ask_first and may_fail belong to the steps after the first page, not to a path".into());
        }
        if step.kind == Kind::Wait && !step.minutes.is_some_and(|m| (1..=WAIT_MAX).contains(&m)) {
            return wrong(format!("say how long, from 1 to {WAIT_MAX} minutes"));
        }
    }
    flow.motion.check()?;
    crate::share::check_inputs(&flow)?;
    flow.permissions.check()?;
    for a in &flow.agents {
        let start = crate::web_url(&a.start).map_err(|e| format!("agent \"{}\": {e}", a.name))?;
        let limits = Limits { local: vec![start.clone()], permissions: flow.permissions.clone(), ..Default::default() };
        limits.may_visit(&start).map_err(|e| format!("agent \"{}\" cannot open its start page: {e}", a.name))?;
        if a.steps.is_empty() && a.script.is_empty() {
            return Err(format!("agent \"{}\" has no steps", a.name));
        }
    }
    Ok(flow)
}

/// Writes a new file named after the flow, or replaces `old`, a file the caller wrote before.
pub fn save(flow: &Flow, dir: &Path, old: Option<&Path>) -> Result<PathBuf, String> {
    if flow.name.is_empty() {
        return Err("Give the flow a name first.".into());
    }
    let text = toml::to_string(flow).map_err(|e| e.to_string())?;
    // A flow that cannot be read back is not saved.
    parse(&text)?;
    if let Some(old) = old {
        return std::fs::write(old, text).map(|()| old.to_owned()).map_err(|e| e.to_string());
    }
    let path = write_new(dir, &flow.name, "toml", &text)?;
    let home = Path::new("");
    if let Err(e) = forget(home, &path) {
        // Better no flow than one with another one's approvals or schedule.
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}

/// What the person set for a flow that was at this place before is not meant for the new one.
fn forget(home: &Path, path: &Path) -> Result<(), String> {
    crate::approvals::forget(home, path)?;
    crate::schedule::forget(home, path)?;
    crate::sends::forget(home, path)?;
    crate::share::forget(home, path)?;
    crate::beside::forget::<String>(home, MAKERS, path)
}

pub fn set_maker(home: &Path, path: &Path, who: &str) -> Result<(), String> {
    crate::beside::save(home, MAKERS, path, MAKER, Some(who.to_owned()))?;
    crate::beside::save(home, MAKERS, path, CHANGED, Some(Local::now().to_rfc3339()))
}

/// Adds a step at the end that sends the report, and returns its name.
pub fn add_send(path: &Path, name: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let (text, name) = with_send(&text, name)?;
    std::fs::write(path, text).map(|()| name).map_err(|e| e.to_string())
}

fn with_send(text: &str, name: &str) -> Result<(String, String), String> {
    let flow = parse(text)?;
    let taken = |n: &str| flow.steps.iter().any(|s| s.name == n);
    let names = std::iter::once(name.to_owned()).chain((2..).map(|n| format!("{name} {n}")));
    let name = names.into_iter().find(|n| !taken(n)).expect("there is always a next number");
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let steps = doc.get_mut("step").and_then(|s| s.as_array_of_tables_mut());
    let mut table = toml_edit::Table::new();
    for (key, value) in [("do", "send"), ("name", &name), ("prompt", "Send the report")] {
        table[key] = toml_edit::value(value);
    }
    steps.ok_or("its steps are not written as [[step]]")?.push(table);
    let text = doc.to_string();
    parse(&text)?;
    Ok((text, name))
}

pub fn remove_send(path: &Path, name: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let at = parse(&text)?.steps.iter().position(|s| s.kind == Kind::Send && s.name == name);
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let steps = doc.get_mut("step").and_then(|s| s.as_array_of_tables_mut());
    steps.zip(at).map(|(s, at)| s.remove(at)).ok_or("that step is gone")?;
    std::fs::write(path, doc.to_string()).map_err(|e| e.to_string())
}

/// A name as part of a file's name.
pub fn slug(name: &str) -> String {
    name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect()
}

/// Writes `name.ext`, or `name-2.ext` and so on if taken. Never replaces a file.
pub fn write_new(dir: &Path, name: &str, ext: &str, text: &str) -> Result<PathBuf, String> {
    let slug = slug(name);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for n in 1.. {
        let path = dir.join(if n == 1 { format!("{slug}.{ext}") } else { format!("{slug}-{n}.{ext}") });
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                std::io::Write::write_all(&mut file, text.as_bytes()).map_err(|e| e.to_string())?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    unreachable!()
}

/// Writes only these settings, so the person's comments and layout stay as they are.
pub fn save_settings(path: &Path, settings: &Settings) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    std::fs::write(path, with_settings(&text, settings)?).map_err(|e| e.to_string())
}

/// What the person sets in the panel and the flow file keeps.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub motion: Motion,
    pub permissions: Permissions,
    pub plain_report: bool,
    pub only_changes: bool,
    pub pictures: bool,
}

impl Flow {
    pub fn settings(&self) -> Settings {
        Settings {
            motion: self.motion,
            permissions: self.permissions.clone(),
            plain_report: self.plain_report,
            only_changes: self.only_changes,
            pictures: self.pictures,
        }
    }
}

fn with_settings(text: &str, settings: &Settings) -> Result<String, String> {
    let Settings { motion, permissions, plain_report, only_changes, pictures } = settings;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let mut table = toml_edit::InlineTable::new();
    table.insert("style", motion.style.name().into());
    // Through text, or 1.2 would be written as 1.2000000476837158.
    table.insert("speed", format!("{:.1}", motion.speed).parse::<f64>().expect("a number").into());
    doc["motion"] = toml_edit::value(table);
    let mut table = toml_edit::InlineTable::new();
    table.insert("access", permissions.access.name().into());
    table.insert("sites", permissions.sites.iter().map(String::as_str).collect::<toml_edit::Array>().into());
    if *permissions != Permissions::default() || doc.contains_key("permissions") {
        doc["permissions"] = toml_edit::value(table);
    }
    let all = [("plain_report", *plain_report), ("only_changes", *only_changes), ("pictures", *pictures)];
    for (key, on) in all {
        if on || doc.contains_key(key) {
            doc[key] = toml_edit::value(on);
        }
    }
    let text = doc.to_string();
    // A setting that would make the flow unusable is not saved.
    parse(&text)?;
    Ok(text)
}

/// Remembers what worked for step number `at`, unless the person has changed that step since the run began.
pub fn save_learned(path: &Path, at: usize, step: &Step) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let now = load(path)?;
    let mut step = step.clone();
    if let Some(file) = now.steps.get(at).filter(|_| !now.inputs.is_empty()) {
        // It ran with the person's answers, which do not belong in the file.
        let ran = crate::share::filled(now.clone())?;
        if ran.steps.get(at).is_some_and(|r| (&r.prompt, &r.notes, &r.name) == (&step.prompt, &step.notes, &step.name))
        {
            (step.prompt, step.notes, step.name) = (file.prompt.clone(), file.notes.clone(), file.name.clone());
        }
        crate::share::emptied(&mut step.done, &now.inputs, &now.values);
    }
    std::fs::write(path, with_learned(&text, at, &step)?).map_err(|e| e.to_string())
}

fn with_learned(text: &str, at: usize, step: &Step) -> Result<String, String> {
    #[derive(Serialize)]
    struct Learned<'a> {
        #[serde(skip_serializing_if = "Option::is_none")]
        decide: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        choose: Option<&'a str>,
        done: &'a [ScriptStep],
        #[serde(skip_serializing_if = "Option::is_none")]
        take: Option<&'a Take>,
    }
    let now = parse(text)?;
    let same = |s: &Step| (s.kind, &s.prompt, &s.notes, &s.name) == (step.kind, &step.prompt, &step.notes, &step.name);
    if !now.steps.get(at).is_some_and(same) {
        return Err("the step was changed meanwhile".into());
    }
    let Step { decide, choose, done, take, .. } = step;
    let learned = Learned { decide: *decide, choose: choose.as_deref(), done, take: take.as_ref() };
    let learned = toml::to_string(&learned).map_err(|e| e.to_string())?;
    let mut learned: toml_edit::DocumentMut = learned.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    let steps = doc.get_mut("step").and_then(|s| s.as_array_of_tables_mut());
    let table = steps.and_then(|s| s.get_mut(at)).ok_or("its steps are not written as [[step]]")?;
    for key in ["decide", "choose", "done", "take"] {
        table.remove(key);
    }
    for key in ["decide", "choose"] {
        if let Some(value) = learned.remove(key) {
            table[key] = value;
        }
    }
    if let Some(take) = learned.remove("take").and_then(|t| t.into_table().ok()) {
        table["take"] = toml_edit::value(take.into_inline_table());
    }
    // Written on one line, since tables inside a step would have to stand in a certain order in the file.
    if let Some(done) = learned.remove("done").and_then(|d| d.into_array_of_tables().ok()) {
        table["done"] = toml_edit::value(done.into_array());
    }
    let text = doc.to_string();
    parse(&text)?;
    Ok(text)
}

/// One flow, with what the person allows it.
pub fn load(path: &Path) -> Result<Flow, String> {
    let mut flow = parse(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)?;
    flow.approvals = crate::approvals::load(Path::new(""), path);
    flow.path = Some(path.to_owned());
    let mut made = crate::beside::load::<String>(Path::new(""), MAKERS, path);
    flow.maker = made.remove(MAKER);
    flow.changed = made.remove(CHANGED).and_then(|t| t.parse().ok());
    if !flow.inputs.is_empty() {
        flow.values = crate::share::load_inputs(Path::new(""), path);
    }
    if flow.steps.iter().any(|s| s.kind == Kind::Send) {
        let mut places = crate::sends::load(Path::new(""), path);
        flow.steps.iter_mut().filter(|s| s.kind == Kind::Send).for_each(|s| s.place = places.remove(&s.name));
    }
    Ok(flow)
}

/// Every flow in `dir`, with broken files kept as errors so the UI can show them.
pub fn load_dir(dir: &Path) -> Vec<(PathBuf, Result<Flow, String>)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut paths: Vec<_> =
        entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "toml")).collect();
    paths.sort();
    paths
        .into_iter()
        .map(|p| {
            let flow = load(&p);
            (p, flow)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_to_send_to_leaves_the_rest_of_the_file_alone() {
        let text = "name = \"x\"\n# mine\n[[step]]\ndo = \"open\"\nname = \"Open\"\nprompt = \"\"\nurl = \"https://a.com\"\n\
                    [[step]]\ndo = \"read\"\nname = \"Read\"\nprompt = \"\"\n";
        let (once, first) = with_send(text, "Send to Slack").unwrap();
        let (twice, second) = with_send(&once, "Send to Slack").unwrap();
        assert!(twice.contains("# mine"));
        assert_eq!((first.as_str(), second.as_str()), ("Send to Slack", "Send to Slack 2"));
        assert_eq!(parse(&twice).unwrap().steps[3].kind, Kind::Send);
    }

    #[test]
    fn shipped_flows_are_valid() {
        let flows = load_dir(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/flows")));
        assert!(!flows.is_empty());
        for (path, flow) in flows {
            assert!(flow.is_ok(), "{}: {flow:?}", path.display());
        }
    }

    #[test]
    fn a_flow_cannot_open_local_files() {
        let text = "name='x'\n[[agent]]\nname='a'\nstart='file:///etc/passwd'\nsteps=['read it']";
        assert!(parse(text).unwrap_err().contains("http"));
    }

    #[test]
    fn saving_the_settings_keeps_the_rest_of_the_file() {
        use crate::limits::Access;
        use crate::motion::Style;
        let permissions = Permissions { access: Access::Read, sites: vec!["a.com".into()] };
        let agent = "[[agent]]\nname = 'a' # mine\nstart = 'https://a.com'\nsteps = ['x']\n";
        let motion = Motion { style: Style::Fast, speed: 1.2 };
        for before in ["", "motion = { speed = 3 }\n", "[motion]\nstyle = 'natural'\n"] {
            let text = with_settings(
                &format!("# Note\nname = 'x'\n{before}\n{agent}"),
                &Settings {
                    motion,
                    permissions: permissions.clone(),
                    plain_report: true,
                    only_changes: true,
                    pictures: true,
                },
            )
            .unwrap();
            let flow = parse(&text).unwrap();
            assert_eq!((flow.motion, flow.permissions), (motion, permissions.clone()), "{text}");
            assert!(flow.plain_report && flow.only_changes && flow.pictures);
            assert!(text.starts_with("# Note\nname = 'x'\n") && text.ends_with(agent), "{text}");
        }
        assert!(parse(&format!("name = 'x'\nmotion = {{ speed = 0 }}\n{agent}")).is_err());
    }

    #[test]
    fn learning_a_step_keeps_the_rest_of_the_file() {
        let head = "# Mine\nname = 'x'\n\n[[step]]\ndo = 'open'\nname = 'Open'\nprompt = 'o'\nurl = 'https://a.com'\n";
        let text = format!(
            "{head}\n[[step]]\ndo = 'do' # sort\nname = 'Sort'\nprompt = 'Cheapest first'\n[[step.done]]\ntool = 'click'\nlabel = 'Old'\n\n[[step]]\ndo = 'read'\nname = 'R'\nprompt = 'r'\n"
        );
        let mut step = parse(&text).unwrap().steps[1].clone();
        step.decide = Some(false);
        let mut click = ScriptStep { tool: "click".into(), label: Some("Say \"hi\"".into()), ..Default::default() };
        click.input.insert("submit".into(), true.into());
        step.done = vec![click.clone(), click];
        let after = with_learned(&text, 1, &step).unwrap();
        let flow = parse(&after).unwrap();
        assert_eq!((flow.steps[1].decide, &flow.steps[1].done), (Some(false), &step.done), "{after}");
        assert!(after.starts_with(head) && after.contains("# sort") && flow.steps.len() == 3, "{after}");
        assert_eq!(flow.version(), parse(&text).unwrap().version(), "learning is not a new version");
        assert_ne!(flow.version(), parse(&text.replace("Cheapest", "Dearest")).unwrap().version());
        step.prompt = "Dearest first".into();
        assert!(with_learned(&text, 1, &step).is_err(), "the person rewrote it during the run");
    }

    #[test]
    fn a_misspelt_key_is_an_error_not_a_silent_skip() {
        let text = "name='x'\n[[agent]]\nname='a'\nstart='https://a.com'\nstep=['typo']";
        assert!(parse(text).is_err());
    }
}
