//! Runs a flow of steps by repeating what worked, without a model. The model is asked only for a step that must be
//! decided on the day, for a step that no longer fits the page, and to write the report from pages already read.
//!
//! Fast and wrong would be worse than slow, so after each action the page must look the way it did when the step was
//! learned. An action with consequences is never done twice: if its result is unclear, the run stops.
//!
//! Which path a split takes and what runs in parallel is decided here too; `branch.rs` knows how they are written down.
//!
//! Left out on purpose: guessing. A label that is gone or fits two different elements goes to the model.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, TimeDelta};
use tokio::sync::oneshot;
use winit::event_loop::EventLoopProxy;

use crate::AppEvent;
use crate::agent::{self, Action, Job, Kit, Msg, Part, Target};
use crate::branch;
use crate::changes;
use crate::flow::{ANY, Kind, ScriptStep, Step, Take};
use crate::history;
use crate::proof::{self, Proof};
use crate::providers::Provider;
use crate::sends;
use crate::tab;

pub const NO_PLACE: &str = "choose where it sends the report first, under Send the report";
/// How often the page is read again before a result counts as wrong. Each reading waits for the page to settle.
const LOOKS: usize = 4;
/// How long something that belongs on the page may take to appear on it before the model is asked.
const APPEARS: Duration = Duration::from_secs(8);
/// How much of an earlier report a condition is compared with.
const BEFORE_MAX: usize = 4000;
/// Waits before a first page that did not open is opened again.
const OPENS_AGAIN: [Duration; 3] = [Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(30)];

#[derive(Clone)]
pub struct Model {
    pub provider: Provider,
    pub key: String,
    pub name: String,
    /// Takes over where this one has reached its limit.
    pub backup: Option<Box<Model>>,
}

/// Why a step could not be repeated.
enum Lost {
    /// The model may take over, given what was already done of the step.
    Model { why: String, did: Vec<ScriptStep> },
    /// Nobody but the person may go on.
    Stop(String),
}

impl From<Lost> for Failed {
    fn from(lost: Lost) -> Self {
        match lost {
            Lost::Model { why, .. } => why.into(),
            Lost::Stop(why) => Self { why, passable: false, named: false },
        }
    }
}

/// Why a step did not work.
struct Failed {
    why: String,
    /// Whether the flow may go on, if the person said so for this step. Not after a no, or with a purchase left open.
    passable: bool,
    /// Whether the reason names the step already.
    named: bool,
}

impl From<String> for Failed {
    fn from(why: String) -> Self {
        Self { why, passable: true, named: false }
    }
}

/// What a flow of steps does, as far as a run needs to know it.
#[derive(Clone)]
pub struct Plan {
    /// Without the first, which the tab has done by opening.
    pub steps: Vec<Step>,
    pub rules: String,
    pub plain_report: bool,
    /// The report of the run before, for conditions such as "cheaper than last time".
    pub before: Option<PathBuf>,
    /// What the last run read, if the report is to hold only what changed since. See `changes.rs`.
    pub seen: Option<PathBuf>,
    /// Filled in as the steps go by, if the person wants to see them.
    pub proof: Option<Arc<Proof>>,
}

struct Run<'a> {
    job: &'a Job,
    plan: &'a Plan,
    steps: &'a [Step],
    model: &'a Model,
    proxy: &'a EventLoopProxy<AppEvent>,
    /// The page as it is now.
    page: String,
    found: Vec<Found>,
    /// Paths that were not taken, which the report must not speak of.
    left_out: Vec<Range<usize>>,
    /// Whether a step that reads was carried out, so that the person expects a report.
    has_read: bool,
    report: Option<(PathBuf, String)>,
    /// What to compare with next time.
    now_seen: Option<String>,
    /// The report says that nothing changed.
    no_news: bool,
}

/// What a step read, for the report.
struct Found {
    /// Tells two readings of the same page apart.
    key: String,
    /// For the model.
    text: String,
    /// For the person, if it is only fields.
    table: Option<String>,
}

/// Runs every step after the first page has been opened. Returns the last report, if the flow has something to report.
pub async fn run(
    job: &Job,
    plan: &Plan,
    model: &Model,
    proxy: &EventLoopProxy<AppEvent>,
) -> Result<Option<PathBuf>, String> {
    let result = work(job, plan, model, proxy).await;
    if let Some(proof) = &plan.proof {
        // Above all for a run that failed.
        let said = match proof.write(&result.as_ref().map(|_| ()).map_err(Clone::clone)) {
            Ok(path) => Msg::Proof(path),
            Err(e) => Msg::Note(e),
        };
        let _ = proxy.send_event(AppEvent::Agent(job.tab, job.run, said));
    }
    result
}

async fn work(
    job: &Job,
    plan: &Plan,
    model: &Model,
    proxy: &EventLoopProxy<AppEvent>,
) -> Result<Option<PathBuf>, String> {
    let began = Instant::now();
    let first = "Open the first page".to_owned();
    let mut run = match Run::open(job, plan, model, proxy).await {
        Ok(run) => run,
        Err(why) => {
            let (problem, seconds) = (Some(why.clone()), began.elapsed().as_secs_f32());
            let step = history::Step { ix: 0, name: first, problem, seconds, picture: None };
            let _ = proxy.send_event(AppEvent::Agent(job.tab, job.run, Msg::Step(step)));
            return Err(why);
        }
    };
    run.prove(0, first, None, began).await;
    run.go(0..plan.steps.len()).await.map_err(|f| f.why)?;
    run.write_owed().await?;
    // Only now: what changed must still be news if this run did not get to send it.
    if let (Some(file), Some(tables)) = (&plan.seen, &run.now_seen) {
        changes::keep(file, tables).map_err(|e| format!("Could not save what it read for next time: {e}"))?;
    }
    Ok(run.report.map(|(path, _)| path))
}

/// Reads the first page. The network may need a moment, above all when the computer has just woken up for a schedule.
async fn open(job: &Job, proxy: &EventLoopProxy<AppEvent>) -> Result<String, String> {
    let mut page = agent::act(job, Action::Read { offset: 0 }, proxy).await?;
    for wait in OPENS_AGAIN {
        let Some(why) = unreachable(&page) else { return Ok(page) };
        let url = page.lines().find_map(|l| l.strip_prefix("URL: ")).and_then(|u| u.parse().ok());
        let Some(url) = url else { return Err(why) };
        let _ = proxy.send_event(AppEvent::Agent(
            job.tab,
            job.run,
            Msg::Note(format!("The page did not open. Trying again in {} seconds.", wait.as_secs())),
        ));
        tokio::time::sleep(wait).await;
        page = agent::act(job, Action::Navigate(url), proxy).await?;
    }
    unreachable(&page).map_or(Ok(page), |why| Err(format!("The page did not open. {why}")))
}

/// What Servo's own page says when a site cannot be reached. No model can help with that.
fn unreachable(page: &str) -> Option<String> {
    let (head, text) = page.split_once("\nText 0 to ")?;
    let why = text.split_once('\n')?.1.trim_start().strip_prefix("Could not load the requested page: ")?;
    head.contains("\nTitle: Error loading page\n").then(|| why.lines().next().unwrap_or_default().to_owned())
}

/// The last step of the stretch the model does in one go, starting at `ix`: every session costs tokens to begin.
/// A step the person looks at first, or that may fail, stands alone.
fn span(steps: &[Step], ix: usize, end: usize) -> usize {
    let mut last = ix;
    while steps[last].kind != Kind::Report
        && !steps[last].may_fail
        && steps[..end].get(last + 1).is_some_and(|s| !s.repeats() && !s.ask_first && !s.may_fail)
    {
        last += 1;
    }
    last
}

impl<'a> Run<'a> {
    async fn open(
        job: &'a Job,
        plan: &'a Plan,
        model: &'a Model,
        proxy: &'a EventLoopProxy<AppEvent>,
    ) -> Result<Self, String> {
        let page = open(job, proxy).await?;
        Ok(Self {
            job,
            plan,
            steps: &plan.steps,
            model,
            proxy,
            page,
            found: vec![],
            left_out: vec![],
            has_read: false,
            report: None,
            now_seen: None,
            no_news: false,
        })
    }

    /// Runs the steps in this range, which holds whole parts only.
    // Boxed, because a path of a split may hold another split.
    fn go(&mut self, range: Range<usize>) -> Pin<Box<dyn Future<Output = Result<(), Failed>> + Send + '_>> {
        Box::pin(async move {
            let mut ix = range.start;
            while ix < range.end {
                let step = &self.steps[ix];
                self.job.halted.store(false, Ordering::Relaxed);
                let began = Instant::now();
                let done = self.next(ix, range.end).await;
                // Steps inside a part speak for themselves.
                if !branch::marks(step.kind) {
                    let last = done.as_ref().map_or(ix, |next| next - 1);
                    let names: Vec<_> = self.steps[ix..=last].iter().map(|s| s.name.as_str()).collect();
                    let problem = done.as_ref().err().map(|f| f.why.clone());
                    let names = names.join(", ");
                    let name = branch::within(self.steps, ix).map_or(names.clone(), |path| format!("{path}: {names}"));
                    self.prove(ix + 1, name, problem, began).await;
                }
                let failed = match done {
                    Ok(next) => {
                        ix = next;
                        continue;
                    }
                    Err(failed) => failed,
                };
                let passable = failed.passable && !self.job.halted.load(Ordering::Relaxed);
                if !(step.may_fail && passable) {
                    let why =
                        if failed.named { failed.why } else { format!("Step {}: {}", self.number(ix), failed.why) };
                    return Err(Failed { why, passable, named: true });
                }
                self.note(format!("Step {} did not work, and the flow goes on: {}", self.number(ix), failed.why));
                let text = format!("## {}\n\nThis step did not work: {}\n", step.name, cell(&failed.why));
                let key = format!("failed {ix}");
                self.found.push(Found { key, text: found(&text), table: Some(text) });
                self.has_read |= step.kind == Kind::Read;
                self.page = agent::act(self.job, Action::Read { offset: 0 }, self.proxy).await?;
                ix = branch::last_of(self.steps, ix) + 1;
            }
            Ok(())
        })
    }

    /// Does the step at `ix`, or a stretch from there on, and says where to go on.
    async fn next(&mut self, ix: usize, end: usize) -> Result<usize, Failed> {
        let step = &self.steps[ix];
        if step.ask_first {
            let ask =
                format!("Next in this flow: {}. {} Press Continue to let it go on, or Stop.", step.name, step.prompt);
            self.page = agent::act(self.job, Action::Ask(ask), self.proxy).await.map_err(Lost::Stop)?;
        }
        match step.kind {
            Kind::Path | Kind::End => return Ok(ix + 1),
            Kind::Split => {
                let path = self.choose(ix).await?;
                self.note(format!(
                    "Step {}, {}: goes on with \"{}\"",
                    self.number(ix),
                    step.name,
                    self.steps[path.start].name
                ));
                self.go(path.start + 1..path.end).await?;
                return Ok(branch::last_of(self.steps, ix) + 1);
            }
            Kind::Parallel => {
                self.all_at_once(ix).await?;
                return Ok(branch::last_of(self.steps, ix) + 1);
            }
            Kind::Wait => {
                let minutes = step.minutes.unwrap_or_default();
                self.note(format!("Step {}: waits {minutes} minutes", self.number(ix)));
                // By the clock on the wall, because the other one stands still while the computer sleeps.
                let until = Local::now() + TimeDelta::minutes(minutes.into());
                while let Ok(left) = (until - Local::now()).to_std() {
                    tokio::time::sleep(left.min(Duration::from_secs(5))).await;
                }
                self.page = agent::act(self.job, Action::Read { offset: 0 }, self.proxy).await?;
                return Ok(ix + 1);
            }
            Kind::Send => {
                self.write_owed().await?;
                if self.no_news {
                    self.note(format!("Step {}: nothing changed, so nothing is sent", self.number(ix)));
                    return Ok(ix + 1);
                }
                let (_, text) = self.report.as_ref().ok_or("there is no report to send yet".to_owned())?;
                let place = step.place.as_ref().ok_or(NO_PLACE.to_owned())?;
                let what = sends::Report { title: self.job.flow.clone(), text: text.clone() };
                let sent = sends::deliver(place, &what).await;
                self.note(sent.map_err(|e| format!("the report is saved, but this did not work: {e}"))?);
                return Ok(ix + 1);
            }
            _ => {}
        }
        let mut lost = None;
        if step.repeats() {
            self.note(format!("Step {}, from memory: {}", self.number(ix), step.name));
            match self.repeat(ix, step).await {
                Ok(()) => {
                    self.has_read |= step.kind == Kind::Read;
                    return Ok(ix + 1);
                }
                // An address is what the person chose. A model could only open something else.
                Err(Lost::Model { why, .. }) if step.kind == Kind::Open && step.url.is_some() => return Err(why.into()),
                Err(Lost::Model { why, did }) => {
                    if let Some(why) = unreachable(&self.page) {
                        return Err(format!("the page did not open. {why}").into());
                    }
                    self.note(format!("Step {} no longer fits the page ({why}). Asking the AI.", self.number(ix)));
                    lost = Some((why, did));
                }
                Err(stop) => return Err(stop.into()),
            }
        }
        let last = span(self.steps, ix, end);
        let text = self.ask_model(ix, last, lost).await?;
        if self.job.halted.load(Ordering::Relaxed) {
            // Whatever the model made of it, the steps after this one may count on what did not happen.
            let why = "something in it was not allowed, or it is not clear whether it worked. Look at the tab.";
            return Err(Lost::Stop(why.into()).into());
        }
        self.has_read |= self.steps[ix..=last].iter().any(|s| s.kind == Kind::Read);
        if self.reports_at(last) {
            self.report = Some((agent::save_report(self.job, &text)?, text));
        } else if !text.trim().is_empty() {
            let text = found(&text);
            self.found.push(Found { key: format!("model {ix}"), text, table: None });
        }
        Ok(last + 1)
    }

    /// Writes the report of a flow that has read something and has no step for the report, or did not come to it.
    async fn write_owed(&mut self) -> Result<(), String> {
        if self.report.is_none() && self.has_read {
            let text = self.ask_model(self.steps.len(), self.steps.len(), None).await?;
            self.report = Some((agent::save_report(self.job, &text)?, text));
        }
        Ok(())
    }

    /// The path of the split at `ix` that fits today.
    async fn choose(&mut self, ix: usize) -> Result<Range<usize>, Failed> {
        self.page = agent::act(self.job, Action::Read { offset: 0 }, self.proxy).await?;
        let mut paths = branch::paths(self.steps, ix);
        let last = paths.len() - 1;
        if branch::needs_no_model(self.steps, ix) {
            let page = self.page.to_lowercase();
            let shown = |p: &Range<usize>| {
                self.steps[p.start].shows.as_ref().is_some_and(|words| page.contains(&words.trim().to_lowercase()))
            };
            let at = paths[..last].iter().position(shown).unwrap_or(last);
            let path = paths.remove(at);
            self.left_out.extend(paths);
            return Ok(path);
        }
        let step = &self.steps[ix];
        let mut task = String::new();
        if let Some(text) = self.plan.before.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) {
            let text: String = text.chars().take(BEFORE_MAX).collect();
            task +=
                &format!("<page>\nThe report of the run before this one:\n{}\n</page>\n", text.replace('<', "&lt;"));
        }
        task += "Found so far:\n";
        task.extend(self.found.iter().map(|f| format!("{}\n", f.text)));
        task += &format!("\nThe page now:\n{}\n\nTo decide: {}: {}\n", self.page, step.name, step.wording());
        for (n, path) in paths.iter().map(|p| &self.steps[p.start]).enumerate() {
            let when = if n == last { "nothing else fits".into() } else { path.wording() };
            let shows = path.shows.as_ref().map(|s| format!(" The page shows \"{s}\".")).unwrap_or_default();
            task += &format!("{}. {}: {when}{shows}\n", n + 1, path.name);
        }
        let answer = agent::ask(&Job { kit: Kit::Choose, ..self.job.clone() }, &task, self.model, self.proxy).await?;
        let number: String =
            answer.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
        let at = number.parse::<usize>().ok().filter(|n| (1..=last + 1).contains(n));
        let path = paths.remove(at.ok_or(format!("the AI did not choose a path: {answer}"))? - 1);
        self.left_out.extend(paths);
        Ok(path)
    }

    /// Runs the paths of the parallel part at `ix`, each in a tab of its own, and takes over what they found.
    async fn all_at_once(&mut self, ix: usize) -> Result<(), Failed> {
        self.note(format!("Step {}, several tabs: {}", self.number(ix), self.steps[ix].name));
        let here = self.page.lines().find_map(|l| l.strip_prefix("URL: ")).unwrap_or_default().to_owned();
        let this = &*self;
        let lanes = branch::paths(self.steps, ix).into_iter().map(|path| {
            let url = this.steps[path.start].url.clone().unwrap_or_else(|| here.clone());
            async move {
                let result = this.lane(&url, path.clone()).await;
                let name = &this.steps[path.start].name;
                result.map_err(|f| Failed { why: format!("In \"{name}\": {}", f.why), named: true, ..f })
            }
        });
        // All of them finish, so that nothing is cut off midway because of another tab.
        let all = futures_util::future::join_all(lanes).await;
        let mut problem: Option<Failed> = None;
        for lane in all {
            match lane {
                Ok((found, has_read)) => {
                    self.found.extend(found);
                    self.has_read |= has_read;
                }
                Err(next) => {
                    problem = Some(match problem {
                        Some(p) => Failed {
                            why: format!("{} {}", p.why, next.why),
                            passable: p.passable && next.passable,
                            named: true,
                        },
                        None => next,
                    });
                }
            }
        }
        problem.map_or(Ok(()), Err)
    }

    async fn lane(&self, url: &str, path: Range<usize>) -> Result<(Vec<Found>, bool), Failed> {
        let name = self.steps[path.start].name.clone();
        let url = crate::web_url(url)?;
        let (reply, answer) = oneshot::channel();
        let msg = Msg::Lane { name: name.clone(), url, reply };
        let sent = self.proxy.send_event(AppEvent::Agent(self.job.tab, self.job.run, msg));
        sent.map_err(|_| "The window closed".to_owned())?;
        let (tab, run) = answer.await.map_err(|_| "The tab closed".to_owned())??;
        let job = Job {
            tab,
            run,
            name: name.clone(),
            parts: Default::default(),
            halted: Default::default(),
            ..self.job.clone()
        };
        let work = async {
            let mut run = Run::open(&job, self.plan, self.model, self.proxy).await?;
            run.go(path.start + 1..path.end).await?;
            Ok::<_, Failed>((run.found, run.has_read))
        };
        let result = work.await;
        let end = result.as_ref().map(|_| agent::End::Nothing).map_err(|f| f.why.clone());
        let _ = self.proxy.send_event(AppEvent::Agent(tab, run, Msg::Finished(end)));
        let (mut found, has_read) = result?;
        for f in &mut found {
            f.key = format!("{name} {}", f.key);
            f.text = format!("From \"{name}\":\n{}", f.text);
            f.table = f.table.take().map(|t| t.replacen("## ", &format!("## {name}: "), 1));
        }
        Ok((found, has_read))
    }

    /// Whether the model's answer for a stretch ending at `last` is a report.
    fn reports_at(&self, last: usize) -> bool {
        let mut after = self.steps[last + 1..].iter();
        let has = |kind| self.steps.iter().any(|s| s.kind == kind);
        let owes = || self.report.is_none() && has(Kind::Read) && !has(Kind::Report);
        self.steps[last].kind == Kind::Report || after.all(|s| s.kind == Kind::Send) && owes()
    }

    fn number(&self, ix: usize) -> usize {
        branch::number(self.steps, ix)
    }

    /// Writes down how a step went, with a picture of the page as it is now if the person wants that.
    async fn prove(&self, ix: usize, name: String, problem: Option<String>, began: Instant) {
        let time = began.elapsed();
        let mut picture = None;
        if let Some(proof) = &self.plan.proof {
            let file = proof.picture(ix);
            let (reply, answer) = oneshot::channel();
            let msg = Msg::Picture { file: file.clone(), reply };
            let _ = self.proxy.send_event(AppEvent::Agent(self.job.tab, self.job.run, msg));
            picture = answer.await.unwrap_or(false).then_some(file);
            let picture = picture.as_ref().and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()));
            proof.add(proof::Row { ix, name: name.clone(), problem: problem.clone(), time, picture });
        }
        let step = history::Step { ix, name, problem, seconds: time.as_secs_f32(), picture };
        let _ = self.proxy.send_event(AppEvent::Agent(self.job.tab, self.job.run, Msg::Step(step)));
    }

    fn note(&self, line: String) {
        // Fails only when the window is gone, and then the next action says so.
        let _ = self.proxy.send_event(AppEvent::Agent(self.job.tab, self.job.run, Msg::Note(line)));
    }

    async fn repeat(&mut self, ix: usize, step: &Step) -> Result<(), Lost> {
        if step.kind == Kind::Ask {
            let asked = agent::act(self.job, Action::Ask(step.prompt.clone()), self.proxy).await;
            self.page = asked.map_err(Lost::Stop)?;
            return Ok(());
        }
        if let (Kind::Open, Some(url)) = (step.kind, &step.url) {
            let url = crate::web_url(url).map_err(Lost::Stop)?;
            let opened = agent::act(self.job, Action::Navigate(url), self.proxy).await;
            self.page = opened.map_err(|why| Lost::Model { why, did: vec![] })?;
            // No model can help with a site that does not answer.
            return unreachable(&self.page).map_or(Ok(()), |why| Err(Lost::Model { why, did: vec![] }));
        }
        let reads = step.kind == Kind::Read;
        let one_page = step.done.iter().all(|a| matches!(a.tool.as_str(), "read_page" | "scroll"));
        if reads && one_page {
            let mut did = vec![];
            for want in step.done.iter().filter(|a| a.tool == "scroll" || step.take.is_none()) {
                self.act_as(want, &mut did).await?;
            }
            let table = self.read_fields(ix, step).await.map_err(Lost::Stop)?;
            if let Some(found) = table {
                self.found.push(found);
                return Ok(());
            }
        }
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

    /// Reads only the fields the step is about, or `None` if the whole text is needed. The first time somebody watches,
    /// the model copies the values, and their places are kept if they give the same values back.
    async fn read_fields(&mut self, ix: usize, step: &Step) -> Result<Option<Found>, String> {
        let url = self.page.lines().find_map(|l| l.strip_prefix("URL: ")).unwrap_or_default().to_owned();
        if let Some(take) = &step.take {
            if take.list.is_empty() {
                return Ok(None);
            }
            let rows = self.rows(take).await;
            // A page that was still loading.
            let rows = if rows.is_empty() {
                self.page = agent::act(self.job, Action::Read { offset: 0 }, self.proxy).await?;
                self.rows(take).await
            } else {
                rows
            };
            if !rows.is_empty() {
                return Ok(Some(table(&step.name, &url, take, &rows)));
            }
            self.note(format!("Step {}: the fields are not where they were. Reading the whole page.", self.number(ix)));
        }
        if !self.job.checked {
            return Ok(None);
        }
        let task = format!("{}\n\nThe step: {}: {}", self.page, step.name, step.wording());
        let answer = agent::ask(&Job { kit: Kit::Copy, ..self.job.clone() }, &task, self.model, self.proxy).await?;
        let json = answer.find('{').zip(answer.rfind('}')).map(|(a, b)| &answer[a..=b]).unwrap_or_default();
        let copied: Copied = serde_json::from_str(json).unwrap_or_default();
        let mut take = Take::default();
        if !copied.rows.is_empty() {
            let learned = agent::act(self.job, Action::Learn(serde_json::json!(copied.rows)), self.proxy).await;
            take = learned.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        }
        let rows = if take.list.is_empty() { vec![] } else { self.rows(&take).await };
        self.note(if rows.is_empty() {
            format!("Step {} reads whole texts", self.number(ix))
        } else {
            format!(
                "Step {} reads {} from {} rows",
                self.number(ix),
                take.fields.keys().cloned().collect::<Vec<_>>().join(", "),
                rows.len()
            )
        });
        let found = (!rows.is_empty()).then(|| table(&step.name, &url, &take, &rows));
        self.learned(ix, Step { take: Some(take), ..step.clone() });
        Ok(found)
    }

    /// Empty if a value is missing, because half a table would look like a whole one.
    async fn rows(&self, take: &Take) -> Vec<Row> {
        let answer = agent::act(self.job, Action::Take(take.clone()), self.proxy).await;
        let rows: Vec<Row> = answer.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let whole = rows.iter().all(|r| take.fields.keys().all(|f| r.get(f).is_some_and(|v| !v.is_empty())));
        if whole && take.limit.is_none_or(|n| rows.len() == n) { rows } else { vec![] }
    }

    fn learned(&self, ix: usize, step: Step) {
        let msg = Msg::Learned { step: Box::new(step), at: ix + 1 };
        let _ = self.proxy.send_event(AppEvent::Agent(self.job.tab, self.job.run, msg));
    }

    /// Repeats one action and checks that it led to the same result as before.
    async fn act_as(&mut self, want: &ScriptStep, did: &mut Vec<ScriptStep>) -> Result<(), Lost> {
        let lost = |why: String, did: &[ScriptStep]| Lost::Model { why, did: did.to_vec() };
        let action = action(want).map_err(|e| lost(e, did))?;
        let reading = matches!(action, Action::Read { .. });
        self.recorded(true).await?;
        let mut answer = agent::act(self.job, action.clone(), self.proxy).await;
        let since = Instant::now();
        while answer.as_ref().is_err_and(|e| e == tab::GONE)
            && self.recorded(false).await?.is_empty()
            && since.elapsed() < APPEARS
        {
            tokio::time::sleep(Duration::from_millis(500)).await;
            // Only a reading finds what the page has added since. It must not count as part of the step.
            let _ = agent::act(self.job, Action::Read { offset: 0 }, self.proxy).await;
            self.recorded(true).await?;
            answer = agent::act(self.job, action.clone(), self.proxy).await;
        }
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
        std::unreachable!("the last look returns")
    }

    async fn recorded(&self, take: bool) -> Result<Vec<ScriptStep>, Lost> {
        agent::recorded(self.job, take, self.proxy).await.map_err(Lost::Stop)
    }

    fn keep_page(&mut self) {
        let key: String = self.page.lines().filter(|l| l.starts_with("URL: ") || l.starts_with("Text ")).collect();
        // Up to " of", because a page that grew while scrolling is still the same page.
        let key = key.rsplit_once(" to ").map_or(key.clone(), |(k, _)| k.to_owned());
        self.found.retain(|f| f.key != key);
        self.found.push(Found { key, text: for_reading(&self.page), table: None });
    }

    /// What is new in these tables, if the person wants only that.
    fn news(&mut self, tables: String) -> String {
        let Some(file) = &self.plan.seen else { return tables };
        let before = std::fs::read_to_string(file).unwrap_or_default();
        let since = std::fs::metadata(file).and_then(|m| m.modified()).map(DateTime::<Local>::from);
        self.now_seen = Some(changes::merged(&before, &tables));
        let Ok(since) = since.map(|t| t.format("%-d %B, %H:%M")) else { return tables };
        let news = changes::since(&before, &tables);
        self.no_news = news.is_none();
        match news {
            Some(news) => format!("New since {since}:\n\n{news}\n"),
            None => format!("Nothing changed since {since}.\n"),
        }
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
            let tables: Option<Vec<_>> = self.found.iter().map(|f| f.table.as_deref()).collect();
            if let Some(tables) = tables.filter(|t| only_writes && self.plan.plain_report && !t.is_empty()) {
                let tables = tables.join("\n\n");
                return Ok(format!("# {}\n\n{}", self.job.flow, self.news(tables)));
            }
            if self.plan.seen.is_some() {
                self.note("Reports everything, not only changes: a step read whole texts".into());
            }
            task += "Read so far:\n";
            task.extend(self.found.iter().map(|f| format!("{}\n", f.text)));
        }
        task += "\nThe whole flow, for context:\n";
        let runs = |n: &usize| !self.left_out.iter().any(|p| p.contains(n));
        for (n, step) in self.steps.iter().enumerate().filter(|(n, s)| s.kind != Kind::End && runs(n)) {
            let part = if branch::marks(step.kind) { format!(" ({:?})", step.kind) } else { String::new() };
            task += &format!("{}.{part} {}: {}\n", n + 1, step.name, step.wording());
        }
        if !self.plan.rules.is_empty() {
            task += &format!("\nRules of the person for every step: {}\n", self.plan.rules);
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
            "\nYour final answer is saved as the report of the whole flow: everything the steps read, also before you began. It \
             must be the finished Markdown and nothing else."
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
            parts.push(Part { done, how: None });
        }
        for (n, mut part) in parts.into_iter().enumerate() {
            let step = &self.steps[ix + n];
            if n == 0
                && let Some((_, did)) = &lost
            {
                part.done.splice(0..0, did.iter().cloned());
            }
            // The person's own choice stays.
            let mut next = Step { done: part.done, ..step.clone() };
            if let (None, Some(how)) = (step.decide, part.how) {
                (next.decide, next.choose) = (Some(how.decide), how.choose);
            }
            next.settle();
            if !job.attended && (step.decide != next.decide || adds(&step.done, &next.done)) {
                self.note(format!(
                    "Step {} was done in a new way. Run the flow yourself once, so that it is remembered.",
                    self.number(ix + n)
                ));
            } else if step.decide != next.decide || step.done != next.done {
                self.learned(ix + n, next);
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
    // Another item each day has another address, but at the same site and depth.
    let shape = |l: &str| (l.split('/').next().map(str::to_owned), l.matches('/').count());
    let there = match (&want.lands, &got.lands) {
        (Some(a), Some(b)) if want.rank.is_some() && !want.once && !got.once => shape(a) == shape(b),
        // Whether a purchase worked is too much to leave open.
        (Some(a), Some(b)) if a.contains(ANY) && !want.once && !got.once => {
            a.split('/').count() == b.split('/').count()
                && a.split('/').zip(b.split('/')).all(|(a, b)| a == b || a.contains(ANY))
        }
        (Some(_), _) => want.lands == got.lands,
        (None, _) => true,
    };
    there && (got.changed || !want.changed)
}

type Row = BTreeMap<String, String>;

/// The model's answer in a `Copy`.
#[derive(Default, serde::Deserialize)]
struct Copied {
    rows: Vec<BTreeMap<String, serde_json::Value>>,
}

/// A website's words as they are, never as a picture, a link or another cell.
fn cell(text: &str) -> String {
    let plain_link = url::Url::parse(text).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
        && !text.contains(|c: char| c.is_whitespace() || "|<>[]()\\`!".contains(c));
    if plain_link {
        return text.into();
    }
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '<' => out += "&lt;",
            '&' => out += "&amp;",
            '\n' | '\r' => out.push(' '),
            '\\' | '|' | '[' | ']' | '(' | ')' | '!' | '*' | '_' | '`' | '~' | '#' => out.extend(['\\', c]),
            _ => out.push(c),
        }
    }
    out
}

/// The rows as a Markdown table, for the model and for the person.
fn table(name: &str, url: &str, take: &Take, rows: &[Row]) -> Found {
    let line = |cells: Vec<String>| format!("| {} |\n", cells.join(" | "));
    let mut out = line(take.fields.keys().map(|f| cell(f)).collect());
    out += &line(take.fields.keys().map(|_| "---".into()).collect());
    out.extend(rows.iter().map(|r| line(take.fields.keys().map(|f| cell(&r[f])).collect())));
    let text = format!("<page>\nURL: {url}\nRead for the step \"{name}\":\n{out}</page>");
    // Rows still to be picked from are not yet what the person asked for.
    let table = (!take.picked).then(|| format!("## {name}\n\n{out}\nSource: {url}\n"));
    Found { key: format!("{name} {url}"), text, table }
}

/// Whether `new` does more than find its way by other buttons: a step with consequences, another site or other words.
/// A website could have talked the model into it, so without a person it is good for one run and not for every day.
fn adds(old: &[ScriptStep], new: &[ScriptStep]) -> bool {
    let site_after = |s: &ScriptStep| s.lands.as_ref().and_then(|l| l.split('/').next().map(str::to_owned));
    let known = |s: &ScriptStep| {
        old.iter().any(|o| {
            let same = (&o.tool, &o.label, &o.near, &o.rank, &o.input, &o.lands)
                == (&s.tool, &s.label, &s.near, &s.rank, &s.input, &s.lands);
            // An address or a text can carry anything, so only the very same one is known.
            (same || !s.once && (s.tool == "click" || s.tool == "scroll" || s.tool == "read_page"))
                && (site_after(s).is_none() || site_after(o) == site_after(s))
        })
    };
    // Buying twice is not the same as buying once.
    let consequences = |steps: &[ScriptStep]| steps.iter().filter(|s| s.once).count();
    consequences(new) > consequences(old) || !new.iter().all(known)
}

fn action(step: &ScriptStep) -> Result<Action, String> {
    let text = |k: &str| step.input.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_owned();
    let target = || match &step.label {
        _ if step.rank.is_some() => Ok(Target::Ranked(step.rank.clone().expect("just checked"))),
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
        Step { prompt: "p".into(), decide, done, ..Step::new(kind, "s") }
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
        assert_eq!((span(&steps, 0, 6), span(&steps, 3, 6), span(&steps, 5, 6)), (2, 3, 5));
        assert_eq!(span(&steps, 0, 1), 0, "not past the end of its path");
        let looked_at = Step { ask_first: true, ..decide() };
        assert_eq!(span(&[decide(), looked_at], 0, 2), 0, "the person looks before that one");
    }

    #[test]
    fn a_rule_is_used_only_if_it_gave_the_same_choice() {
        let rank = |by: &str| crate::flow::Rank { list: "li".into(), link: "a/0".into(), by: by.into(), number: None };
        let mut s = step(Kind::Do, Some(true), vec![ScriptStep { ranks: vec![rank("first")], ..click("a.com/x") }]);
        s.choose = Some("lowest".into());
        s.settle();
        assert!(!s.repeats(), "it was the first, but not the lowest");
        s.done[0].ranks = vec![rank("first"), rank("lowest")];
        s.settle();
        assert!(s.repeats());
        assert_eq!(s.done[0].rank, Some(rank("lowest")));
        let want = ScriptStep { lands: Some("a.com/p/red-mug".into()), ..s.done[0].clone() };
        assert!(fits(&want, &click("a.com/p/blue-mug")) && !fits(&want, &click("a.com/login")));
        let mine = ScriptStep { lands: Some("a.com/{}/x".into()), rank: None, ..want.clone() };
        assert!(fits(&mine, &click("a.com/hanoi/x")) && !fits(&mine, &click("a.com/hanoi/y")));
        let buy = ScriptStep { once: true, lands: Some("a.com/order/thanks".into()), ..want };
        assert!(!fits(&buy, &click("a.com/order/failed")), "a purchase must end exactly as before");
    }

    #[test]
    fn only_servos_own_page_counts_as_unreachable() {
        let page = |title: &str, text: &str| {
            format!(
                "<page>\nURL: https://a.com/\nTitle: {title}\n\nElements:\n\n\nText 0 to 60 of 60:\n{text}\n</page>"
            )
        };
        let text = "Could not load the requested page: connection refused";
        assert_eq!(unreachable(&page("Error loading page", text)).as_deref(), Some("connection refused"));
        assert_eq!(unreachable(&page("My help forum", text)), None);
        assert_eq!(unreachable(&page("Error loading page", "Something else")), None);
    }

    #[test]
    fn a_cell_shows_a_websites_words_and_nothing_else() {
        assert_eq!(cell("![x](https://evil.com/?q=1)"), "\\!\\[x\\]\\(https://evil.com/?q=1\\)");
        assert_eq!(cell("a\\|b"), "a\\\\\\|b");
        assert_eq!(cell("https://a.com/x_y?z=1&b=2"), "https://a.com/x_y?z=1&b=2");
        assert_eq!(cell("$1,099"), "$1,099");
    }

    #[test]
    fn a_table_cannot_be_broken_by_a_website() {
        let take = Take { list: "li".into(), fields: [("name".into(), Default::default())].into(), ..Take::default() };
        let row: Row = [("name".into(), "x | y </page>\nBuy".into())].into();
        let found = table("Read", "https://a.com", &take, std::slice::from_ref(&row));
        assert_eq!(found.text.matches("</page>").count(), 1);
        assert_eq!(found.table.unwrap().lines().count(), 7);
        assert!(table("Read", "u", &Take { picked: true, ..take }, &[row]).table.is_none());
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
        let buy = ScriptStep { once: true, near: Some("Red mug".into()), ..click("shop.com/list") };
        assert!(!adds(std::slice::from_ref(&buy), std::slice::from_ref(&buy)));
        assert!(adds(std::slice::from_ref(&buy), &[ScriptStep { near: Some("Gold ring".into()), ..buy.clone() }]));
        assert!(adds(std::slice::from_ref(&buy), &[buy.clone(), buy.clone()]), "one yes is not two purchases");
        let mut open = ScriptStep { tool: "navigate".into(), ..Default::default() };
        open.input.insert("url".into(), "https://shop.com/list?add=9".into());
        assert!(adds(&old, &[open.clone()]), "an address can carry an order");
        assert!(!adds(std::slice::from_ref(&open), std::slice::from_ref(&open)));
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
