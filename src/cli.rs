//! `9flow TOOL ...`: the same tools as over MCP, for agents and scripts that use a terminal. Every answer is one line of
//! JSON, `{"ok": true, "result": ...}` or `{"ok": false, "error": "..."}`.

use serde_json::{Map, Value};

use crate::door::{self, Hello, Wants};
use crate::mcp;

const FAILED: i32 = 1;
const WRONG_USE: i32 = 2;
const NOT_REACHED: i32 = 3;

pub fn is_command(word: &str) -> bool {
    word == "help" || mcp::tools().iter().any(|t| t.name == word)
}

/// Returns the exit code.
pub fn run(tool: &str, words: &[String], mut hello: Hello) -> i32 {
    if tool == "help" {
        println!("{}", help(words.first().map(String::as_str)));
        return 0;
    }
    if words.iter().any(|w| w == "--help") {
        println!("{}", help(Some(tool)));
        return 0;
    }
    let args = match parse(tool, words) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("{e}\n\n{}", help(Some(tool)));
            return WRONG_USE;
        }
    };
    if hello.who.is_empty() {
        hello.who = "An agent in a terminal".into();
    }
    hello.wants = Wants::Call { tool: tool.into(), args };
    match door::call(&hello) {
        Ok(answer) => {
            println!("{answer}");
            if answer["ok"] == true { 0 } else { FAILED }
        }
        Err(e) => {
            println!("{}", serde_json::json!({"ok": false, "error": e}));
            NOT_REACHED
        }
    }
}

/// `--name value`, or the needed inputs in their order without names. `-` as a value reads it from stdin.
fn parse(tool: &str, words: &[String]) -> Result<Map<String, Value>, String> {
    let tool = mcp::tools().into_iter().find(|t| t.name == tool).ok_or("there is no such command")?;
    let known = &tool.input_schema["properties"];
    let mut open: Vec<String> = needed(&tool.input_schema);
    let mut args = Map::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let (name, text) = match word.strip_prefix("--") {
            Some(name) => {
                let name = name.replace('-', "_");
                let kind = known.get(&name).ok_or(format!("{} has no input \"{name}\"", tool.name))?;
                // A switch needs no value.
                let text = if kind["type"] == "boolean" {
                    "true"
                } else {
                    words.next().ok_or(format!("--{name} needs a value"))?
                };
                (name, text.to_owned())
            }
            None => (open.first().ok_or(format!("\"{word}\" is one input too many"))?.clone(), word.clone()),
        };
        open.retain(|n| *n != name);
        let text =
            if text == "-" { std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())? } else { text };
        let value = match known[&name]["type"].as_str() {
            Some("string") | None => text.into(),
            _ => serde_json::from_str(&text).map_err(|e| format!("--{name}: {e}"))?,
        };
        args.insert(name, value);
    }
    if open.is_empty() { Ok(args) } else { Err(format!("missing: {}", open.join(", "))) }
}

fn needed(schema: &Map<String, Value>) -> Vec<String> {
    let names = schema.get("required").and_then(Value::as_array).into_iter().flatten();
    names.filter_map(|n| n.as_str().map(str::to_owned)).collect()
}

fn help(tool: Option<&str>) -> String {
    let usage = |t: &rmcp::model::Tool| {
        let needed = needed(&t.input_schema);
        let props = t.input_schema["properties"].as_object().cloned().unwrap_or_default();
        let options = props.iter().filter(|(n, _)| !needed.contains(n)).map(|(n, p)| {
            if p["type"] == "boolean" { format!(" [--{n}]") } else { format!(" [--{n} {}]", n.to_uppercase()) }
        });
        let fixed = needed.iter().map(|n| format!(" {}", n.to_uppercase()));
        format!("9flow {}{}{}", t.name, fixed.collect::<String>(), options.collect::<String>())
    };
    let tools = mcp::tools();
    if let Some(t) = tools.iter().find(|t| Some(&*t.name) == tool) {
        let mut out = format!("{}\n\n{}\n", usage(t), t.description.as_deref().unwrap_or_default());
        for (name, p) in t.input_schema["properties"].as_object().into_iter().flatten() {
            let kind = p["enum"].as_array().map_or_else(
                || p["type"].as_str().unwrap_or_default().to_owned(),
                |all| all.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" | "),
            );
            out += &format!("\n  {name} ({kind})  {}", p["description"].as_str().unwrap_or_default());
        }
        return out;
    }
    let list: Vec<_> = tools.iter().map(|t| format!("  {}", usage(t))).collect();
    format!(
        "9Flow, a browser that repeats what it was taught. These commands work the 9Flow of the person at this computer.\n\n\
         {}\n\n  9flow help COMMAND   explains one command\n  9flow mcp            the same as an MCP server\n\n\
         For every command: [--home FOLDER] [--who NAME] [--allow http://localhost:3000] [--site example.com] [--read-only]\n\
         Answers are JSON: {{\"ok\": true, \"result\": ...}} or {{\"ok\": false, \"error\": \"...\"}}.\n\
         Exit codes: 0 worked, 1 did not work, 2 wrong use, 3 9Flow could not be reached.\n\n{}",
        list.join("\n"),
        mcp::ABOUT
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn words_become_the_inputs_of_a_tool() {
        assert_eq!(parse("click", &words("3 12")).unwrap(), *json!({"tab": 3, "id": 12}).as_object().unwrap());
        let typed = parse("type_text", &words("3 --submit 12 mugs")).unwrap();
        assert_eq!(typed, *json!({"tab": 3, "id": 12, "text": "mugs", "submit": true}).as_object().unwrap());
        for wrong in ["3", "3 x", "3 12 4", "3 12 --force yes"] {
            assert!(parse("click", &words(wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn help_names_every_tool() {
        let all = help(None);
        assert!(mcp::tools().iter().all(|t| all.contains(&format!("9flow {}", t.name))));
        assert!(help(Some("begin_step")).contains("lowest"));
    }
}
