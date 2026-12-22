//! Djinio domain: projects, threads, messages, their persistence, and the
//! context handed to the model on every request.

mod context;
mod model;
mod store;
mod task;

pub use context::{Mode, PromptContext, local_now, system_prompt};
pub use model::{
    AgentRef, AllowedCommand, Attachment, CommandRun, Compaction, Document, EndedCommand, FileFacts, Message, ModelRef, Picture, PictureOptions,
    Project, Role, Source, StepStatus, Thread, ThreadParent, ThreadStatus, ThreadSummary, ToolStep, UNTITLED, Worktree,
};
pub use store::{Data, Missing, Store, StoreError};
pub use task::{Cancel, Progress, RuntimeId, RuntimeStatus};

/// Milliseconds since the Unix epoch: the timestamp format shared with the UI.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
