//! `read_output` and `stop_command`: the model follows the commands it left in the background.
//! This module only reads what it asks for; `crate::background` holds the commands.

use std::time::Duration;

use djinio_inference::{ToolCall, ToolSpec};
use serde_json::Value;

use super::{Toolsets, parse};

pub const READ_OUTPUT: &str = "read_output";
pub const STOP_COMMAND: &str = "stop_command";

/// The longest one call may wait.
const MAX_WAIT: f64 = 600.0;

pub fn specs() -> Vec<ToolSpec> {
    let number = serde_json::json!({ "type": "integer", "description": "The number of the command, e.g. 1." });
    vec![
        ToolSpec {
            name: READ_OUTPUT.into(),
            description: "Read what a command in the background printed since you last read it, and whether it still runs."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "number": number,
                    "wait_seconds": { "type": "integer", "description": "Wait for its end, this long at most (600). Only when you can't go on without it." }
                },
                "required": ["number"]
            }),
        },
        ToolSpec {
            name: STOP_COMMAND.into(),
            description: "End a command in the background, with every program it started.".into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": { "number": number },
                "required": ["number"]
            }),
        },
    ]
}

pub fn is_one(name: &str) -> bool {
    name == READ_OUTPUT || name == STOP_COMMAND
}

pub fn handles(sets: Toolsets, call: &ToolCall) -> bool {
    sets.commands && is_one(&call.name)
}

/// The command the model means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Which {
    Number(u32),
    /// The command line itself.
    Text(String),
    Unsaid,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub which: Which,
    pub wait: Option<Duration>,
}

impl Request {
    pub fn of(call: &ToolCall) -> Result<Self, String> {
        let args: Value = if call.arguments.trim().is_empty() { Value::Null } else { parse(&call.arguments)? };
        let value = |names: &[&str]| names.iter().find_map(|name| args.get(*name)).filter(|value| !value.is_null());
        let which = match value(&["number", "command", "id", "command_number", "command_id", "job"]) {
            None => Which::Unsaid,
            Some(value) => {
                let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
                let text = text.trim();
                // "2", "#2", "command 2".
                let digits = text.trim_start_matches(|c: char| !c.is_ascii_digit());
                match digits.parse() {
                    Ok(number) if text.len() - digits.len() <= "command ".len() => Which::Number(number),
                    _ => Which::Text(text.to_owned()),
                }
            }
        };
        let wait = value(&["wait_seconds", "wait", "timeout_seconds", "timeout"])
            .and_then(|value| value.as_f64().or_else(|| value.as_str()?.trim().parse().ok()))
            .filter(|seconds| *seconds >= 1.0)
            // Many tools count in milliseconds.
            .map(|seconds| if seconds >= 10_000.0 { seconds / 1_000.0 } else { seconds })
            .map(|seconds| Duration::from_secs_f64(seconds.min(MAX_WAIT)));
        Ok(Self { which, wait })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_models_write() {
        let request = |arguments: &str| {
            Request::of(&ToolCall { id: "c".into(), name: READ_OUTPUT.into(), arguments: arguments.into() }).unwrap()
        };
        for (arguments, which, wait) in [
            (r#"{"number":2}"#, Which::Number(2), None),
            (r##"{"number":"#2","wait_seconds":30}"##, Which::Number(2), Some(30)),
            (r#"{"id":"command 12","timeout":60000}"#, Which::Number(12), Some(60)),
            (r#"{"command":"npm run dev","wait":"5000"}"#, Which::Text("npm run dev".into()), Some(600)),
            (r#"{"command":"python -m http.server 8000"}"#, Which::Text("python -m http.server 8000".into()), None),
            (r#"{"number":null,"wait_seconds":0}"#, Which::Unsaid, None),
            ("", Which::Unsaid, None),
        ] {
            assert_eq!(request(arguments), Request { which, wait: wait.map(Duration::from_secs) }, "{arguments}");
        }
    }
}
