use lampix_core::{Compaction, Message, ThreadSummary, ToolStep};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

pub const THREAD_EVENT: &str = "lampix:thread";

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ThreadEvent {
    /// The whole answer so far (at most every ~50 ms). Sending the full text rather
    /// than deltas makes updates idempotent: a late or missed event cannot corrupt it.
    Progress {
        thread_id: String,
        message_id: String,
        content: String,
        reasoning: String,
        /// The tool calls so far (searches, pages read).
        steps: Vec<ToolStep>,
        /// E.g. that the model cannot use tools.
        notice: Option<String>,
    },
    /// The answer is over (done, stopped or failed).
    MessageDone { thread_id: String, message: Message },
    /// A summary now stands in for the beginning of the conversation.
    Compacted { thread_id: String, compaction: Compaction },
    /// The thread's status or title changed.
    Updated { thread: ThreadSummary },
}

pub fn emit(app: &AppHandle, event: ThreadEvent) {
    if let Err(error) = app.emit(THREAD_EVENT, event) {
        eprintln!("lampix: event not delivered: {error}");
    }
}
