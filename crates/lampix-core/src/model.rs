use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{new_id, now_ms};

/// A local folder the user works on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub created_at: u64,
}

impl Project {
    pub fn new(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        Self { id: new_id(), name, path, created_at: now_ms() }
    }
}

/// A model: the server that hosts it, and its name on that server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRef {
    pub endpoint_id: String,
    pub model: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThreadStatus {
    #[default]
    Idle,
    Working,
    Done,
    Stopped,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub role: Role,
    pub content: String,
    /// Reasoning exposed by "thinking" models.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reasoning: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelRef>,
    pub created_at: u64,
    /// Set once the answer is over, whatever the outcome.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What the model did with its tools (web searches, pages read), in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<ToolStep>,
    /// Something the user should know about how the answer was made, e.g. that the
    /// model cannot use tools and answered without the web.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// One use of a tool by the model while it answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStep {
    /// The tool call's id, given by the server or the app.
    pub id: String,
    /// `web_search` or `fetch_url`.
    pub tool: String,
    /// The query searched, or the address read.
    pub input: String,
    #[serde(default)]
    pub status: StepStatus,
    /// The results found, or the page read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    #[default]
    Running,
    Done,
    Failed,
}

/// A web page a step found or read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub title: String,
    pub url: String,
}

impl Message {
    pub fn user(content: impl Into<String>) -> Self {
        Self::new(Role::User, content.into(), None)
    }

    /// An empty answer, filled while the model streams.
    pub fn assistant(model: ModelRef) -> Self {
        Self::new(Role::Assistant, String::new(), Some(model))
    }

    fn new(role: Role, content: String, model: Option<ModelRef>) -> Self {
        Self {
            id: new_id(),
            role,
            content,
            reasoning: String::new(),
            model,
            created_at: now_ms(),
            duration_ms: None,
            error: None,
            steps: Vec::new(),
            notice: None,
        }
    }

    /// An assistant answer that has not ended yet.
    pub fn is_pending(&self) -> bool {
        self.role == Role::Assistant && self.duration_ms.is_none() && self.error.is_none()
    }
}

/// The title of a thread nobody has named yet. It is empty so that the UI shows
/// "New thread" in the user's language; the first message then names the thread.
pub const UNTITLED: &str = "";

/// What older versions stored as the title of an unnamed thread.
const LEGACY_UNTITLED: &str = "Nouveau fil";

/// A conversation, optionally attached to a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: String,
    pub project_id: Option<String>,
    pub title: String,
    pub model: Option<ModelRef>,
    #[serde(default)]
    pub status: ThreadStatus,
    #[serde(default)]
    pub messages: Vec<Message>,
    pub created_at: u64,
    pub updated_at: u64,
}

impl Thread {
    pub fn new(project_id: Option<String>, model: Option<ModelRef>) -> Self {
        let now = now_ms();
        Self {
            id: new_id(),
            project_id,
            title: UNTITLED.to_owned(),
            model,
            status: ThreadStatus::Idle,
            messages: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }

    pub fn summary(&self) -> ThreadSummary {
        ThreadSummary {
            id: self.id.clone(),
            project_id: self.project_id.clone(),
            title: self.title.clone(),
            model: self.model.clone(),
            status: self.status,
            message_count: self.messages.len(),
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }

    pub fn message_mut(&mut self, id: &str) -> Option<&mut Message> {
        self.messages.iter_mut().find(|m| m.id == id)
    }

    /// Names the thread after its first message, if it has no title yet.
    pub fn title_from(&mut self, text: &str) {
        if self.title == UNTITLED {
            self.title = make_title(text);
        }
    }

    /// Turns the placeholder title older versions saved into [`UNTITLED`], so a
    /// thread loaded from disk is still named by its first message.
    pub(crate) fn upgrade_title(&mut self) {
        if self.title == LEGACY_UNTITLED {
            self.title = UNTITLED.to_owned();
        }
    }

    /// Bumps `updated_at`, always forward, so the UI can drop stale updates.
    pub fn touch(&mut self) {
        self.updated_at = now_ms().max(self.updated_at + 1);
    }
}

fn make_title(text: &str) -> String {
    const MAX: usize = 60;
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(UNTITLED);
    if line.chars().count() <= MAX {
        return line.to_owned();
    }
    let mut title: String = line.chars().take(MAX).collect();
    title.truncate(title.trim_end().len());
    title.push('…');
    title
}

/// What the thread list needs, without the messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub id: String,
    pub project_id: Option<String>,
    pub title: String,
    pub model: Option<ModelRef>,
    pub status: ThreadStatus,
    pub message_count: usize,
    pub created_at: u64,
    pub updated_at: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_uses_first_non_empty_line_and_is_set_once() {
        let mut t = Thread::new(None, None);
        assert_eq!(t.title, "", "a new thread has no title: the UI shows its own label");
        t.title_from("  \n ");
        assert_eq!(t.title, UNTITLED, "a blank message does not name the thread");
        t.title_from("\n  Fix the login bug  \nthen");
        assert_eq!(t.title, "Fix the login bug");
        t.title_from("something else");
        assert_eq!(t.title, "Fix the login bug");
    }

    #[test]
    fn the_old_placeholder_title_counts_as_untitled() {
        let mut t = Thread::new(None, None);
        t.title = LEGACY_UNTITLED.to_owned();
        t.upgrade_title();
        assert_eq!(t.title, UNTITLED);
        t.title_from("First question");
        assert_eq!(t.title, "First question");

        let mut named = Thread::new(None, None);
        named.title = "My thread".to_owned();
        named.upgrade_title();
        assert_eq!(named.title, "My thread");
    }

    #[test]
    fn long_titles_are_cut_on_characters() {
        let mut t = Thread::new(None, None);
        t.title_from(&"é".repeat(100));
        assert_eq!(t.title.chars().count(), 61);
        assert!(t.title.ends_with('…'));
    }

    #[test]
    fn touch_always_moves_forward() {
        let mut t = Thread::new(None, None);
        t.updated_at = u64::MAX / 2;
        t.touch();
        assert_eq!(t.updated_at, u64::MAX / 2 + 1);
    }

    #[test]
    fn json_uses_camel_case_and_skips_empty_fields() {
        let m = Message::user("hi");
        let json = serde_json::to_value(&m).unwrap();
        assert_eq!(json["role"], "user");
        assert!(json.get("createdAt").is_some());
        assert!(json.get("reasoning").is_none());
        assert!(json.get("durationMs").is_none());
    }
}
