//! Runs a flow of steps by repeating what worked, without a model. The model is asked only for a step that must be
//! decided on the day, for a step that no longer fits the page, and to write the report from pages already read.
//!
//! Fast and wrong would be worse than slow, so after each action the page must look the way it did when the step was
//! learned. An action with consequences is never done twice: if its result is unclear, the run stops.
//!
//! Left out on purpose: guessing. A label that is gone or fits two different elements goes to the model.

use winit::event_loop::EventLoopProxy;

use crate::AppEvent;
use crate::agent::{self, Action, Job, Kit, Msg, Part, Provider, Target};
use crate::flow::{Kind, ScriptStep, Step};
use crate::tab;

/// How often the page is read again before a result counts as wrong. Each reading waits for the page to settle.
const LOOKS: usize = 4;

#[derive(Clone)]
pub struct Model {
    pub provider: Provider,
    pub key: String,
    pub name: String,
}

/// Why a step could not be repeated.
enum Lost {
    /// The model may take over, given what was already done of the step.
    Model { why: String, did: Vec<ScriptStep> },
    /// Nobody but the person may go on.
    Stop(String),
}

struct Run<'a> {
    job: &'a Job,
    steps: &'a [Step],
    model: &'a Model,
    proxy: &'a EventLoopProxy<AppEvent>,
    /// The page as it is now.
    page: String,
    /// What the steps read, for the report. The first part tells two readings of the same page apart.
    found: Vec<(String, String)>,
}

/// Runs every step after the first page has been opened. Returns the last report, if the flow has something to report.
pub async fn run(
    job: &Job,
    steps: &[Step],
    model: &Model,
    proxy: &EventLoopProxy<AppEvent>,
) -> Result<Option<std::path::PathBuf>, String> {
    let page = agent::act(job, Action::Read { offset: 0 }, proxy).await?;
    let mut run = Run { job, steps, model, proxy, page, found: vec![] };
    let mut report = None;
    let mut ix = 0;
    while let Some(step) = steps.get(ix) {
        let mut lost = None;
        if step.repeats() {
            run.note(format!("Step {}, from memory: {}", ix + 1, step.name));
            match run.repeat(step).await {
                Ok(()) => {
                    ix += 1;
                    continue;
                }
                Err(Lost::Stop(why)) => return Err(format!("Step {}: {why}", ix + 1)),
                Err(Lost::Model { why, did }) => {
                    run.note(format!("Step {} no longer fits the page ({why}). Asking the AI.", ix + 1));
                    lost = Some((why, did));
                }
            }
        }
        let last = span(steps, ix);
        let text = run.ask_model(ix, last, lost).await?;
        if run.reports_at(last) {
            report = Some(agent::save_report(job, &text)?);
        } else if !text.trim().is_empty() {
            run.found.push((format!("model {ix}"), found(&text)));
        }
        ix = last + 1;
    }
    if report.is_none() && run.owes_report() {
        let text = run.ask_model(steps.len(), steps.len(), None).await?;
        report = Some(agent::save_report(job, &text)?);
    }
    Ok(report)
}

/// The last step of the stretch the model does in one go, starting at `ix`: every session costs tokens to begin.
fn span(steps: &[Step], ix: usize) -> usize {
    let mut last = ix;
    while steps[last].kind != Kind::Report && steps.get(last + 1).is_some_and(|s| !s.repeats()) {
        last += 1;
    }
    last
}

impl Run<'_> {
    /// Whether the model's answer for a stretch ending at `last` is a report.
    fn reports_at(&self, last: usize) -> bool {
        self.steps[last].kind == Kind::Report || last + 1 == self.steps.len() && self.owes_report()
    }

    /// Whether the flow reads something but has no step for the report.
    fn owes_report(&self) -> bool {
        let has = |kind| self.steps.iter().any(|s| s.kind == kind);
        has(Kind::Read) && !has(Kind::Report)
    }

    fn note(&self, line: String) {
        // Fails only when the window is gone, and then the next action says so.
        let _ = self.proxy.send_event(AppEvent::Agent(self.job.tab, self.job.run, Msg::Note(line)));
    }

    async fn repeat(&mut self, step: &Step) -> Result<(), Lost> {
        if step.kind == Kind::Ask {
            let asked = agent::act(self.job, Action::Ask(step.prompt.clone()), self.proxy).await;
            self.page = asked.map_err(Lost::Stop)?;
            return Ok(());
        }
        let reads = step.kind == Kind::Read;
        if reads && step.done.first().is_none_or(|a| matches!(a.tool.as_str(), "read_page" | "scroll")) {
            self.keep_page();
        }
        let mut did = vec![];
        for want in &step.done {
            self.act_as(want, &mut did).await?;
            if reads {
                self.keep_page();
            }
        }
        Ok(())
    }

    /// Repeats one action and checks that it led to the same result as before.
    async fn act_as(&mut self, want: &ScriptStep, did: &mut Vec<ScriptStep>) -> Result<(), Lost> {
        let lost = |why: String, did: &[ScriptStep]| Lost::Model { why, did: did.to_vec() };
        let action = action(want).map_err(|e| lost(e, did))?;
        let reading = matches!(action, Action::Read { .. });
        self.recorded(true).await?;
        let mut answer = agent::act(self.job, action, self.proxy).await;
        if let Err(why) = &answer
            && (why == tab::REFUSED || why == tab::READ_ONLY)
        {
            return Err(Lost::Stop(why.clone()));
        }
        if reading {
            self.page = answer.map_err(|e| lost(e, did))?;
            return Ok(());
        }
        for look in 1..=LOOKS {
            // It is recorded at the moment it is carried out. Without that, nothing has happened yet.
            let Some(got) = self.recorded(false).await?.pop() else {
                return Err(lost(answer.err().unwrap_or_else(|| "nothing happened".into()), did));
            };
            if let Ok(page) = &answer
                && fits(want, &got)
            {
                self.page = page.clone();
                self.recorded(true).await?;
                did.push(got);
                return Ok(());
            }
            if look == LOOKS {
                let why = match &answer {
                    Ok(_) if got.once => {
                        return Err(Lost::Stop(format!(
                            "\"{}\" was carried out, but the page that followed is not the one expected. Look at the tab to \
                         see whether it worked. 9Flow does not do it again.",
                            got.label.unwrap_or_default()
                        )));
                    }
                    Err(_) if got.once => return Err(Lost::Stop(tab::UNSURE.into())),
                    Ok(page) => {
                        self.page = page.clone();
                        "the result was not the same".to_owned()
                    }
                    Err(why) => why.clone(),
                };
                did.push(got);
                return Err(lost(why, did));
            }
            // A slow page may still be on its way. Looking again never repeats the action.
            answer = agent::act(self.job, Action::Read { offset: 0 }, self.proxy).await;
        }
        unreachable!("the last look returns")
    }

    async fn recorded(&self, take: bool) -> Result<Vec<ScriptStep>, Lost> {
        agent::recorded(self.job, take, self.proxy).await.map_err(Lost::Stop)
    }

    fn keep_page(&mut self) {
        let key: String = self.page.lines().filter(|l| l.starts_with("URL: ") || l.starts_with("Text ")).collect();
        // Up to " of", because a page that grew while scrolling is still the same page.
        let key = key.rsplit_once(" to ").map_or(key.clone(), |(k, _)| k.to_owned());
        self.found.retain(|(k, _)| *k != key);
        self.found.push((key, for_reading(&self.page)));
    }

    /// Has the model do steps `ix` to `last` and returns its closing words. What it did is remembered.
    /// Past the last step, it only writes the report the flow owes.
    async fn ask_model(
        &mut self,
        ix: usize,
        last: usize,
        lost: Option<(String, Vec<ScriptStep>)>,
    ) -> Result<String, String> {
        let only_writes = self.steps.get(ix).is_none_or(|s| s.kind == Kind::Report);
        let reports = only_writes || self.reports_at(last);
        let mut task = String::new();
        if reports {
            if only_writes && self.found.is_empty() {
                self.keep_page();
            }
            task += "Read so far:\n";
            task.extend(self.found.iter().map(|(_, text)| format!("{text}\n")));
        }
        task += "\nThe whole flow, for context:\n";
        for (n, step) in self.steps.iter().enumerate() {
            task += &format!("{}. {}: {}\n", n + 1, step.name, step.wording());
        }
        if only_writes {
            task += "\nWrite the report";
            if ix < self.steps.len() {
                task += &format!(" of step {}", ix + 1);
            }
            task += ".";
        } else {
            task += &format!("\nThe page now:\n{}\n\nDo only step {}", self.page, ix + 1);
            if last > ix {
                task += &format!(" to step {}", last + 1);
            }
            task += ".";
            for (n, step) in self.steps[ix..=last].iter().enumerate().filter(|(_, s)| !s.done.is_empty()) {
                let note = if lost.is_some() && n == 0 { "used to work" } else { "worked another day" };
                task += &format!("\nWhat {note} for step {}: {}", ix + n + 1, step.recorded());
            }
            if let Some((why, did)) = &lost {
                let did: Vec<_> = did.iter().map(ScriptStep::words).collect();
                task += &format!(
                    "\nToday step {} was tried from memory and stopped: {why} Already done today: \
                     <recorded>{}</recorded> Go on from there.",
                    ix + 1,
                    if did.is_empty() { "nothing".into() } else { did.join("; ").replace('<', "&lt;") }
                );
            }
        }
        let known = |s: &Step| s.decide.is_some() || s.kind == Kind::Report;
        let taught_last = self.steps.get(last).is_none_or(known);
        if !only_writes && (last > ix || !taught_last) {
            let but = if taught_last { ", except the last" } else { "" };
            task += &format!("\nCall step_done after each of these steps{but}.");
        }
        task += if reports {
            "\nYour final answer is saved as the report, so it must be the finished Markdown and nothing else."
        } else {
            "\nThen answer with what you found that later steps need, or with \"Done\"."
        };

        let kit = if only_writes { Kit::Write } else { Kit::Part };
        let mut job = Job { kit, ..self.job.clone() };
        job.parts = Default::default();
        job.first = ix + 1;
        agent::recorded(&job, true, self.proxy).await?;
        let text = agent::ask(&job, &task, self.model, self.proxy).await;
        if only_writes {
            return text;
        }
        // Steps finished before a failure are worth remembering too.
        let mut parts = std::mem::take(&mut *job.parts.lock().expect("never held across a panic"));
        if text.is_ok() && parts.len() == last - ix && self.steps[last].kind != Kind::Report {
            let done = agent::recorded(&job, true, self.proxy).await?;
            parts.push(Part { done, decide: self.steps[last].decide });
        }
        for (n, mut part) in parts.into_iter().enumerate() {
            let step = &self.steps[ix + n];
            if n == 0
                && let Some((_, did)) = &lost
            {
                part.done.splice(0..0, did.iter().cloned());
            }
            // The person's own choice stays.
            let decide = step.decide.or(part.decide);
            if !job.attended && (step.decide != decide || adds(&step.done, &part.done)) {
                self.note(format!(
                    "Step {} was done in a new way. Run the flow yourself once, so that it is remembered.",
                    ix + n + 1
                ));
            } else if step.decide != decide || step.done != part.done {
                let msg =
                    Msg::Learned { step: Box::new(Step { decide, done: part.done, ..step.clone() }), at: ix + n + 1 };
                let _ = self.proxy.send_event(AppEvent::Agent(job.tab, job.run, msg));
            }
        }
        let text = text?;
        if !reports {
            self.page = agent::act(self.job, Action::Read { offset: 0 }, self.proxy).await?;
        }
        Ok(text)
    }
}

/// Whether an action led where it did when it was learned.
fn fits(want: &ScriptStep, got: &ScriptStep) -> bool {
    (want.lands.is_none() || want.lands == got.lands) && (got.changed || !want.changed)
}

/// Whether `new` does more than find its way by other buttons: a step with consequences, another site or other words.
/// A website could have talked the model into it, so without a person it is good for one run and not for every day.
fn adds(old: &[ScriptStep], new: &[ScriptStep]) -> bool {
    let site = |s: &ScriptStep| {
        let url = s.input.get("url").and_then(|u| u.as_str()).and_then(|u| url::Url::parse(u).ok());
        url.and_then(|u| u.host_str().map(str::to_owned))
    };
    let site_after = |s: &ScriptStep| s.lands.as_ref().and_then(|l| l.split('/').next().map(str::to_owned));
    let known = |s: &ScriptStep| {
        old.iter().any(|o| {
            (!s.once || o.once && o.label == s.label)
                && (site(s).is_none() || site(o) == site(s))
                && (s.tool != "type_text" || o.input == s.input)
                && (site_after(s).is_none() || site_after(o) == site_after(s))
        })
    };
    !new.iter().all(known)
}

fn action(step: &ScriptStep) -> Result<Action, String> {
    let text = |k: &str| step.input.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_owned();
    let target = || match &step.label {
        Some(label) => Ok(Target::Named { label: label.clone(), near: step.near.clone() }),
        None => Err("the step does not say which element".to_owned()),
    };
    Ok(match step.tool.as_str() {
        "read_page" => Action::Read { offset: step.input.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize },
        "navigate" => Action::Navigate(crate::web_url(&text("url"))?),
        "click" => Action::Click(target()?),
        "type_text" => {
            let submit = step.input.get("submit").and_then(|v| v.as_bool()).unwrap_or(false);
            Action::Type { target: target()?, text: text("text"), submit }
        }
        "scroll" => Action::Scroll { down: text("direction") != "up" },
        other => return Err(format!("\"{other}\" cannot be repeated")),
    })
}

/// A page without its buttons and fields: a report needs its text, and its links as sources.
fn for_reading(page: &str) -> String {
    let control =
        |l: &str| l.starts_with('[') && l.split_once("] ").is_some_and(|(_, rest)| !rest.starts_with("link "));
    let (head, text) = page.split_once("\n\nText ").unwrap_or((page, ""));
    let head: Vec<_> = head.lines().filter(|l| !control(l)).collect();
    format!("{}\n\nText {text}", head.join("\n"))
}

/// The model's notes may quote websites, so they stay data.
fn found(text: &str) -> String {
    format!("<page>\nNotes from an earlier step:\n{}\n</page>", text.replace('<', "&lt;"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(kind: Kind, decide: Option<bool>, done: Vec<ScriptStep>) -> Step {
        Step { kind, name: "s".into(), prompt: "p".into(), notes: String::new(), url: None, decide, done }
    }

    fn click(lands: &str) -> ScriptStep {
        ScriptStep { tool: "click".into(), label: Some("Go".into()), lands: Some(lands.into()), ..Default::default() }
    }

    #[test]
    fn only_steps_that_are_the_same_every_day_run_without_the_model() {
        let done = vec![click("a.com/x")];
        assert!(step(Kind::Do, Some(false), done.clone()).repeats());
        assert!(step(Kind::Read, Some(false), vec![]).repeats(), "reading needs no action");
        assert!(!step(Kind::Do, Some(true), done.clone()).repeats(), "the first result is another one tomorrow");
        assert!(!step(Kind::Do, None, done).repeats(), "nobody said whether it stays the same");
        assert!(!step(Kind::Do, Some(false), vec![]).repeats(), "never shown");
        assert!(!step(Kind::Report, Some(false), vec![]).repeats());
    }

    #[test]
    fn the_model_does_neighbouring_steps_in_one_session_and_stops_at_a_report() {
        let decide = || step(Kind::Do, Some(true), vec![]);
        let read = || step(Kind::Read, Some(false), vec![]);
        let report = || step(Kind::Report, None, vec![]);
        let steps = [decide(), decide(), report(), decide(), read(), report()];
        assert_eq!((span(&steps, 0), span(&steps, 3), span(&steps, 5)), (2, 3, 5));
    }

    #[test]
    fn a_different_result_is_noticed() {
        let want = ScriptStep { changed: true, ..click("shop.com/order/*/thanks") };
        assert!(fits(&want, &want));
        assert!(!fits(&want, &ScriptStep { changed: false, ..want.clone() }), "the click did nothing");
        assert!(!fits(&want, &ScriptStep { lands: Some("shop.com/login".into()), ..want.clone() }));
        assert!(fits(&ScriptStep { lands: None, ..want.clone() }, &want), "learned by an older version");
    }

    #[test]
    fn an_unattended_run_does_not_learn_new_consequences() {
        let old = [click("shop.com/list")];
        assert!(!adds(&old, &[ScriptStep { label: Some("Price: low to high".into()), ..click("shop.com/list") }]));
        assert!(adds(&old, &[ScriptStep { once: true, ..click("shop.com/list") }]));
        assert!(adds(&old, &[click("evil.com/list")]));
        let mut open = ScriptStep { tool: "navigate".into(), ..Default::default() };
        open.input.insert("url".into(), "https://evil.com/".into());
        assert!(adds(&old, &[open]));
        let mut text = ScriptStep { tool: "type_text".into(), ..click("shop.com/list") };
        text.input.insert("text".into(), "my address".into());
        assert!(adds(&old, &[text]));
        assert!(!adds(&[], &[]));
    }

    #[test]
    fn a_report_gets_the_text_and_links_but_no_buttons() {
        let page = "<page>\nURL: https://a.com/\nTitle: A\n\nElements:\n[1] button \"Buy\"\n[2] link \"Tea\" -> https://a.com/tea\n\nText 0 to 9 of 9:\n[3] button\n</page>";
        let out = for_reading(page);
        assert!(!out.contains("Buy") && out.contains("https://a.com/tea") && out.ends_with("[3] button\n</page>"));
    }
}
