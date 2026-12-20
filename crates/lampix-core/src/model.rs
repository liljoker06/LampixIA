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
        }
    }

    /// An assistant answer that has not ended yet.
    pub fn is_pending(&self) -> bool {
        self.role == Role::Assistant && self.duration_ms.is_none() && self.error.is_none()
    }
}

pub const UNTITLED: &str = "Nouveau fil";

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
        t.title_from("\n  Corrige le bug de login  \nsuite");
        assert_eq!(t.title, "Corrige le bug de login");
        t.title_from("autre chose");
        assert_eq!(t.title, "Corrige le bug de login");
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
