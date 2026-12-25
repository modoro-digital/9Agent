//! Giving a flow away and taking one in. A shared flow is one text file, `.9flow`, in the same form as in `flows/`.
//!
//! Things that differ from person to person become inputs, `{City}`, which the other person fills in. Their answers are
//! kept in `inputs.toml` beside the flows. Accounts, sign-ins, keys, approvals, schedules and places to send to are never
//! in the file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

use crate::beside;
use crate::flow::{self, Flow, Kind};
use crate::limits::{Access, Limits};
use crate::tab::is_sensitive;

const FILE: &str = "inputs.toml";
pub const EXTENSION: &str = "9flow";
const SIZE_MAX: u64 = 1024 * 1024;
/// These mean something else already.
const TAKEN: [&str; 4] = ["page", "report", "rows", "title"];

pub fn load_inputs(home: &Path, flow: &Path) -> BTreeMap<String, String> {
    beside::load(home, FILE, flow)
}

pub fn save_input(home: &Path, flow: &Path, name: &str, value: &str) -> Result<(), String> {
    beside::save(home, FILE, flow, name, Some(value.trim().to_owned()).filter(|v| !v.is_empty()))
}

pub fn forget(home: &Path, flow: &Path) -> Result<(), String> {
    beside::forget::<String>(home, FILE, flow)
}

pub fn check_name(name: &str) -> Result<(), String> {
    let fits = name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-'));
    if name.trim().is_empty() || name.trim() != name || name.chars().count() > 40 || !fits {
        return Err(format!("\"{name}\" cannot name an input. Use a short name of letters and digits."));
    }
    if TAKEN.contains(&name) { Err(format!("\"{name}\" is taken. Choose another name.")) } else { Ok(()) }
}

/// Where a text stands, which decides how an answer is written there.
#[derive(Clone, Copy, PartialEq)]
enum At {
    Words,
    Address,
    /// The site and path a click led to.
    Landing,
}

/// Goes through every text that a person or a website put into the flow.
fn each_text(flow: &mut Flow, change: &mut impl FnMut(&mut String, At)) {
    for step in &mut flow.steps {
        change(&mut step.name, At::Words);
        change(&mut step.prompt, At::Words);
        change(&mut step.notes, At::Words);
        step.shows.iter_mut().for_each(|t| change(t, At::Words));
        step.url.iter_mut().for_each(|u| change(u, At::Address));
        step.done.iter_mut().for_each(|d| in_script(d, change));
    }
    change(&mut flow.rules, At::Words);
    for agent in &mut flow.agents {
        change(&mut agent.start, At::Address);
        agent.steps.iter_mut().for_each(|s| change(s, At::Words));
        agent.script.iter_mut().for_each(|d| in_script(d, change));
    }
}

fn in_script(step: &mut flow::ScriptStep, change: &mut impl FnMut(&mut String, At)) {
    step.label.iter_mut().for_each(|t| change(t, At::Words));
    step.near.iter_mut().for_each(|t| change(t, At::Words));
    step.lands.iter_mut().for_each(|t| change(t, At::Landing));
    for (key, value) in &mut step.input {
        if let Value::String(text) = value {
            change(text, if key == "url" { At::Address } else { At::Words });
        }
    }
}

/// `%20` and not `+`, because it means a space everywhere in an address.
fn encoded(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>().replace('+', "%20")
}

/// Where the site ends and the path begins. Which site a flow opens must be plain to see, so no input reaches it.
fn site_end(address: &str) -> usize {
    let start = address.find("://").map_or(0, |i| i + 3);
    address[start..].find(['/', '?', '#', '\\']).map_or(address.len(), |i| i + start)
}

/// An input may not decide which site opens.
pub fn check_inputs(flow: &Flow) -> Result<(), String> {
    flow.inputs.iter().try_for_each(|i| check_name(i))?;
    let holes: Vec<_> = flow.inputs.iter().map(|i| format!("{{{i}}}")).collect();
    let mut bad = None;
    each_text(&mut flow.clone(), &mut |text, at| {
        // Written in full, because a browser also takes "https:/x" and "https:\\x" for the site x.
        let rest = text.strip_prefix("https://").or(text.strip_prefix("http://"));
        // It also leaves out tabs and line breaks, wherever they are.
        let plain = !text.contains(char::is_control) && rest.is_some_and(|r| !r.starts_with(['/', '\\', '?', '#']));
        let site = if plain { &text[..site_end(text)] } else { &text[..] };
        if at == At::Address && holes.iter().any(|h| site.contains(h)) {
            bad = Some(format!("{text}: an input cannot stand for the site"));
        }
    });
    bad.map_or(Ok(()), Err)
}

fn put_in(text: &mut String, at: At, value: &str, hole: &str) {
    let forms = [encoded(value), encoded(value).replace("%20", "+"), value.replace(' ', "-")];
    match at {
        At::Words => *text = text.replace(value, hole),
        At::Address => {
            let path = site_end(text);
            let rest = forms.iter().fold(text[path..].to_owned(), |rest, form| rest.replace(form, hole));
            text.replace_range(path.., &rest);
        }
        At::Landing => {
            // Sites write a name in their own way there, such as "ho-chi-minh-city", so the whole part gives way.
            let has = |part: &str| forms.iter().any(|f| part.to_lowercase().contains(&f.to_lowercase()));
            let parts = text.split('/').enumerate();
            let parts: Vec<_> = parts.map(|(i, part)| if i > 0 && has(part) { hole } else { part }).collect();
            *text = parts.join("/");
        }
    }
}

/// Puts `{name}` wherever the flow says `value`, and returns how often it did.
pub fn make_input(flow: &mut Flow, value: &str, name: &str) -> Result<usize, String> {
    check_name(name)?;
    if flow.inputs.iter().any(|i| i == name) {
        return Err(format!("There is an input \"{name}\" already."));
    }
    if value.trim().chars().count() < 2 {
        return Err("Enter the text to replace, at least two letters.".into());
    }
    let hole = format!("{{{name}}}");
    let mut count = 0;
    each_text(flow, &mut |text, at| {
        let before = text.clone();
        put_in(text, at, value.trim(), &hole);
        count += usize::from(*text != before);
    });
    if count == 0 {
        return Err(format!("\"{}\" is not in this flow.", value.trim()));
    }
    flow.inputs.push(name.to_owned());
    Ok(count)
}

/// The flow as it runs, with the person's answers in place.
pub fn filled(mut flow: Flow) -> Result<Flow, String> {
    let missing: Vec<_> = flow.inputs.iter().filter(|i| !flow.values.contains_key(*i)).cloned().collect();
    if !missing.is_empty() {
        return Err(format!("Fill in first, under the flow's name: {}.", missing.join(", ")));
    }
    let answers: Vec<_> = flow.inputs.iter().map(|i| (format!("{{{i}}}"), flow.values[i].clone())).collect();
    each_text(&mut flow, &mut |text, at| {
        *text = match at {
            At::Landing => fill(text, &answers, |_| flow::ANY.into()),
            At::Address => {
                let (site, path) = text.split_at(site_end(text));
                site.to_owned() + &fill(path, &answers, encoded)
            }
            At::Words => fill(text, &answers, str::to_owned),
        }
    });
    Ok(flow)
}

/// In one go, so that an answer containing `{Other}` stays what the person wrote.
fn fill(text: &str, answers: &[(String, String)], write: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        out += &rest[..at];
        rest = &rest[at..];
        match answers.iter().find(|(hole, _)| rest.starts_with(hole)) {
            Some((hole, answer)) => {
                out += &write(answer);
                rest = &rest[hole.len()..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// What was learned in a run with the person's answers, as it belongs in the file: with the inputs again.
pub fn emptied(steps: &mut [flow::ScriptStep], inputs: &[String], values: &BTreeMap<String, String>) {
    for (name, value) in inputs.iter().filter_map(|i| Some((i, values.get(i)?))) {
        let hole = format!("{{{name}}}");
        for step in &mut *steps {
            in_script(step, &mut |text, at| {
                // One letter would be found everywhere.
                if text == value {
                    text.clone_from(&hole);
                } else if value.chars().count() > 1 {
                    put_in(text, at, value, &hole);
                }
            });
        }
    }
}

/// The text of the shared file.
pub fn export(flow: &Flow) -> Result<String, String> {
    let mut flow = clean(flow.clone());
    if !flow.steps.is_empty() {
        // Made again from the steps when it is read.
        flow.agents.clear();
    }
    let text = toml::to_string(&flow).map_err(|e| e.to_string())?;
    flow::parse(&text)?;
    Ok(text)
}

/// Reads a shared file, for the person to look at before it is added.
pub fn import(path: &Path) -> Result<Flow, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > SIZE_MAX {
        return Err("This file is too large to be a flow.".into());
    }
    read(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)
}

pub fn read(text: &str) -> Result<Flow, String> {
    flow::parse(text).map(clean).map_err(|e| format!("This is not a flow 9Flow can read: {e}"))
}

/// Only what the flow does, not how one person lets it.
fn clean(mut flow: Flow) -> Flow {
    // "Read only" protects, so it stays.
    if flow.permissions.access != Access::Read {
        flow.permissions.access = Access::Ask;
    }
    (flow.path, flow.maker, flow.changed) = (None, None, None);
    (flow.approvals, flow.values) = Default::default();
    // Whether pictures of their pages are kept is up to each person.
    flow.pictures = false;
    flow.steps.iter_mut().for_each(|s| s.place = None);
    flow
}

pub fn add(flow: &Flow, dir: &Path) -> Result<std::path::PathBuf, String> {
    let mut flow = clean(flow.clone());
    if !flow.steps.is_empty() {
        flow.agents.clear();
    }
    flow::save(&flow, dir, None)
}

/// What a person should know before they give a flow away or let one run.
pub struct Summary {
    /// Every site in it, by name.
    pub sites: Vec<String>,
    pub any_site: bool,
    /// What the AI is told before every step.
    pub rules: String,
    /// It begins on the person's own computer or network, which only flows they start may open.
    pub inside: bool,
    pub steps: Vec<String>,
    /// What it types into pages.
    pub types: Vec<String>,
    /// Buttons with consequences among those it presses. Judged by their words, since the file could say anything.
    pub presses: Vec<String>,
    pub sends: bool,
}

pub fn summary(flow: &Flow) -> Summary {
    let mut sites = BTreeSet::new();
    let (mut types, mut presses) = (vec![], vec![]);
    let scripts = flow.steps.iter().flat_map(|s| &s.done).chain(flow.agents.iter().flat_map(|a| &a.script));
    for d in scripts {
        let text = |key: &str| d.input.get(key).and_then(Value::as_str);
        sites.extend(text("url").and_then(host));
        sites.extend(d.lands.as_ref().and_then(|l| l.split('/').next()).map(str::to_owned));
        types.extend(text("text").map(str::to_owned));
        presses.extend(d.label.clone().filter(|l| d.tool == "click" && (d.once || is_sensitive(l, false))));
    }
    sites.extend(flow.agents.iter().filter_map(|a| host(&a.start)));
    sites.extend(flow.steps.iter().filter_map(|s| s.url.as_deref().and_then(host)));
    let whole = |s: &flow::Step| {
        // Everything that runs, because the wording may promise something else.
        let does = s.url.iter().map(|u| format!("open {u}")).chain(s.done.iter().map(flow::ScriptStep::words));
        let part = if matches!(s.kind, Kind::Do | Kind::Read) { String::new() } else { format!("[{:?}] ", s.kind) };
        let mut also = String::new();
        also.extend(s.shows.iter().map(|w| format!(" When the page shows \"{w}\".")));
        also.extend(s.minutes.map(|m| format!(" {m} minutes.")));
        also += if s.ask_first { " Asks you first." } else { "" };
        also += if s.may_fail { " Goes on if it does not work." } else { "" };
        format!("{part}{}: {}{also}{}", s.name, s.wording(), does.map(|d| format!("\n   {d}")).collect::<String>())
    };
    let mut steps: Vec<_> = flow.steps.iter().map(whole).collect();
    if steps.is_empty() {
        let of = |a: &flow::AgentSpec| {
            let script = a.script.iter().map(flow::ScriptStep::words);
            a.steps.iter().cloned().chain(script).map(|s| format!("{}: {s}", a.name)).collect::<Vec<_>>()
        };
        steps = flow.agents.iter().flat_map(of).collect();
    }
    Summary {
        sites: sites.into_iter().collect(),
        rules: flow.rules.clone(),
        any_site: flow.permissions.sites.is_empty(),
        inside: flow.agents.iter().any(|a| crate::web_url(&a.start).is_ok_and(|u| !Limits::default().may_load(&u))),
        steps,
        types,
        presses,
        sends: flow.steps.iter().any(|s| s.kind == Kind::Send),
    }
}

fn host(url: &str) -> Option<String> {
    url::Url::parse(url).ok()?.host_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"
name = "Bars"
[permissions]
access = "ask"
[[step]]
do = "open"
name = "Open"
prompt = "Open the map of Ho Chi Minh City"
url = "https://a.com/search?q=bars+in+Ho+Chi+Minh+City"
[[step]]
do = "fill"
name = "Search"
prompt = "Search for Ho Chi Minh City"
decide = false
done = [{ tool = "type", label = "Search", lands = "a.com/ho-chi-minh-city", input = { text = "Ho Chi Minh City", submit = true } },
        { tool = "click", label = "Book", once = true, lands = "b.com/x" }]
[[step]]
do = "send"
name = "Send to Slack"
prompt = "Send the report"
"#;

    #[test]
    fn a_shared_flow_works_with_the_other_persons_words() {
        let mut flow = flow::parse(TEXT).unwrap();
        assert!(make_input(&mut flow, "Ho Chi Minh City", "City").unwrap() >= 5);
        let text = export(&flow).unwrap();
        assert!(!text.contains("Chi") && !text.contains("ho-chi"), "{text}");

        let mut theirs = flow::parse(&text).unwrap();
        assert!(filled(theirs.clone()).unwrap_err().contains("City"), "it must ask first");
        theirs.values.insert("City".into(), "Đà Nẵng & {City}".into());
        let runs = filled(theirs).unwrap();
        assert_eq!(runs.steps[1].done[0].input["text"], "Đà Nẵng & {City}");
        assert_eq!(runs.steps[1].done[0].lands.as_deref(), Some("a.com/{}"));
        let start = url::Url::parse(&runs.agents[0].start).unwrap();
        assert_eq!(start.query_pairs().next().unwrap().1, "bars in Đà Nẵng & {City}", "one value, not two");
    }

    #[test]
    fn what_was_learned_with_my_words_goes_back_as_an_input() {
        let mut flow = flow::parse(TEXT).unwrap();
        emptied(&mut flow.steps[1].done, &["City".into()], &[("City".into(), "Ho Chi Minh City".into())].into());
        assert_eq!(flow.steps[1].done[0].input["text"], "{City}");
        assert_eq!(flow.steps[1].done[0].lands.as_deref(), Some("a.com/{City}"));
    }

    #[test]
    fn nothing_personal_goes_along_and_nothing_is_hidden() {
        let mut flow = flow::parse(&TEXT.replace("name = \"Bars\"", "# my secret note\nname = \"Bars\"")).unwrap();
        flow.approvals.never_ask = true;
        flow.pictures = true;
        flow.steps[2].place =
            Some(crate::sends::Place::Webhook { url: "https://hooks.slack.com/secret".parse().unwrap() });
        flow.path = Some("/Users/me/flow.toml".into());
        let text = export(&flow).unwrap();
        for word in ["secret", "never_ask", "/Users", "pictures"] {
            assert!(!text.contains(word), "{word} in {text}");
        }
        let s = summary(&flow::parse(&text).unwrap());
        assert_eq!(s.sites, ["a.com", "b.com"]);
        assert_eq!((s.types, s.presses), (vec!["Ho Chi Minh City".to_owned()], vec!["Book".to_owned()]));
        assert!(s.sends && s.any_site && !s.inside);
        assert!(s.steps[0].contains("open https://a.com/search") && s.steps[1].contains("click \"Book\""));
        let mut full = flow::parse(&TEXT.replace("name = \"Bars\"", "name = \"Bars\"\nrules = \"R1\"")).unwrap();
        (full.steps[1].shows, full.steps[1].may_fail) = (Some("S1".into()), true);
        let s = summary(&full);
        assert!(s.rules == "R1" && s.steps[1].contains("S1") && s.steps[1].contains("Goes on"), "{:?}", s.steps);
        let lie = TEXT.replace("\"Book\", once = true", "\"Buy now\"");
        assert_eq!(summary(&flow::parse(&lie).unwrap()).presses, ["Buy now"], "the file cannot play it down");
        let router = flow::parse(&TEXT.replace("https://a.com/", "http://192.168.1.1/")).unwrap();
        assert!(summary(&router).inside);
    }

    #[test]
    fn an_input_cannot_choose_the_site() {
        let mut flow = flow::parse(&TEXT.replace("a.com", "acme.com")).unwrap();
        assert!(make_input(&mut flow, "acme", "Site").is_err());
        for bad in ["http://{Host}/", "https://{Host}?x=https://a.com/", "https://a.com:{Host}/"] {
            let text = TEXT.replace("https://a.com/search?q=bars+in+Ho+Chi+Minh+City", bad);
            let text = text.replace("name = \"Bars\"", "name = \"Bars\"\ninputs = [\"Host\"]");
            assert!(flow::parse(&text).is_err(), "{bad}");
        }
        assert!(check_name("page").is_err() && check_name("a}b").is_err() && check_name("Thành phố").is_ok());
        for trick in [
            "https:/{City}/x",
            "https:{City}/x",
            "https:///{City}/x",
            "https:\\\\\\\\{City}/x",
            " https://{City}/x",
            "https://\\t/{City}/x",
            "https://\\n/{City}/x",
        ] {
            let text = TEXT.replace("name = \"Bars\"", "name = \"Bars\"\ninputs = [\"City\"]");
            let text = text.replacen("https://a.com/", &format!("{trick}?"), 1);
            assert!(flow::parse(&text).and_then(|f| check_inputs(&f)).is_err(), "{trick}");
        }
    }
}
