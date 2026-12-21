use djinio_core::{Compaction, Message, Picture, ThreadSummary, ToolStep};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

pub const THREAD_EVENT: &str = "djinio:thread";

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
    /// An image model at work: the pictures ready so far, and the one being made.
    Drawing { thread_id: String, message_id: String, pictures: Vec<Picture>, progress: Option<DrawingProgress> },
    /// The answer is over (done, stopped or failed).
    MessageDone { thread_id: String, message: Message },
    /// A summary now stands in for the beginning of the conversation.
    Compacted { thread_id: String, compaction: Compaction },
    /// The thread's status or title changed.
    Updated { thread: ThreadSummary },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DrawingProgress {
    /// Which picture is being made, from 1.
    pub number: u32,
    pub stage: DrawingStage,
    /// While it draws.
    pub step: Option<u32>,
    pub steps: Option<u32>,
    /// A rough look at it, as a `data:` URL.
    pub preview: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DrawingStage {
    Loading,
    Reading,
    Drawing,
    Finishing,
}

pub fn emit(app: &AppHandle, event: ThreadEvent) {
    if let Err(error) = app.emit(THREAD_EVENT, event) {
        eprintln!("djinio: event not delivered: {error}");
    }
}
