//! What a run did, step by step with pictures, for flows that test a website or have to show that they worked.
//!
//! Kept apart from the report and never sent anywhere: a picture shows whatever the page showed, names and balances too.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const DIR: &str = "proofs";

pub struct Row {
    /// Its place in the flow. Tabs that work at the same time finish in any order.
    pub ix: usize,
    pub name: String,
    pub problem: Option<String>,
    pub time: Duration,
    /// The name of its picture in the same folder.
    pub picture: Option<String>,
}

pub struct Proof {
    flow: String,
    began: String,
    dir: PathBuf,
    rows: Mutex<Vec<Row>>,
}

impl Proof {
    pub fn new(flow: &str) -> Result<Self, String> {
        let began = chrono::Local::now();
        crate::profile::private_dir(Path::new(DIR))?;
        let dir = Path::new(DIR).join(format!("{}-{}", crate::flow::slug(flow), began.format("%Y%m%d-%H%M%S-%3f")));
        std::fs::create_dir_all(&dir).map_err(|e| format!("Could not make a folder for the pictures: {e}"))?;
        let began = began.format("%-d %B %Y, %H:%M").to_string();
        Ok(Self { flow: flow.to_owned(), began, dir, rows: Default::default() })
    }

    pub fn picture(&self, ix: usize) -> PathBuf {
        self.dir.join(format!("step-{ix}.png"))
    }

    pub fn add(&self, row: Row) {
        self.rows.lock().expect("no thread panics with it").push(row);
    }

    /// Writes the page that shows all of it.
    pub fn write(&self, end: &Result<(), String>) -> Result<PathBuf, String> {
        let mut rows = self.rows.lock().expect("no thread panics with it");
        rows.sort_by_key(|r| r.ix);
        let path = self.dir.join("steps.html");
        std::fs::write(&path, page(&self.flow, &self.began, &rows, end))
            .map_err(|e| format!("Could not save the pictures of the steps: {e}"))?;
        Ok(path)
    }
}

/// Deletes the pictures of runs that ended before `day`.
pub fn forget(home: &Path, day: std::time::SystemTime) -> Result<(), String> {
    let wrong = |e: std::io::Error| format!("Could not delete old pictures: {e}");
    let all = match std::fs::read_dir(home.join(DIR)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        all => all.map_err(wrong)?,
    };
    for entry in all {
        let entry = entry.map_err(wrong)?;
        // Of the entry itself: what a link leads to is not 9Flow's.
        let about = entry.metadata().map_err(wrong)?;
        if about.is_dir() && about.modified().map_err(wrong)? < day {
            std::fs::remove_dir_all(entry.path()).map_err(wrong)?;
        }
    }
    Ok(())
}

fn page(flow: &str, began: &str, rows: &[Row], end: &Result<(), String>) -> String {
    let (flow, bad) = (safe(flow), rows.iter().filter(|r| r.problem.is_some()).count());
    let end = match end {
        Err(why) => format!("<p class=bad>Stopped. {}</p>", safe(why)),
        Ok(()) if bad > 0 => format!("<p class=bad>Finished, but {bad} of {} steps did not work.</p>", rows.len()),
        Ok(()) => format!("<p class=good>All {} steps worked.</p>", rows.len()),
    };
    let mut out = format!(
        "<!doctype html><meta charset=utf-8><title>{flow}</title><style>\
         body{{font:16px system-ui;max-width:960px;margin:40px auto;padding:0 20px;color:#1b1933}}\
         section{{border-top:1px solid #d9d6ee;padding:20px 0}}h2{{font-size:18px;margin:0}}\
         img{{max-width:100%;border:1px solid #d9d6ee;border-radius:8px}}\
         .good{{color:#1a7f4b}}.bad{{color:#b3261e}}</style><h1>{flow}</h1><p>{began}</p>{end}\n"
    );
    for row in rows {
        let result = match &row.problem {
            None => format!("<p class=good>Worked, {:.1} s</p>", row.time.as_secs_f32()),
            Some(why) => format!("<p class=bad>Did not work, {:.1} s. {}</p>", row.time.as_secs_f32(), safe(why)),
        };
        let picture = match &row.picture {
            Some(file) => format!("<a href=\"{file}\"><img src=\"{file}\" alt=\"The page after this step\"></a>"),
            None => "<p>There is no picture of this step.</p>".into(),
        };
        out += &format!("<section><h2>{}</h2>{result}{picture}</section>\n", safe(&row.name));
    }
    out
}

/// A flow from somebody else names its own steps, and a problem may repeat a page's words.
fn safe(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, problem: Option<&str>) -> Row {
        let time = Duration::from_secs(1);
        Row { ix: 0, name: name.into(), problem: problem.map(Into::into), time, picture: None }
    }

    #[test]
    fn a_step_that_was_passed_over_is_not_called_a_success() {
        let all = page("Shop", "", &[row("Open", None), row("Buy", Some("gone"))], &Ok(()));
        assert!(all.contains("1 of 2 steps did not work") && !all.contains("All 2"));
        assert!(page("Shop", "", &[row("Open", None)], &Ok(())).contains("All 1 steps worked"));
    }

    #[test]
    fn names_of_steps_cannot_bring_scripts() {
        let all = page("<script>1</script>", "", &[row("<img src=x>", Some("<b>"))], &Err("<i>".into()));
        assert!(!all.contains("<script>") && !all.contains("<img") && !all.contains("<b>") && !all.contains("<i>"));
    }
}
