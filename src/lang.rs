//! The language of the window. The English words are in the program, and are the keys in the file of each other language,
//! `lang/*.toml`. What a file lacks stays English.
//!
//! To add a language: copy `lang/vi.toml`, translate what is at the right, and add a line to `ALL`. `cargo test` says what
//! is missing, no longer used, or has lost a `{}`.
//!
//! Left out on purpose: files, logs and what agents get, which stay English, so that a flow and its history can be read
//! everywhere. `said` translates them where a person sees them.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Code, own name, file. English first.
pub const ALL: [(&str, &str, &str); 2] = [("en", "English", ""), ("vi", "Tiếng Việt", include_str!("../lang/vi.toml"))];

static NOW: AtomicUsize = AtomicUsize::new(0);

type Words = HashMap<String, String>;

/// Words for the person. `tr!("Stop")`, or with something in it: `tr!("Flows of {}", name)`. A translation may put them in
/// another order with `{0}` and `{1}`.
macro_rules! tr {
    ($text:literal) => {
        $crate::lang::t($text)
    };
    ($text:literal, $($part:expr),+ $(,)?) => {
        $crate::lang::fill($crate::lang::t($text), &[$(&$part as &dyn std::fmt::Display),+])
    };
}
pub(crate) use tr;

fn words() -> &'static Words {
    static EACH: [OnceLock<Words>; ALL.len()] = [const { OnceLock::new() }; ALL.len()];
    let ix = NOW.load(Ordering::Relaxed);
    EACH[ix].get_or_init(|| toml::from_str(ALL[ix].2).expect("checked by a test"))
}

/// As in the settings. English for a language 9Flow does not have.
pub fn choose(code: Option<&str>) {
    let own = match code {
        Some("computer") => of_the_computer().unwrap_or_default(),
        code => code.unwrap_or("en").to_owned(),
    };
    // "vi-VN" and "vi_VN.UTF-8" are Vietnamese too.
    let own = own.split(['-', '_', '.']).next().unwrap_or_default();
    NOW.store(ALL.iter().position(|(code, ..)| *code == own).unwrap_or(0), Ordering::Relaxed);
}

fn of_the_computer() -> Option<String> {
    #[cfg(target_os = "macos")]
    return objc2_foundation::NSLocale::preferredLanguages().firstObject().map(|l| l.to_string());
    #[cfg(not(target_os = "macos"))]
    std::env::var("LANG").ok()
}

pub fn t(text: &'static str) -> &'static str {
    words().get(text).map_or(text, String::as_str)
}

pub fn fill(text: &str, parts: &[&dyn Display]) -> String {
    let mut out = String::new();
    let (mut rest, mut next) = (text, 0);
    while let Some((before, after)) = rest.split_once('{') {
        let (number, after) = after.split_once('}').unwrap_or((after, ""));
        let part = parts.get(number.parse().unwrap_or(next));
        out += before;
        out += &part.map(ToString::to_string).unwrap_or_default();
        (rest, next) = (after, next + 1);
    }
    out + rest
}

/// Translates what 9Flow wrote down in English before, if it knows the sentence. Anything else stays as it is.
pub fn said(text: &str) -> String {
    let words = words();
    // Longer ones are reports and answers, and looking for them on every frame would cost too much.
    if words.is_empty() || text.len() > 600 {
        return text.to_owned();
    }
    if let Some(known) = words.get(text) {
        return known.clone();
    }
    let fits = words.iter().filter_map(|(key, own)| Some((key, own, parts(key, text)?)));
    // The one that says most by itself, since "{}: {}" would fit nearly everything.
    match fits.max_by_key(|(key, ..)| (key.len(), *key)) {
        Some((key, own, parts)) => {
            let last = parts.len() - 1;
            // At the end there may be a reason, which is 9Flow's own too. Not elsewhere: the words of a button on a
            // website must stay as they are.
            let part = |(ix, p): (usize, &str)| if ix == last && key.ends_with(" {}") { said(p) } else { p.to_owned() };
            let parts: Vec<_> = parts.into_iter().enumerate().map(part).collect();
            fill(own, &parts.iter().map(|p| p as &dyn Display).collect::<Vec<_>>())
        }
        None => text.to_owned(),
    }
}

/// What stands in `text` at each `{}` of `key`. `None` if the rest is not the same.
fn parts<'a>(key: &str, text: &'a str) -> Option<Vec<&'a str>> {
    /// With fewer letters of its own, a sentence could be anybody's.
    const OWN: usize = 4;
    let mut fixed = key.split("{}");
    let first = fixed.next()?;
    if first.len() == key.len() || key.chars().filter(|c| c.is_alphabetic()).count() < OWN {
        return None;
    }
    let mut rest = text.strip_prefix(first)?;
    let mut found = vec![];
    let mut fixed = fixed.peekable();
    while let Some(word) = fixed.next() {
        let end = match (fixed.peek(), word) {
            (None, "") => rest.len(),
            (None, _) => rest.len().checked_sub(word.len()).filter(|at| rest.get(*at..) == Some(word))?,
            _ => rest.find(word)?,
        };
        found.push(&rest[..end]);
        rest = &rest[end + word.len()..];
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Every text in the program, and with how many parts after it where it stands in `tr!`.
    fn texts() -> BTreeMap<String, Option<usize>> {
        let mut all = BTreeMap::new();
        for file in std::fs::read_dir("src").unwrap() {
            let source = std::fs::read_to_string(file.unwrap().path()).unwrap_or_default();
            let source = source.split("#[cfg(test)]\nmod tests").next().unwrap();
            let mut at = 0;
            while let Some(from) = source[at..].find('"').map(|i| at + i) {
                let Some(length) = end(&source[from + 1..]) else { break };
                let to = from + 1 + length;
                // Not the character '"'.
                if source[..from].ends_with('\'') || source[..from].ends_with("'\\") {
                    at = from + 1;
                    continue;
                }
                let text = plain(&source[from + 1..to]);
                let before = source[..from].trim_end();
                if before.ends_with("tr!(") && !before.ends_with("_str!(") {
                    let parts = commas(&source[to + 1..]);
                    all.insert(text, Some(parts));
                } else {
                    all.entry(text).or_insert(None);
                }
                at = to + 1;
            }
        }
        all
    }

    /// Of a text in quotation marks, without the first one.
    fn end(source: &str) -> Option<usize> {
        let mut escaped = false;
        source.char_indices().find_map(|(ix, c)| match c {
            _ if std::mem::take(&mut escaped) => None,
            '\\' => {
                escaped = true;
                None
            }
            '"' => Some(ix),
            _ => None,
        })
    }

    /// As the program has it. `{name}` counts as `{}`.
    fn plain(literal: &str) -> String {
        let mut out = String::new();
        let mut chars = literal.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('\n') => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                    other => out.extend(other),
                },
                c => out.push(c),
            }
        }
        out
    }

    fn unnamed(text: &str) -> String {
        let mut pieces = text.split('{');
        let first = pieces.next().unwrap_or_default().to_owned();
        pieces.fold(first, |out, piece| match piece.split_once('}') {
            Some((name, rest)) if name.chars().all(|c| c.is_alphanumeric() || c == '_') => out + "{}" + rest,
            _ => out + "{" + piece,
        })
    }

    /// How many parts follow until the bracket of `tr!` closes.
    fn commas(source: &str) -> usize {
        let (mut depth, mut parts, mut something, mut quoted) = (0, 0, false, false);
        for c in source.chars() {
            match c {
                '"' => quoted = !quoted,
                _ if quoted => {}
                '(' | '[' | '{' => depth += 1,
                ')' if depth == 0 => break,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => something = false,
                c if !c.is_whitespace() && !something => (parts, something) = (parts + 1, true),
                _ => {}
            }
        }
        // What stands before the first comma is nothing.
        parts
    }

    #[test]
    fn every_language_has_every_text_and_nothing_else() {
        let texts = texts();
        let known: std::collections::HashSet<_> = texts.keys().map(|t| unnamed(t)).collect();
        let mut wrong = vec![];
        for (text, parts) in &texts {
            let holes = text.matches("{}").count();
            if parts.is_some_and(|p| p != holes) {
                wrong.push(format!("not {holes} parts: {text:?}"));
            }
        }
        for (code, _, file) in &ALL[1..] {
            let words: Words = toml::from_str(file).unwrap();
            let missing = texts.iter().filter(|(t, parts)| parts.is_some() && !words.contains_key(*t));
            wrong.extend(missing.map(|(t, _)| format!("{code} lacks {t:?}")));
            for (text, own) in &words {
                if !known.contains(text) && !texts.contains_key(text) {
                    wrong.push(format!("{code} has {text:?}, which 9Flow never says"));
                }
                let holes = |t: &str| unnamed(t).matches("{}").count();
                if holes(text) != holes(own) {
                    wrong.push(format!("{code} does not have the parts of {text:?}"));
                }
            }
        }
        wrong.sort();
        assert!(wrong.is_empty(), "{} things:\n{}", wrong.len(), wrong.join("\n"));
    }

    #[test]
    fn parts_can_stand_in_another_order() {
        assert_eq!(fill("{} of {}", &[&1, &"x"]), "1 of x");
        assert_eq!(fill("{1}: {0}", &[&1, &"x"]), "x: 1");
    }

    #[test]
    fn a_sentence_is_known_again_by_the_words_around_its_parts() {
        assert_eq!(parts("Not saved: {}", "Not saved: disk full"), Some(vec!["disk full"]));
        assert_eq!(parts("Click \"{}\" on {}?", "Click \"Buy\" on a.test?"), Some(vec!["Buy", "a.test"]));
        assert_eq!(parts("Not saved: {}", "Saved"), None);
        assert_eq!(parts("{}: {}", "a: b"), None, "too little to know it by");
    }
}
