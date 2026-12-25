//! A flow being built by hand: the draft, what can be done to it, and how it is saved. How it looks is in `editor_ui.rs`.
//!
//! The draft is the same list of steps as in the file (see `branch.rs`), so a step's place in it is its number everywhere.
//!
//! Left out on purpose: a pretended run. The real one shows more, and costs nothing once the steps are learned.

use std::path::{Path, PathBuf};

use crate::branch;
use crate::flow::{self, Flow, Kind, Step};

const UNDO_MAX: usize = 80;

pub enum Cmd {
    /// A saved flow, or a new one.
    Open(Option<PathBuf>),
    Save {
        run: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chosen {
    /// How the flow starts, and what counts for all of it.
    Flow,
    Step(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Held {
    New(Kind),
    Step(usize),
}

pub struct Editor {
    pub flow: Flow,
    pub file: Option<PathBuf>,
    /// The draft as it was last saved.
    saved: String,
    /// The places it sent to then. One that is gone from the draft was taken out by the person.
    sends: Vec<String>,
    pub chosen: Chosen,
    past: Vec<Flow>,
    next: Vec<Flow>,
    /// The field being typed in: one undo takes back all of it.
    typing: Option<egui::Id>,
    pub held: Option<Held>,
    /// The part of the canvas in view.
    pub view: egui::Rect,
    /// The room the canvas had then.
    pub room: egui::Vec2,
    /// Bring the chosen step into view.
    pub reveal: bool,
    pub note: Option<Result<String, String>>,
    /// The person wants to leave a draft that is not saved.
    pub leaving: bool,
}

impl Editor {
    pub fn open(file: Option<&Path>) -> Result<Self, String> {
        let flow = match file {
            Some(file) => flow::load(file)?,
            None => blank()?,
        };
        if flow.steps.is_empty() {
            return Err("This flow was written as text for several agents, and can only be changed in its file.".into());
        }
        let mut editor = Self {
            flow,
            file: file.map(Path::to_owned),
            saved: String::new(),
            sends: vec![],
            chosen: Chosen::Step(0),
            past: vec![],
            next: vec![],
            typing: None,
            held: None,
            view: egui::Rect::ZERO,
            room: egui::Vec2::ZERO,
            reveal: false,
            note: None,
            leaving: false,
        };
        if file.is_some() {
            editor.mark()?;
        }
        Ok(editor)
    }

    /// From here on, the draft counts as saved.
    fn mark(&mut self) -> Result<(), String> {
        (self.saved, self.sends) = (self.text()?, sends(&self.flow));
        Ok(())
    }

    fn text(&self) -> Result<String, String> {
        let mut flow = self.flow.clone();
        // Made again from the steps when it is read.
        flow.agents.clear();
        toml::to_string(&flow).map_err(|e| e.to_string())
    }

    pub fn number(&self, ix: usize) -> usize {
        // Without the first page, as in a run.
        branch::number(&self.flow.steps, ix) - 1
    }

    pub fn changed(&self) -> bool {
        self.text().is_ok_and(|t| t != self.saved)
    }

    /// Why it cannot be saved yet.
    pub fn problem(&self) -> Option<String> {
        if self.flow.name.trim().is_empty() {
            return Some("Give the flow a name.".into());
        }
        let empty =
            |s: &&Step| matches!(s.kind, Kind::Do | Kind::Read | Kind::Fill | Kind::Ask) && s.prompt.trim().is_empty();
        if let Some((ix, step)) = self.flow.steps.iter().enumerate().find(|(_, s)| empty(s)) {
            return Some(format!("{} needs instructions", step.called(ix)));
        }
        let nowhere =
            |s: &&Step| s.kind == Kind::Open && matches!(s.url.as_deref().map(str::trim), Some("" | "https://"));
        if let Some((ix, step)) = self.flow.steps.iter().enumerate().find(|(_, s)| nowhere(s)) {
            return Some(format!("{} needs an address", step.called(ix)));
        }
        self.text().and_then(|t| flow::parse(&t)).err()
    }

    fn remember(&mut self, before: Flow) {
        if self.past.len() == UNDO_MAX {
            self.past.remove(0);
        }
        self.past.push(before);
        self.next.clear();
    }

    pub fn change(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.flow.clone();
        change(self);
        self.typing = None;
        self.remember(before);
    }

    /// After typing in `field`. What a step has learned was for its old wording, so it is learned again.
    pub fn typed(&mut self, field: egui::Id, before: Flow) {
        for (new, old) in self.flow.steps.iter_mut().zip(&before.steps) {
            if (&new.prompt, &new.notes) != (&old.prompt, &old.notes) {
                (new.decide, new.choose, new.take) = (None, None, None);
                new.done.clear();
            }
        }
        if self.typing != Some(field) {
            self.typing = Some(field);
            self.remember(before);
        }
    }

    pub fn can_undo(&self) -> (bool, bool) {
        (!self.past.is_empty(), !self.next.is_empty())
    }

    pub fn undo(&mut self, forward: bool) {
        let (from, to) = if forward { (&mut self.next, &mut self.past) } else { (&mut self.past, &mut self.next) };
        let Some(flow) = from.pop() else { return };
        to.push(std::mem::replace(&mut self.flow, flow));
        self.typing = None;
        if matches!(self.chosen, Chosen::Step(ix) if ix >= self.flow.steps.len()) {
            self.chosen = Chosen::Flow;
        }
    }

    /// Puts a new step before the one at `at`.
    pub fn add(&mut self, kind: Kind, at: usize) {
        self.change(|e| {
            e.flow.steps.splice(at..at, new(kind));
            (e.chosen, e.reveal) = (Chosen::Step(at), true);
        });
    }

    /// Where a new step goes if the person only clicks its kind.
    pub fn after_chosen(&self) -> usize {
        match self.chosen {
            Chosen::Step(ix) if self.flow.steps[ix].kind == Kind::Path => ix + 1,
            Chosen::Step(ix) => branch::last_of(&self.flow.steps, ix) + 1,
            Chosen::Flow => self.flow.steps.len(),
        }
    }

    /// Whether the step at `ix`, with all it holds, may stand before the one at `at`.
    pub fn fits(&self, held: Held, at: usize) -> bool {
        match held {
            Held::New(_) => true,
            Held::Step(ix) => !(ix..=branch::last_of(&self.flow.steps, ix) + 1).contains(&at),
        }
    }

    pub fn put(&mut self, held: Held, at: usize) {
        if !self.fits(held, at) {
            return;
        }
        match held {
            Held::New(kind) => self.add(kind, at),
            Held::Step(ix) => self.change(|e| {
                let last = branch::last_of(&e.flow.steps, ix);
                let moved: Vec<_> = e.flow.steps.drain(ix..=last).collect();
                let at = if at > ix { at - moved.len() } else { at };
                e.flow.steps.splice(at..at, moved);
                e.chosen = Chosen::Step(at);
            }),
        }
    }

    pub fn copy(&mut self, ix: usize) {
        self.change(|e| {
            let last = branch::last_of(&e.flow.steps, ix);
            let copy = e.flow.steps[ix..=last].to_vec();
            e.flow.steps.splice(last + 1..last + 1, copy);
            (e.chosen, e.reveal) = (Chosen::Step(last + 1), true);
        });
    }

    /// Takes out a step with all it holds, or a path with its steps.
    pub fn remove(&mut self, ix: usize) {
        self.change(|e| {
            let end = e.end_of_path(ix).unwrap_or_else(|| branch::last_of(&e.flow.steps, ix) + 1);
            e.flow.steps.drain(ix..end);
            e.chosen = Chosen::Flow;
        });
    }

    /// The part a path belongs to.
    pub fn part_of(&self, path: usize) -> Option<usize> {
        let steps = &self.flow.steps;
        let holds =
            |ix: &usize| branch::holds(steps[*ix].kind) && branch::paths(steps, *ix).iter().any(|p| p.start == path);
        (0..path).rev().find(holds)
    }

    fn end_of_path(&self, path: usize) -> Option<usize> {
        let part = self.part_of(path)?;
        branch::paths(&self.flow.steps, part).into_iter().find(|p| p.start == path).map(|p| p.end)
    }

    /// The last path of a split stays last, because it is taken when nothing else fits.
    pub fn add_path(&mut self, part: usize) {
        let paths = branch::paths(&self.flow.steps, part);
        let split = self.flow.steps[part].kind == Kind::Split;
        let at = if split { paths.last().map(|p| p.start) } else { paths.last().map(|p| p.end) };
        let at = at.unwrap_or(part + 1);
        let name = if split { format!("Path {}", paths.len()) } else { format!("Agent {}", paths.len() + 1) };
        self.change(|e| {
            e.flow.steps.insert(at, Step::new(Kind::Path, &name));
            e.chosen = Chosen::Step(at);
        });
    }

    /// Writes the file. Settings and what was learned since it was opened come from there, since both change on their own.
    pub fn save(&mut self, dir: &Path) -> Result<PathBuf, String> {
        if let Some(problem) = self.problem() {
            return Err(problem);
        }
        let mut flow = flow::parse(&self.text()?)?;
        flow.agents.clear();
        if let Some(now) = self.file.as_ref().map(|f| flow::load(f)).transpose()? {
            keep(&mut flow, &now, &self.sends);
        }
        let path = flow::save(&flow, dir, self.file.as_deref())?;
        self.flow = flow;
        self.mark()?;
        self.file = Some(path.clone());
        self.leaving = false;
        Ok(path)
    }

    /// Takes over what a run has learned, unless the person is in the middle of a change.
    pub fn refresh(&mut self) {
        let same = !self.changed();
        if let (true, Some(Ok(flow))) = (same, self.file.as_ref().map(|f| flow::load(f)))
            && !flow.steps.is_empty()
        {
            self.flow = flow;
            let _ = self.mark();
            if matches!(self.chosen, Chosen::Step(ix) if ix >= self.flow.steps.len()) {
                self.chosen = Chosen::Flow;
            }
        }
    }
}

/// With a first task, because opening a page alone does nothing.
fn blank() -> Result<Flow, String> {
    let mut flow = flow::parse(
        "name = \"New flow\"\n[[step]]\ndo = \"open\"\nname = \"Open the website\"\nurl = \"https://example.com\"\n\
         [[step]]\ndo = \"do\"\nname = \"Do a task\"",
    )?;
    flow.steps[0].url = Some("https://".into());
    Ok(flow)
}

fn sends(flow: &Flow) -> Vec<String> {
    flow.steps.iter().filter(|s| s.kind == Kind::Send).map(|s| s.name.clone()).collect()
}

fn keep(flow: &mut Flow, now: &Flow, before: &[String]) {
    (flow.motion, flow.permissions) = (now.motion, now.permissions.clone());
    (flow.plain_report, flow.only_changes, flow.pictures) = (now.plain_report, now.only_changes, now.pictures);
    // Places to send to are added in the panel, at the end, also while the draft was open.
    let known = [sends(flow), before.to_vec()].concat();
    let new = now.steps.iter().filter(|s| s.kind == Kind::Send && !known.contains(&s.name));
    let new: Vec<_> = new.cloned().collect();
    flow.steps.extend(new);
    let mut left: Vec<_> = now.steps.iter().collect();
    // One that knows its way keeps it: two steps with the same words may read different things.
    for step in flow.steps.iter_mut().filter(|s| s.decide.is_none() && s.done.is_empty() && s.take.is_none()) {
        let same =
            |o: &&Step| (o.kind, &o.name, &o.prompt, &o.notes) == (step.kind, &step.name, &step.prompt, &step.notes);
        if let Some(old) = left.iter().position(same).map(|at| left.remove(at)) {
            let old = old.clone();
            (step.decide, step.choose, step.take, step.done) = (old.decide, old.choose, old.take, old.done);
        }
    }
}

fn new(kind: Kind) -> Vec<Step> {
    let step = |name: &str| Step::new(kind, name);
    let part = |first: &str, second: &str| {
        let mut all = vec![step(name(kind))];
        all.extend([first, second].map(|n| Step::new(Kind::Path, n)));
        all.push(Step::new(Kind::End, ""));
        all
    };
    match kind {
        Kind::Split => part("Yes", "Otherwise"),
        Kind::Parallel => part("Agent 1", "Agent 2"),
        Kind::Wait => vec![Step { minutes: Some(10), ..step(name(kind)) }],
        Kind::Open => vec![Step { url: Some("https://".into()), ..step(name(kind)) }],
        _ => vec![step(name(kind))],
    }
}

pub fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Open => "Open a page",
        Kind::Do => "Do a task",
        Kind::Read => "Collect information",
        Kind::Fill => "Fill in a form",
        Kind::Ask => "Ask me first",
        Kind::Report => "Write a report",
        Kind::Wait => "Wait",
        Kind::Split => "Split by condition",
        Kind::Parallel => "Work in parallel",
        Kind::Send => "Send the report",
        Kind::Path => "Path",
        Kind::End => "End",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(text: &str) -> Editor {
        let mut e = Editor::open(None).unwrap();
        e.flow.steps.truncate(1);
        e.flow.steps.extend(branch::tests::steps(text));
        for (ix, step) in e.flow.steps.iter_mut().enumerate() {
            step.name = ix.to_string();
        }
        e
    }

    fn names(e: &Editor) -> String {
        e.flow.steps.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_part_moves_with_all_it_holds_and_never_into_itself() {
        // 0 open, 1 r, 2 S, 3 |, 4 r, 5 |, 6 ., 7 r
        let mut e = editor("rS|r|.r");
        for inside in 2..=7 {
            assert!(!e.fits(Held::Step(2), inside), "{inside}");
        }
        e.put(Held::Step(2), 8);
        assert_eq!(names(&e), "0 1 7 2 3 4 5 6");
        assert_eq!(e.chosen, Chosen::Step(3));
        e.put(Held::Step(1), 6);
        assert_eq!(names(&e), "0 7 2 3 4 1 5 6", "a step can move into a path");
        e.undo(false);
        e.undo(false);
        assert_eq!(names(&e), "0 1 2 3 4 5 6 7");
        assert_eq!(branch::check(&e.flow.steps), Ok(()));
    }

    #[test]
    fn a_path_goes_with_its_steps_and_a_new_one_comes_before_the_last() {
        let mut e = editor("S|rS|r|.|.");
        assert_eq!((e.part_of(2), e.part_of(5), e.part_of(9)), (Some(1), Some(4), Some(1)));
        e.add_path(1);
        assert_eq!(e.chosen, Chosen::Step(9));
        e.remove(2);
        assert_eq!(names(&e), "0 1 Path 2 9 10");
    }

    #[test]
    fn a_new_wording_is_learned_again_and_undo_brings_the_old_back() {
        let mut e = editor("rr");
        e.flow.steps[1].decide = Some(false);
        e.flow.steps[2].decide = Some(false);
        for text in ["a", "ab"] {
            let before = e.flow.clone();
            e.flow.steps[1].prompt = text.into();
            e.typed(egui::Id::new("prompt"), before);
        }
        assert_eq!((e.flow.steps[1].decide, e.flow.steps[2].decide), (None, Some(false)));
        e.undo(false);
        assert_eq!((e.flow.steps[1].prompt.as_str(), e.flow.steps[1].decide), ("x", Some(false)));
    }

    #[test]
    fn saving_keeps_what_a_run_learned_meanwhile() {
        let e = editor("rr");
        let (mut mine, mut now) = (e.flow.clone(), e.flow.clone());
        now.steps[1].decide = Some(false);
        now.steps[2].decide = Some(false);
        now.plain_report = true;
        now.steps.push(Step::new(Kind::Send, "Send to Slack"));
        mine.steps[2].prompt = "new words".into();
        mine.steps.swap(1, 2);
        keep(&mut mine, &now, &[]);
        assert_eq!((mine.steps[1].decide, mine.steps[2].decide), (None, Some(false)));
        assert!(mine.plain_report && mine.steps[3].kind == Kind::Send);
        mine.steps.pop();
        keep(&mut mine, &now, &["Send to Slack".into()]);
        assert_eq!(mine.steps.len(), 3, "the person took it out, so nothing is sent");
    }
}
