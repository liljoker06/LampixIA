//! Tool calling, OpenAI style ("function calling"): the tools offered to the
//! model, the calls it makes, and how a streamed call is put back together.
//!
//! The crate knows nothing about the tools themselves: the caller describes
//! them with [`ToolSpec`], runs the [`ToolCall`]s the model makes and sends the
//! results back as `tool` messages.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// A call the model asked for.
///
/// On the wire (in the messages sent back to the server) it takes the OpenAI
/// shape `{"id", "type": "function", "function": {"name", "arguments"}}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    /// Identifier of the call, echoed by the `tool` message that answers it.
    pub id: String,
    pub name: String,
    /// The arguments as the JSON text the model wrote. Nothing guarantees it
    /// is valid JSON: the caller checks it.
    pub arguments: String,
}

impl Serialize for ToolCall {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Function<'a> {
            name: &'a str,
            arguments: &'a str,
        }
        #[derive(Serialize)]
        struct Wire<'a> {
            id: &'a str,
            #[serde(rename = "type")]
            kind: &'static str,
            function: Function<'a>,
        }
        Wire {
            id: &self.id,
            kind: "function",
            function: Function { name: &self.name, arguments: &self.arguments },
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ToolCall {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Function {
            name: String,
            #[serde(default)]
            arguments: Value,
        }
        #[derive(Deserialize)]
        struct Wire {
            #[serde(default)]
            id: String,
            function: Function,
        }
        let wire = Wire::deserialize(deserializer)?;
        Ok(Self { id: wire.id, name: wire.function.name, arguments: arguments_text(wire.function.arguments) })
    }
}

/// A tool offered to the model: its name, what it does, and a JSON Schema of
/// its arguments. Sent as `{"type": "function", "function": {"name",
/// "description", "parameters"}}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments, usually `{"type": "object", "properties": …}`.
    pub parameters: Value,
}

impl ToolSpec {
    pub fn new(name: impl Into<String>, description: impl Into<String>, parameters: Value) -> Self {
        Self { name: name.into(), description: description.into(), parameters }
    }
}

impl Serialize for ToolSpec {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Function<'a> {
            name: &'a str,
            description: &'a str,
            parameters: &'a Value,
        }
        #[derive(Serialize)]
        struct Wire<'a> {
            #[serde(rename = "type")]
            kind: &'static str,
            function: Function<'a>,
        }
        Wire {
            kind: "function",
            function: Function { name: &self.name, description: &self.description, parameters: &self.parameters },
        }
        .serialize(serializer)
    }
}

/// The OpenAI shape is a string holding JSON; a few servers send the object
/// itself. Either way the caller gets JSON text.
fn arguments_text(value: Value) -> String {
    match value {
        Value::String(text) => text,
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// One entry of `choices[].delta.tool_calls` in a streamed chunk.
#[derive(Debug, Deserialize)]
pub(crate) struct ToolCallDelta {
    index: Option<u64>,
    id: Option<String>,
    function: Option<FunctionDelta>,
}

#[derive(Debug, Default, Deserialize)]
struct FunctionDelta {
    name: Option<String>,
    arguments: Option<Value>,
}

#[derive(Debug, Default)]
struct PartialCall {
    id: Option<String>,
    name: String,
    arguments: String,
}

/// Puts the tool calls of a stream back together.
///
/// Servers stream them differently: llama.cpp, vLLM and LM Studio send the id
/// and name first and then the arguments in many fragments, all under the same
/// `index`; Ollama sends each call whole, sometimes every one under index 0;
/// others leave out `index` or `id`. The rules, for each entry:
///
/// - with an `index` seen before, it continues that call, unless it carries
///   another id, or a name while that call already has its name and complete
///   arguments: then it is a new call that reuses the index;
/// - with an `index` not seen yet, it starts a new call;
/// - without `index`, it continues the call with the same id; failing that, a
///   bare fragment (no id, no name) continues the last call, and anything else
///   starts a new one.
#[derive(Debug, Default)]
pub(crate) struct ToolCallAccumulator {
    calls: Vec<PartialCall>,
    /// Position in `calls` of the call each server `index` currently points to.
    by_index: HashMap<u64, usize>,
}

impl ToolCallAccumulator {
    pub(crate) fn push(&mut self, delta: ToolCallDelta) {
        let id = delta.id.filter(|id| !id.is_empty());
        let function = delta.function.unwrap_or_default();
        let name = function.name.filter(|name| !name.is_empty());
        let position = self.position(delta.index, id.as_deref(), name.is_some());
        let call = &mut self.calls[position];
        if call.id.is_none() {
            call.id = id;
        }
        if let Some(name) = name {
            // Set once; a server that repeats the name in every fragment does not
            // double it, one that splits it is put back together.
            if call.name.is_empty() {
                call.name = name;
            } else if call.name != name {
                call.name.push_str(&name);
            }
        }
        if let Some(arguments) = function.arguments {
            call.arguments.push_str(&arguments_text(arguments));
        }
    }

    fn position(&mut self, index: Option<u64>, id: Option<&str>, named: bool) -> usize {
        let Some(index) = index else {
            if let Some(id) = id
                && let Some(position) = self.calls.iter().rposition(|c| c.id.as_deref() == Some(id))
            {
                return position;
            }
            return match self.calls.len().checked_sub(1) {
                Some(last) if id.is_none() && !named => last,
                _ => self.open(),
            };
        };
        if let Some(&position) = self.by_index.get(&index) {
            let call = &self.calls[position];
            let new_call = match (id, call.id.as_deref()) {
                (Some(new), Some(old)) => new != old,
                _ => named && !call.name.is_empty() && is_complete_json(&call.arguments),
            };
            if !new_call {
                return position;
            }
        }
        let position = self.open();
        self.by_index.insert(index, position);
        position
    }

    fn open(&mut self) -> usize {
        self.calls.push(PartialCall::default());
        self.calls.len() - 1
    }

    /// Whether any call has started.
    pub(crate) fn is_empty(&self) -> bool {
        self.calls.is_empty()
    }

    /// The finished calls, in the order they started. Calls without a name are
    /// dropped (nothing could run them); empty arguments become `{}`; a missing
    /// or repeated id is replaced by a fresh one.
    pub(crate) fn finish(self) -> Vec<ToolCall> {
        let mut used: Vec<String> = Vec::new();
        let mut calls = Vec::new();
        for call in self.calls {
            let name = call.name.trim();
            if name.is_empty() {
                continue;
            }
            let id = match call.id {
                Some(id) if !used.contains(&id) => id,
                _ => fresh_id(&used, calls.len()),
            };
            used.push(id.clone());
            let arguments = if call.arguments.trim().is_empty() { "{}".to_owned() } else { call.arguments };
            calls.push(ToolCall { id, name: name.to_owned(), arguments });
        }
        calls
    }
}

/// `call00000`, `call00001`…: nine letters and digits, because some chat
/// templates (Mistral's) refuse any other id when the history is sent back.
fn fresh_id(used: &[String], from: usize) -> String {
    (from..)
        .map(|n| format!("call{n:05}"))
        .find(|id| !used.contains(id))
        .expect("an unused id exists")
}

fn is_complete_json(text: &str) -> bool {
    serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn accumulate(deltas: &[Value]) -> Vec<ToolCall> {
        let mut accumulator = ToolCallAccumulator::default();
        for delta in deltas {
            accumulator.push(serde_json::from_value(delta.clone()).unwrap());
        }
        accumulator.finish()
    }

    fn call(id: &str, name: &str, arguments: &str) -> ToolCall {
        ToolCall { id: id.into(), name: name.into(), arguments: arguments.into() }
    }

    #[test]
    fn joins_fragments_by_index() {
        let calls = accumulate(&[
            json!({"index": 0, "id": "a1", "type": "function", "function": {"name": "web_search", "arguments": ""}}),
            json!({"index": 0, "function": {"arguments": "{\"query\":"}}),
            json!({"index": 1, "id": "b2", "type": "function", "function": {"name": "fetch_url", "arguments": "{\"url\""}}),
            json!({"index": 0, "function": {"arguments": "\"rust\"}"}}),
            json!({"index": 1, "function": {"arguments": ":\"https://example.org\"}"}}),
        ]);
        assert_eq!(
            calls,
            vec![
                call("a1", "web_search", r#"{"query":"rust"}"#),
                call("b2", "fetch_url", r#"{"url":"https://example.org"}"#),
            ]
        );
    }

    #[test]
    fn same_index_with_another_id_is_a_new_call() {
        // Ollama streaming calls one by one, each numbered 0.
        let calls = accumulate(&[
            json!({"id": "call_x", "index": 0, "type": "function", "function": {"name": "web_search", "arguments": "{\"query\":\"a\"}"}}),
            json!({"id": "call_y", "index": 0, "type": "function", "function": {"name": "web_search", "arguments": "{\"query\":\"b\"}"}}),
        ]);
        assert_eq!(
            calls,
            vec![call("call_x", "web_search", r#"{"query":"a"}"#), call("call_y", "web_search", r#"{"query":"b"}"#)]
        );
    }

    #[test]
    fn same_index_without_ids_splits_whole_calls() {
        let calls = accumulate(&[
            json!({"index": 0, "function": {"name": "web_search", "arguments": "{\"query\":\"a\"}"}}),
            json!({"index": 0, "function": {"name": "web_search", "arguments": "{\"query\":\"b\"}"}}),
        ]);
        assert_eq!(
            calls,
            vec![call("call00000", "web_search", r#"{"query":"a"}"#), call("call00001", "web_search", r#"{"query":"b"}"#)]
        );
    }

    #[test]
    fn repeated_id_and_name_do_not_double() {
        let calls = accumulate(&[
            json!({"index": 0, "id": "a", "function": {"name": "web_search", "arguments": "{\"q\""}}),
            json!({"index": 0, "id": "a", "function": {"name": "web_search", "arguments": ":1}"}}),
        ]);
        assert_eq!(calls, vec![call("a", "web_search", r#"{"q":1}"#)]);
    }

    #[test]
    fn without_index_merges_by_id_or_continues_the_last_call() {
        let calls = accumulate(&[
            json!({"id": "a", "function": {"name": "web_search", "arguments": "{\"q\":"}}),
            json!({"function": {"arguments": "\"x\"}"}}),
            json!({"id": "b", "function": {"name": "fetch_url", "arguments": "{\"url\":"}}),
            json!({"id": "b", "function": {"arguments": "\"y\"}"}}),
            json!({"function": {"name": "web_search", "arguments": "{\"q\":\"z\"}"}}),
        ]);
        assert_eq!(
            calls,
            vec![
                call("a", "web_search", r#"{"q":"x"}"#),
                call("b", "fetch_url", r#"{"url":"y"}"#),
                call("call00002", "web_search", r#"{"q":"z"}"#),
            ]
        );
    }

    #[test]
    fn missing_or_repeated_ids_get_fresh_unique_ones() {
        let calls = accumulate(&[
            json!({"index": 0, "id": "call00001", "function": {"name": "a"}}),
            json!({"index": 1, "function": {"name": "b"}}),
            json!({"index": 2, "id": "call00001", "function": {"name": "c"}}),
            json!({"index": 3, "id": "", "function": {"name": "d"}}),
        ]);
        let ids: Vec<_> = calls.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["call00001", "call00002", "call00003", "call00004"]);
        assert!(calls.iter().all(|c| c.id.len() == 9));
    }

    #[test]
    fn object_arguments_become_text_and_empty_ones_an_empty_object() {
        let calls = accumulate(&[
            json!({"index": 0, "id": "a", "function": {"name": "web_search", "arguments": {"query": "x"}}}),
            json!({"index": 1, "id": "b", "function": {"name": "now", "arguments": null}}),
            json!({"index": 2, "id": "c", "function": {"arguments": "{}"}}),
        ]);
        // The nameless call is dropped: nothing could run it.
        assert_eq!(calls, vec![call("a", "web_search", r#"{"query":"x"}"#), call("b", "now", "{}")]);
    }

    #[test]
    fn tool_call_round_trips_in_the_openai_shape() {
        let value = serde_json::to_value(call("a", "web_search", r#"{"q":"x"}"#)).unwrap();
        assert_eq!(
            value,
            json!({"id": "a", "type": "function", "function": {"name": "web_search", "arguments": "{\"q\":\"x\"}"}})
        );
        assert_eq!(serde_json::from_value::<ToolCall>(value).unwrap(), call("a", "web_search", r#"{"q":"x"}"#));
        let object: ToolCall =
            serde_json::from_value(json!({"function": {"name": "n", "arguments": {"k": 1}}})).unwrap();
        assert_eq!(object, call("", "n", r#"{"k":1}"#));
    }

    #[test]
    fn tool_spec_serializes_as_a_function() {
        let parameters = json!({"type": "object", "properties": {"query": {"type": "string"}}, "required": ["query"]});
        let spec = ToolSpec::new("web_search", "Search the web", parameters.clone());
        assert_eq!(
            serde_json::to_value(&spec).unwrap(),
            json!({"type": "function", "function": {"name": "web_search", "description": "Search the web", "parameters": parameters}})
        );
    }
}
