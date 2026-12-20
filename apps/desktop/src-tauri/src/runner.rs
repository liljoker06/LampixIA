//! Runs one generation in the background and reports it to the UI.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use lampix_core::{Message, Role, ThreadStatus};
use lampix_inference::{ChatEvent, ChatMessage, ChatRole, Endpoint};
use tauri::{AppHandle, Manager};
use tokio::sync::Notify;

use crate::{
    events::{self, ThreadEvent},
    state::AppState,
};

const FLUSH_EVERY: Duration = Duration::from_millis(50);

pub struct Run {
    pub thread_id: String,
    pub message_id: String,
    pub endpoint: Endpoint,
    pub model: String,
    pub history: Vec<ChatMessage>,
}

enum Outcome {
    Done,
    Stopped,
    Failed(String),
}

pub fn spawn(app: AppHandle, run: Run, cancel: Arc<Notify>) {
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        let http = app.state::<AppState>().http.clone();
        let mut content = String::new();
        let mut reasoning = String::new();
        let mut last_flush = Instant::now();

        let outcome = {
            let stream = lampix_inference::chat_stream(
                &http,
                &run.endpoint,
                &run.model,
                &run.history,
                |event| {
                    match event {
                        ChatEvent::Content(text) => content.push_str(&text),
                        ChatEvent::Reasoning(text) => reasoning.push_str(&text),
                    }
                    if last_flush.elapsed() >= FLUSH_EVERY {
                        last_flush = Instant::now();
                        progress(&app, &run, &content, &reasoning);
                    }
                },
            );
            // Dropping the stream on stop closes the connection, which ends the generation.
            tokio::select! {
                result = stream => match result {
                    Ok(_) => Outcome::Done,
                    Err(error) => Outcome::Failed(error.to_string()),
                },
                () = cancel.notified() => Outcome::Stopped,
            }
        };

        finish(&app, &run, content, reasoning, outcome, started.elapsed());
    });
}

/// Keeps the in-memory thread current (a reopened view shows the partial answer)
/// and pushes the text to the UI.
fn progress(app: &AppHandle, run: &Run, content: &str, reasoning: &str) {
    if let Ok(thread) = app.state::<AppState>().store().thread_mut(&run.thread_id)
        && let Some(message) = thread.message_mut(&run.message_id)
    {
        message.content = content.to_owned();
        message.reasoning = reasoning.to_owned();
    }
    events::emit(
        app,
        ThreadEvent::Progress {
            thread_id: run.thread_id.clone(),
            message_id: run.message_id.clone(),
            content: content.to_owned(),
            reasoning: reasoning.to_owned(),
        },
    );
}

fn finish(
    app: &AppHandle,
    run: &Run,
    content: String,
    reasoning: String,
    outcome: Outcome,
    elapsed: Duration,
) {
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
                m.content = content;
                m.reasoning = reasoning;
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
            _ => history.push(ChatMessage { role, content: message.content.clone() }),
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
        answer.content = "réponse".into();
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
}
