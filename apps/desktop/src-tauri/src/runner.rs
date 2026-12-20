//! Runs one answer in the background and reports it to the UI.
//!
//! With the web on, an answer can take several rounds: the model asks for a
//! search or a page, the app runs it and sends the result back, and the model
//! goes on, until it answers without asking for anything (or after
//! [`MAX_ROUNDS`] rounds, when it must answer with what it has).

use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use lampix_core::{Message, Role, ThreadStatus, ToolStep};
use lampix_i18n::tr;
use lampix_inference::{ChatEvent, ChatMessage, ChatRole, Endpoint, ToolCall};
use tauri::{AppHandle, Manager};
use tokio::sync::Notify;

use crate::{
    events::{self, ThreadEvent},
    state::AppState,
    tools::{self, Toolbox},
    web,
};

const FLUSH_EVERY: Duration = Duration::from_millis(50);

/// Rounds of tool calls in one answer (llama.cpp makes one call per round). Small
/// models sometimes loop: after this, they get no tools and are told to answer.
const MAX_ROUNDS: usize = 8;

/// Sent (not shown) when the tools are taken away: without it, some models keep
/// thinking about what they would search next and never write the answer.
const ANSWER_NOW: &str = "You have used all the searches for this answer. Do not call any tool: \
                          answer the question now with what you found, and say what you could not check.";

pub struct Run {
    pub thread_id: String,
    pub message_id: String,
    pub endpoint: Endpoint,
    pub model: String,
    pub history: Vec<ChatMessage>,
    /// Whether the model gets the web tools.
    pub web: bool,
    /// The system prompt without the tools, for a model that turns out not to support them.
    pub offline_system: String,
    /// The most text one page may add, sized to the model's context.
    pub page_chars: usize,
}

/// The answer as it is built.
#[derive(Default)]
struct Answer {
    content: String,
    reasoning: String,
    steps: Vec<ToolStep>,
    notice: Option<String>,
}

enum Outcome {
    Done,
    Stopped,
    Failed(String),
}

/// The note shown when the model cannot use tools.
pub fn no_tools_notice() -> String {
    tr!(
        "This model can't use tools, so it answered without searching the web.",
        "Ce modèle ne sait pas utiliser d'outils : il a répondu sans chercher sur le web.",
        "Este modelo no sabe usar herramientas, así que respondió sin buscar en la web.",
    )
}

pub fn spawn(app: AppHandle, run: Run, cancel: Arc<Notify>, notice: Option<String>) {
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        let mut answer = Answer { notice, ..Answer::default() };

        let outcome = {
            let work = converse(&app, &run, &mut answer);
            // Dropping the work on stop closes the connections, which ends the generation
            // and any search or download in progress.
            tokio::select! {
                result = work => match result {
                    Ok(()) => Outcome::Done,
                    Err(error) => Outcome::Failed(error),
                },
                () = cancel.notified() => Outcome::Stopped,
            }
        };

        finish(&app, &run, answer, outcome, started.elapsed());
    });
}

async fn converse(app: &AppHandle, run: &Run, answer: &mut Answer) -> Result<(), String> {
    let state = app.state::<AppState>();
    let http = state.http.clone();
    let toolbox = Toolbox {
        web: &state.web,
        source: web::load(&state.data_dir).search_source(),
        page_chars: run.page_chars,
    };
    let mut specs = if run.web { tools::specs() } else { Vec::new() };
    let mut messages = run.history.clone();
    let mut last_flush = Instant::now();
    let mut round = 0;
    let mut used_ids = HashSet::new();

    loop {
        let offered: &[_] = if round < MAX_ROUNDS { &specs } else { &[] };
        if round == MAX_ROUNDS && !specs.is_empty() {
            messages.push(ChatMessage::user(ANSWER_NOW));
        }
        let before = answer.content.len();
        let result = lampix_inference::chat_stream_tools(
            &http,
            &run.endpoint,
            &run.model,
            &messages,
            offered,
            |event| {
                match event {
                    ChatEvent::Content(text) => answer.content.push_str(&text),
                    ChatEvent::Reasoning(text) => answer.reasoning.push_str(&text),
                }
                if last_flush.elapsed() >= FLUSH_EVERY {
                    last_flush = Instant::now();
                    progress(app, run, answer);
                }
            },
        )
        .await;

        let outcome = match result {
            Ok(outcome) => outcome,
            // The server refuses tools for this model: answer without them, and remember.
            Err(lampix_inference::Error::ToolsUnsupported(_)) if !offered.is_empty() => {
                state.forget_tools(&run.endpoint.id, &run.model);
                specs.clear();
                if let Some(system) = messages.first_mut().filter(|m| m.role == ChatRole::System) {
                    system.content.clone_from(&run.offline_system);
                }
                answer.notice = Some(no_tools_notice());
                progress(app, run, answer);
                continue;
            }
            Err(error) => return Err(error.to_string()),
        };
        // Calls the model was not offered (a server parsing them anyway) end the answer too.
        if outcome.tool_calls.is_empty() || specs.is_empty() || round >= MAX_ROUNDS {
            return Ok(());
        }
        let calls = with_unique_ids(outcome.tool_calls, &mut used_ids, round);

        // What the model said before calling the tools goes back with the calls.
        let said = answer.content[before..].to_owned();
        messages.push(ChatMessage::assistant_calls(said, echoed(&calls)));
        for call in &calls {
            answer.steps.push(tools::start(call));
            progress(app, run, answer);
            let mut step = answer.steps.last().cloned().expect("just pushed");
            let result = tools::run(&toolbox, call, &mut step).await;
            if let Some(last) = answer.steps.last_mut() {
                *last = step;
            }
            progress(app, run, answer);
            messages.push(ChatMessage::tool(call.id.clone(), result));
        }
        // Keep the text of each round apart in the answer.
        if answer.content.len() > before && !answer.content.ends_with("\n\n") {
            answer.content.push_str("\n\n");
        }
        round += 1;
    }
}

/// Gives each call an id no earlier call of this answer had. Servers that don't
/// name the calls get ids numbered from zero in each round, and a repeated id
/// would tie a result to the wrong call (in the history and in the UI). New ids
/// are nine letters and digits, which every chat template accepts.
fn with_unique_ids(calls: Vec<ToolCall>, used: &mut HashSet<String>, round: usize) -> Vec<ToolCall> {
    let mut next = 0;
    calls
        .into_iter()
        .map(|mut call| {
            while !used.insert(call.id.clone()) {
                call.id = format!("r{:02}c{next:05}", round % 100);
                next += 1;
            }
            call
        })
        .collect()
}

/// The calls as they go back to the model. Arguments that are not JSON become
/// `{}`: some servers parse them again to render the history, and would fail
/// on the whole conversation (the model still gets an error for that call).
fn echoed(calls: &[ToolCall]) -> Vec<ToolCall> {
    calls
        .iter()
        .map(|call| {
            let mut call = call.clone();
            if serde_json::from_str::<serde_json::Value>(&call.arguments).is_err() {
                call.arguments = "{}".into();
            }
            call
        })
        .collect()
}

/// Keeps the in-memory thread current (a reopened view shows the partial answer)
/// and pushes it to the UI.
fn progress(app: &AppHandle, run: &Run, answer: &Answer) {
    if let Ok(thread) = app.state::<AppState>().store().thread_mut(&run.thread_id)
        && let Some(message) = thread.message_mut(&run.message_id)
    {
        message.content.clone_from(&answer.content);
        message.reasoning.clone_from(&answer.reasoning);
        message.steps.clone_from(&answer.steps);
        message.notice.clone_from(&answer.notice);
    }
    events::emit(
        app,
        ThreadEvent::Progress {
            thread_id: run.thread_id.clone(),
            message_id: run.message_id.clone(),
            content: answer.content.clone(),
            reasoning: answer.reasoning.clone(),
            steps: answer.steps.clone(),
            notice: answer.notice.clone(),
        },
    );
}

fn finish(app: &AppHandle, run: &Run, answer: Answer, outcome: Outcome, elapsed: Duration) {
    let state = app.state::<AppState>();
    let updated = {
        let mut store = state.store();
        let updated = store.thread_mut(&run.thread_id).ok().map(|thread| {
            let (status, error) = match outcome {
                Outcome::Done => (ThreadStatus::Done, None),
                Outcome::Stopped => (ThreadStatus::Stopped, None),
                Outcome::Failed(error) => (ThreadStatus::Error, Some(error)),
            };
            let message = thread.message_mut(&run.message_id).map(|m| {
                m.content = answer.content.trim_end().to_owned();
                m.reasoning = answer.reasoning;
                m.steps = answer.steps;
                m.notice = answer.notice;
                m.duration_ms = Some(elapsed.as_millis() as u64);
                m.error = error;
                m.clone()
            });
            thread.status = status;
            thread.touch();
            (message, thread.summary())
        });
        // `None`: the thread was deleted while the model was answering.
        if updated.is_some()
            && let Err(error) = store.save()
        {
            eprintln!("lampix: state not saved: {error}");
        }
        updated
    };
    state.runs().remove(&run.thread_id);

    if let Some((message, summary)) = updated {
        if let Some(message) = message {
            events::emit(app, ThreadEvent::MessageDone { thread_id: run.thread_id.clone(), message });
        }
        events::emit(app, ThreadEvent::Updated { thread: summary });
    }
}

/// Turns the thread into the messages sent to the model.
///
/// Empty answers (failed or stopped runs) are skipped, and consecutive messages
/// with the same role merged: several chat templates reject non-alternating roles.
pub fn chat_history(system: String, messages: &[Message]) -> Vec<ChatMessage> {
    let mut history = vec![ChatMessage::system(system)];
    for message in messages.iter().filter(|m| !m.content.trim().is_empty()) {
        let role = match message.role {
            Role::User => ChatRole::User,
            Role::Assistant => ChatRole::Assistant,
        };
        match history.last_mut() {
            Some(last) if last.role == role => {
                last.content.push_str("\n\n");
                last.content.push_str(&message.content);
            }
            _ => history.push(match role {
                ChatRole::Assistant => ChatMessage::assistant(message.content.clone()),
                _ => ChatMessage::user(message.content.clone()),
            }),
        }
    }
    history
}

#[cfg(test)]
mod tests {
    use lampix_core::ModelRef;

    use super::*;

    #[test]
    fn history_skips_empty_answers_and_keeps_roles_alternating() {
        let model = ModelRef { endpoint_id: "e".into(), model: "m".into() };
        let mut failed = Message::assistant(model.clone());
        failed.error = Some("boom".into());
        let mut answer = Message::assistant(model);
        answer.content = "answer".into();
        let messages =
            [Message::user("q1"), failed, Message::user("q2"), answer, Message::user("q3")];

        let history = chat_history("sys".into(), &messages);
        let roles: Vec<_> = history.iter().map(|m| m.role).collect();
        assert_eq!(
            roles,
            [ChatRole::System, ChatRole::User, ChatRole::Assistant, ChatRole::User]
        );
        assert_eq!(history[1].content, "q1\n\nq2");
        assert_eq!(history[3].content, "q3");
    }

    #[test]
    fn call_ids_stay_unique_across_rounds() {
        let call = |id: &str| ToolCall { id: id.into(), name: "fetch_url".into(), arguments: "{}".into() };
        let mut used = HashSet::new();
        let first = with_unique_ids(vec![call("call00000"), call("call00001")], &mut used, 0);
        let second = with_unique_ids(vec![call("call00000"), call("abc")], &mut used, 1);
        let ids: Vec<_> = first.iter().chain(&second).map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["call00000", "call00001", "r01c00000", "abc"]);
    }

    #[test]
    fn broken_arguments_go_back_as_an_empty_object() {
        let call = |arguments: &str| ToolCall {
            id: "call00000".into(),
            name: "web_search".into(),
            arguments: arguments.into(),
        };
        let echoed = echoed(&[call(r#"{"query":"rust"}"#), call("{query: rust")]);
        assert_eq!(echoed[0].arguments, r#"{"query":"rust"}"#);
        assert_eq!(echoed[1].arguments, "{}");
    }
}
