//! `run_agents`: the model hands parts of its work to sub-agents. This module only reads
//! what it asks for; the sub-agents are threads, run by `crate::agents`.

use djinio_i18n::tr;
use djinio_inference::{ToolCall, ToolSpec};
use serde_json::Value;

use super::{Toolsets, invalid_arguments, parse};

pub const RUN_AGENTS: &str = "run_agents";
/// Sub-agents in one call: more would spend the machine's time without helping.
pub const MAX_AGENTS: usize = 4;
const MAX_TITLE_CHARS: usize = 60;

pub fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: RUN_AGENTS.into(),
        description: format!(
            "Hand independent parts of the work to sub-agents, {MAX_AGENTS} at most. Each one works on its own with \
             the same tools, knows nothing of this conversation, and sends back a report. Returns all the reports."
        ),
        parameters: serde_json::json!({
            "type": "object",
            "properties": {
                "agents": {
                    "type": "array",
                    "description": "One entry per sub-agent.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string", "description": "A few words the user sees, e.g. Read the auth module." },
                            "task": { "type": "string", "description": "All it needs to know: the goal, the files, what to report." }
                        },
                        "required": ["title", "task"]
                    }
                }
            },
            "required": ["agents"]
        }),
    }]
}

pub fn handles(sets: Toolsets, call: &ToolCall) -> bool {
    sets.agents && call.name == RUN_AGENTS
}

/// What one sub-agent has to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    /// Absent when the model gave none: the task names it.
    pub title: Option<String>,
    pub task: String,
}

/// The sub-agents a call asks for, read as leniently as it can be: small models often write
/// a list as text, or a single task without the list.
pub fn tasks(call: &ToolCall) -> Result<Vec<Task>, String> {
    let mut asked: Value = parse(&call.arguments)?;
    if let Some(inner) = ["agents", "tasks", "sub_agents", "subagents"].iter().find_map(|name| asked.get(*name)) {
        asked = inner.clone();
    }
    if let Value::String(text) = &asked
        && let Ok(inner @ (Value::Array(_) | Value::Object(_))) = serde_json::from_str(text)
    {
        asked = inner;
    }
    let entries = match asked {
        Value::Array(entries) => entries,
        one => vec![one],
    };
    let tasks: Option<Vec<Task>> = entries.iter().map(task).collect();
    let tasks = tasks.filter(|tasks| !tasks.is_empty()).ok_or_else(|| invalid_arguments(&call.arguments))?;
    if tasks.len() > MAX_AGENTS {
        return Err(tr!(
            "{MAX_AGENTS} sub-agents at most in one call.",
            "{MAX_AGENTS} sous-agents au plus par appel.",
            "{MAX_AGENTS} subagentes como máximo por llamada.",
        ));
    }
    Ok(tasks)
}

fn task(entry: &Value) -> Option<Task> {
    let text = |names: &[&str]| {
        names.iter().find_map(|name| entry.get(*name)?.as_str()).map(str::trim).filter(|text| !text.is_empty())
    };
    let task = match entry {
        Value::String(task) => task.trim(),
        _ => text(&["task", "prompt", "instructions", "description"])?,
    };
    let title = text(&["title", "name"]).map(|title| {
        let line = title.lines().next().unwrap_or_default();
        match line.char_indices().nth(MAX_TITLE_CHARS) {
            Some((end, _)) => format!("{}…", line[..end].trim_end()),
            None => line.to_owned(),
        }
    });
    (!task.is_empty()).then(|| Task { title, task: task.to_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(arguments: &str) -> Result<Vec<Task>, String> {
        tasks(&ToolCall { id: "c".into(), name: RUN_AGENTS.into(), arguments: arguments.into() })
    }

    fn one(title: Option<&str>, task: &str) -> Task {
        Task { title: title.map(str::to_owned), task: task.into() }
    }

    #[test]
    fn tasks_are_read_however_the_model_writes_them() {
        let expected = vec![one(Some("Auth"), "Read auth.rs"), one(None, "Read db.rs")];
        for arguments in [
            r#"{"agents":[{"title":"Auth","task":"Read auth.rs"},{"task":" Read db.rs "}]}"#,
            r#"{"tasks":[{"name":"Auth","prompt":"Read auth.rs"},"Read db.rs"]}"#,
            r#"[{"title":"Auth","task":"Read auth.rs"},{"title":" ","task":"Read db.rs"}]"#,
            r#"{"agents":"[{\"title\":\"Auth\",\"task\":\"Read auth.rs\"},{\"task\":\"Read db.rs\"}]"}"#,
        ] {
            assert_eq!(read(arguments).unwrap(), expected, "{arguments}");
        }
        assert_eq!(read(r#"{"title":"Auth","task":"Read auth.rs"}"#).unwrap(), expected[..1]);
        assert_eq!(read(r#"{"agents":"Read db.rs"}"#).unwrap(), expected[1..]);
    }

    #[test]
    fn calls_without_a_task_or_with_too_many_are_refused() {
        for arguments in ["{}", r#"{"agents":[]}"#, r#"{"agents":[{"title":"x"}]}"#, r#"{"agents":["a",3]}"#, "nope"] {
            assert!(read(arguments).is_err(), "{arguments}");
        }
        assert!(read(r#"{"agents":["a","b","c","d"]}"#).is_ok());
        assert!(read(r#"{"agents":["a","b","c","d","e"]}"#).unwrap_err().contains('4'));
    }

    #[test]
    fn long_titles_are_cut() {
        let title = "é".repeat(200);
        let tasks = read(&format!(r#"{{"agents":[{{"title":"{title}","task":"x"}}]}}"#)).unwrap();
        assert_eq!(tasks[0].title.as_ref().unwrap().chars().count(), MAX_TITLE_CHARS + 1);
    }
}
