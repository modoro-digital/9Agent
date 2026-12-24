//! Steps that hold other steps. The file stays one list, so that a step's number is its place in it:
//! `split` or `parallel`, then for each way a `path` and its steps, then `end`.
//!
//! A split takes the first path that fits, or its last one. In a parallel part every path runs, each in a tab of its own.
//!
//! Left out on purpose: loops, and parallel parts inside each other.

use std::ops::Range;

use crate::flow::{Kind, Step};

/// Each one is a page in memory.
pub const TOGETHER_MAX: usize = 5;
const DEPTH_MAX: usize = 4;

pub fn holds(kind: Kind) -> bool {
    matches!(kind, Kind::Split | Kind::Parallel)
}

/// Whether it only gives the others their order.
pub fn marks(kind: Kind) -> bool {
    holds(kind) || matches!(kind, Kind::Path | Kind::End)
}

/// The name of the path the step at `ix` is on.
pub fn within(steps: &[Step], ix: usize) -> Option<&str> {
    let mut inside = 0;
    for step in steps[..ix].iter().rev() {
        match step.kind {
            Kind::End => inside += 1,
            Kind::Path if inside == 0 => return Some(&step.name),
            kind if holds(kind) => inside -= 1,
            _ => {}
        }
    }
    None
}

pub fn any(steps: &[Step]) -> bool {
    steps.iter().any(|s| holds(s.kind))
}

/// The last place that belongs to the step at `ix`: its `end`, or itself.
pub fn last_of(steps: &[Step], ix: usize) -> usize {
    let mut open = 0;
    for (n, step) in steps.iter().enumerate().skip(ix) {
        if holds(step.kind) {
            open += 1;
        } else if step.kind == Kind::End {
            open -= 1;
        }
        if open <= 0 {
            return n;
        }
    }
    steps.len() - 1
}

/// The number the person sees: only steps that do something count. `steps` begin after the first page.
pub fn number(steps: &[Step], ix: usize) -> usize {
    steps[..=ix.min(steps.len() - 1)].iter().filter(|s| !matches!(s.kind, Kind::Path | Kind::End)).count()
}

/// The paths of the split or parallel part at `ix`, each from its `path` to the place after its last step.
pub fn paths(steps: &[Step], ix: usize) -> Vec<Range<usize>> {
    let end = last_of(steps, ix);
    let mut out: Vec<Range<usize>> = vec![];
    let mut at = ix + 1;
    while at < end {
        if steps[at].kind == Kind::Path {
            out.push(at..end);
            if let [.., before, _] = &mut out[..] {
                before.end = at;
            }
        }
        at = last_of(steps, at) + 1;
    }
    out
}

/// Whether the words on the page settle which path to take.
pub fn needs_no_model(steps: &[Step], split: usize) -> bool {
    let all = paths(steps, split);
    all.iter().rev().skip(1).all(|p| steps[p.start].shows.is_some())
}

pub fn check(steps: &[Step]) -> Result<(), String> {
    let mut open: Vec<(Kind, usize)> = vec![];
    for (ix, step) in steps.iter().enumerate() {
        let wrong = |what: &str| Err(format!("{}: {what}", step.called(ix)));
        if open.last().is_some_and(|(_, at)| *at + 1 == ix) && step.kind != Kind::Path {
            return wrong("the first path must follow at once");
        }
        let together = open.iter().any(|(k, _)| *k == Kind::Parallel);
        match step.kind {
            Kind::Path if open.is_empty() => return wrong("a path belongs into a split or a parallel part"),
            Kind::End if open.pop().is_none() => return wrong("there is nothing to end here"),
            Kind::Parallel if together => return wrong("a parallel part cannot stand inside another one"),
            Kind::Report | Kind::Send if together => return wrong("write and send the report after the parallel part"),
            Kind::Split | Kind::Parallel if open.len() == DEPTH_MAX => {
                return wrong("too many parts inside each other");
            }
            Kind::Split | Kind::Parallel => open.push((step.kind, ix)),
            _ => {}
        }
    }
    if let Some((_, at)) = open.last() {
        return Err(format!("{} has no end", steps[*at].called(*at)));
    }
    for (ix, step) in steps.iter().enumerate().filter(|(_, s)| holds(s.kind)) {
        let wrong = |what: String| Err(format!("{} {what}", step.called(ix)));
        let all = paths(steps, ix);
        if all.len() < 2 {
            return wrong("needs at least two paths".into());
        }
        if step.kind == Kind::Parallel && all.len() > TOGETHER_MAX {
            return wrong(format!("can have {TOGETHER_MAX} paths at most"));
        }
        let mut vague = all.iter().rev().skip(1).map(|p| &steps[p.start]);
        let vague = vague.rfind(|p| p.shows.as_ref().unwrap_or(&p.prompt).trim().is_empty());
        if let Some(path) = vague.filter(|_| step.kind == Kind::Split) {
            return wrong(format!("does not say when to take the path \"{}\"", path.name));
        }
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// "S" split, "P" parallel, "|" path, "." end, "r" read, "w" report.
    pub fn steps(text: &str) -> Vec<Step> {
        let kind = |c| match c {
            'S' => Kind::Split,
            'P' => Kind::Parallel,
            '|' => Kind::Path,
            '.' => Kind::End,
            'w' => Kind::Report,
            _ => Kind::Read,
        };
        text.chars().map(|c| Step { prompt: "x".into(), ..Step::new(kind(c), &c.to_string()) }).collect()
    }

    #[test]
    fn paths_leave_out_those_of_parts_inside() {
        let s = steps("rS|rP|r|r.r|.r");
        assert_eq!(check(&s), Ok(()));
        assert_eq!(paths(&s, 1), [2..11, 11..12]);
        assert_eq!(paths(&s, 4), [5..7, 7..9]);
        assert_eq!((last_of(&s, 0), last_of(&s, 1), last_of(&s, 4)), (0, 12, 9));
    }

    #[test]
    fn a_step_after_an_inner_part_is_on_the_outer_path() {
        let mut s = steps("rS|rP|r|r.r|.r");
        (s[2].name, s[5].name) = ("outer".into(), "inner".into());
        assert_eq!((within(&s, 0), within(&s, 3), within(&s, 6)), (None, Some("outer"), Some("inner")));
        assert_eq!((within(&s, 10), within(&s, 13)), (Some("outer"), None));
    }

    #[test]
    fn a_broken_order_is_refused_before_it_runs() {
        for bad in ["S|r", "|r", "r.", "S|r.", "Sr|r|r.", "P|P|r|r.|r.", "P|w|r.", "P|r|r|r|r|r|r."] {
            assert!(check(&steps(bad)).is_err(), "{bad}");
        }
        let mut s = steps("S|r|r.");
        s[1].prompt.clear();
        assert!(check(&s).unwrap_err().contains("when"), "or the first path would never be taken knowingly");
        s[1].shows = Some("Sold out".into());
        assert!(check(&s).is_ok() && needs_no_model(&s, 0));
        s[1].shows = Some(" ".into());
        assert!(check(&s).is_err(), "every page shows nothing");
    }
}
