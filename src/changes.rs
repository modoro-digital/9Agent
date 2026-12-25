//! What is new in a report of plain tables since the last one, for flows that only speak up when something changed.
//!
//! Left out on purpose: which row became which. A new price shows as the new row and the old one, since nothing says
//! which field names a thing.

use std::path::{Path, PathBuf};

/// Everything the last run read, because its report may hold only what had changed by then.
const DIR: &str = "seen";

/// Where that is, for the flow in this file.
pub fn file(flow: &Path) -> PathBuf {
    Path::new(DIR).join(flow.with_extension("md").file_name().unwrap_or_default())
}

pub fn keep(file: &Path, tables: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(DIR)?;
    // Moved into place whole: half a file would make everything look new.
    let new = file.with_extension("new");
    std::fs::write(&new, tables)?;
    std::fs::rename(new, file)
}

/// One "## Name" part of a report.
struct Part<'a> {
    text: &'a str,
    name: &'a str,
    /// Which of several parts with this name.
    nth: usize,
    /// Up to and with the line under the names of the columns. `None` for a step that did not work.
    head: Option<&'a str>,
    rows: Vec<&'a str>,
    /// The address it was read from.
    source: &'a str,
}

impl Part<'_> {
    fn same(&self, other: &Part) -> bool {
        (self.name, self.nth) == (other.name, other.nth)
    }
}

fn parts(text: &str) -> Vec<Part<'_>> {
    let mut starts: Vec<_> = text.match_indices("## ").map(|(at, _)| at).collect();
    starts.retain(|at| *at == 0 || text[..*at].ends_with('\n'));
    let ends = starts.iter().copied().skip(1).chain([text.len()]);
    let part = |(from, to): (usize, usize)| {
        let text = text[from..to].trim_end();
        let rule = text.find("\n| ---").map(|at| at + 1);
        let head = rule.map(|at| &text[..text[at..].find('\n').map_or(text.len(), |n| at + n)]);
        let rows = head.map(|h| text[h.len()..].lines().filter(|l| l.starts_with("| ")).collect()).unwrap_or_default();
        let source = text.lines().rfind(|l| l.starts_with("Source: ")).unwrap_or_default();
        Part { text, name: text.lines().next().unwrap_or_default(), nth: 0, head, rows, source }
    };
    let mut all: Vec<_> = starts.iter().copied().zip(ends).map(part).collect();
    for ix in 0..all.len() {
        all[ix].nth = all[..ix].iter().filter(|p| p.name == all[ix].name).count();
    }
    all
}

/// The new rows and those gone, or `None` if there are none. A step that did not work is always worth a word.
pub fn since(before: &str, now: &str) -> Option<String> {
    let old = parts(before);
    let mut out = vec![];
    for part in parts(now) {
        let was = old.iter().find(|o| o.same(&part));
        let (Some(head), Some(was)) = (part.head, was.filter(|o| columns(o.head) == columns(part.head))) else {
            out.push(part.text.to_owned());
            continue;
        };
        let (new, gone) = (missing(&part.rows, &was.rows), missing(&was.rows, &part.rows));
        if !new.is_empty() {
            out.push(format!("{head}\n{}\n\n{}", new.join("\n"), part.source));
        }
        if !gone.is_empty() {
            let columns = columns(Some(head)).join("\n");
            out.push(format!("{}, gone or changed\n\n{columns}\n{}", part.name, gone.join("\n")));
        }
    }
    (!out.is_empty()).then(|| out.join("\n\n"))
}

/// What to compare with next time. A part that was not read today, or did not work, stays as it was.
pub fn merged(before: &str, now: &str) -> String {
    let (old, new) = (parts(before), parts(now));
    let read = |old: &Part| new.iter().any(|p| p.same(old) && p.head.is_some());
    let kept = old.iter().filter(|p| !read(p));
    let all = new.iter().filter(|p| p.head.is_some()).chain(kept);
    all.map(|p| p.text).collect::<Vec<_>>().join("\n\n")
}

/// The names of the columns and the line below them.
fn columns(head: Option<&str>) -> Vec<&str> {
    head.map(|h| h.lines().filter(|l| l.starts_with("| ")).collect()).unwrap_or_default()
}

/// The rows of `a` that `b` does not have, counting equal ones.
fn missing<'a>(a: &[&'a str], b: &[&str]) -> Vec<&'a str> {
    let mut left = b.to_vec();
    let has = |row: &&&str| match left.iter().position(|l| l == *row) {
        Some(at) => {
            left.swap_remove(at);
            false
        }
        None => true,
    };
    a.iter().filter(has).copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEA: &str = "## Teas\n\n| name | price |\n| --- | --- |\n| Green | 5 |\n| Black | 4 |\n\nSource: x";

    #[test]
    fn the_same_rows_in_another_order_are_no_change() {
        let now = TEA.replace("| Green | 5 |\n| Black | 4 |", "| Black | 4 |\n| Green | 5 |");
        assert_eq!(since(TEA, &now), None);
    }

    #[test]
    fn a_new_price_shows_the_new_row_and_the_old_one_but_not_the_rest() {
        let said = since(TEA, &TEA.replace("| Green | 5 |", "| Green | 6 |")).unwrap();
        assert!(said.contains("| Green | 6 |") && said.contains("gone or changed") && said.contains("| Green | 5 |"));
        assert!(!said.contains("Black"), "{said}");
    }

    #[test]
    fn two_steps_with_one_name_are_not_mixed_up() {
        let both = format!("{TEA}\n\n{}", TEA.replace("Green", "Oolong"));
        assert_eq!(since(&both, &both), None);
    }

    #[test]
    fn one_of_two_equal_rows_lost_is_a_change() {
        let twice = TEA.replace("| Black | 4 |", "| Black | 4 |\n| Black | 4 |");
        assert!(since(&twice, TEA).unwrap().contains("gone or changed"));
    }

    #[test]
    fn a_failed_step_is_told_and_does_not_make_everything_new_the_day_after() {
        let failed = "## Teas\n\nThis step did not work: gone";
        assert!(since(TEA, failed).unwrap().contains("did not work"));
        assert_eq!(since(&merged(TEA, failed), TEA), None);
    }

    #[test]
    fn a_path_not_taken_today_is_still_known_tomorrow() {
        let milk = TEA.replace("Teas", "Milk");
        let kept = merged(&format!("{TEA}\n\n{milk}"), &milk);
        assert_eq!(since(&kept, TEA), None);
    }
}
