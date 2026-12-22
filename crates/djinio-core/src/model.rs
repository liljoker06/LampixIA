use std::{borrow::Cow, path::PathBuf};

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
    /// The commands the user lets the model run here without asking each time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_commands: Vec<AllowedCommand>,
}

/// A command allowed once and for all in a project: this exact text, in this folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowedCommand {
    pub command: String,
    /// Relative to the project's root, `/`-separated; empty: the root.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
}

impl Project {
    pub fn new(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        Self { id: new_id(), name, path, created_at: now_ms(), allowed_commands: Vec::new() }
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
    /// Answered in Plan mode, with the project's files at hand: the user can have the
    /// plan carried out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan: bool,
    /// What an image model made, in order: a stopped answer keeps those that were ready.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<Picture>,
    /// What was asked of an image model; set from the start on its answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<PictureOptions>,
    /// The commands whose end this message tells the model: the app wrote it, not the user.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ended: Vec<EndedCommand>,
    /// The pictures the user joined to their message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// The PDFs they joined.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub documents: Vec<Document>,
}

/// A PDF joined to a message, kept in the app's data folder with its thread, and its text too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub id: String,
    /// The name of the user's file.
    pub name: String,
    pub pages: u32,
    /// Its pages are pictures: it has no text to read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scanned: bool,
    /// The length of its text, in bytes.
    #[serde(default)]
    pub letters: u64,
}

/// A picture joined to a message, kept in the app's data folder with its thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub file: String,
    pub width: u32,
    pub height: u32,
}

/// A command that ran in the background and ended by itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndedCommand {
    pub command: String,
    /// `None` when something stopped it from outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
}

/// A picture made by an image model, kept in the app's data folder with its thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    pub file: String,
    pub width: u32,
    pub height: u32,
    /// The noise it started from: the same one gives the same picture.
    pub seed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureOptions {
    pub width: u32,
    pub height: u32,
    /// Pictures to make, one after the other.
    pub count: u32,
}

/// One use of a tool by the model while it answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStep {
    /// The tool call's id, given by the server or the app.
    pub id: String,
    /// The tool's name, e.g. `web_search` or `edit_file`.
    pub tool: String,
    /// What it worked on: the query searched, the address or file read, the command run.
    pub input: String,
    #[serde(default)]
    pub status: StepStatus,
    /// The results found, or the page read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// A change to a project file (`edit_file`, `write_file`), as a unified diff: what the
    /// user accepts or rejects. A new file's diff only adds lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    /// Why Auto mode asks about this change instead of making it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What a file tool saw (entries listed, lines read, matches found).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<FileFacts>,
    /// A command (`run_command`): where it runs, what it prints and how it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CommandRun>,
    /// The sub-agents this step started (`run_agents`), in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<AgentRef>,
}

/// A command run in the project. The command itself is the step's input.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandRun {
    /// The folder it runs in, relative to the project's root, `/`-separated; empty: the root.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// What it printed so far, errors included: the end of it when it is long.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output: String,
    /// The beginning of the output is not shown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    /// Absent while it runs, and when something ended it from outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Stopped because it took longer than its time limit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub timed_out: bool,
    /// Ran without asking: the user allowed this command in this project before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allowed: bool,
    /// The user may allow it once and for all (never for a command that looks dangerous).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_allow: bool,
    /// It goes on in the background, or is meant to.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    /// Its id among the commands in the background, once it is there. They end with the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
}

/// A sub-agent as its parent's step shows it: a thread of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRef {
    pub thread_id: String,
    pub title: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    #[default]
    Running,
    /// A change or a command waits for the user to accept or reject it.
    Waiting,
    Done,
    Failed,
    /// The user rejected it: nothing was written or run.
    Rejected,
}

/// What a file tool saw, for the step's line (the model gets the text itself).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileFacts {
    /// Entries listed, matches found, or the lines of the file read.
    pub count: u64,
    /// The first and last lines read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<[u64; 2]>,
    /// The files with matches, for a search (the first ones).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// There was more than shown: the listing or the search was cut, or the file read in part.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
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

    /// Tells the model that these commands ended: `content` is for the model alone.
    pub fn ended(content: impl Into<String>, ended: Vec<EndedCommand>) -> Self {
        Self { ended, ..Self::user(content) }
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
            plan: false,
            pictures: Vec::new(),
            drawing: None,
            ended: Vec::new(),
            attachments: Vec::new(),
            documents: Vec::new(),
        }
    }

    /// The message as a model that writes reads it, pictures told in words. Empty: nothing
    /// to read, a failed or stopped answer.
    pub fn words(&self) -> Cow<'_, str> {
        match self.pictures.len() {
            _ if !self.content.trim().is_empty() => self.content.as_str().into(),
            0 => "".into(),
            1 => "[Here an image model made a picture from the message above. You can't see it.]".into(),
            n => format!("[Here an image model made {n} pictures from the message above. You can't see them.]").into(),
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

/// The git worktree a thread works in: a checkout of its own, on a branch of its
/// own, so the model's edits stay apart from the user's checkout until merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    /// The worktree's root, in the app's data folder (never inside the user's repository).
    pub path: PathBuf,
    pub branch: String,
    /// The branch the project was on when the worktree was made: where the work is merged.
    pub base_branch: String,
    /// The commit the branch started from.
    pub base_commit: String,
    /// Where the project folder sits in the repository, when it is a subfolder of it
    /// (e.g. "apps/web", `/`-separated). Empty when the project is the repository's root.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subdir: String,
    pub created_at: u64,
}

impl Worktree {
    /// The project's folder inside the worktree: where the model's files are.
    pub fn project_dir(&self) -> PathBuf {
        self.subdir.split('/').filter(|part| !part.is_empty()).fold(self.path.clone(), |dir, part| dir.join(part))
    }
}

/// A summary that stands in for the beginning of a conversation when it goes to the
/// model, to make room in its context. The thread keeps every message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Compaction {
    pub id: String,
    /// The last message the summary covers (with everything before it).
    pub through: String,
    pub summary: String,
    /// The model that wrote it.
    pub model: ModelRef,
    /// Made by the app because the context was filling up, not asked for by the user.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    /// About how many tokens the conversation took, before and after.
    pub tokens_before: u32,
    pub tokens_after: u32,
    pub created_at: u64,
}

/// Where a sub-agent's thread comes from: the answer, and its step, that started it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadParent {
    pub thread_id: String,
    pub message_id: String,
    pub step_id: String,
}

/// A conversation, optionally attached to a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: String,
    pub project_id: Option<String>,
    /// Set on a sub-agent's thread. It works where its parent works, and goes with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ThreadParent>,
    pub title: String,
    pub model: Option<ModelRef>,
    #[serde(default)]
    pub status: ThreadStatus,
    #[serde(default)]
    pub messages: Vec<Message>,
    pub created_at: u64,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
    /// Oldest first. Each one includes the previous: only the last goes to the model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compactions: Vec<Compaction>,
    /// A summary is being written (the status is then `Working`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compacting: bool,
    /// Put away by the user, until something happens in it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
}

impl Thread {
    pub fn new(project_id: Option<String>, model: Option<ModelRef>) -> Self {
        let now = now_ms();
        Self {
            id: new_id(),
            project_id,
            parent: None,
            title: UNTITLED.to_owned(),
            model,
            status: ThreadStatus::Idle,
            messages: Vec::new(),
            created_at: now,
            updated_at: now,
            worktree: None,
            compactions: Vec::new(),
            compacting: false,
            archived: false,
        }
    }

    /// What goes to the model: the last summary, and the messages after it.
    pub fn live(&self) -> (Option<&Compaction>, &[Message]) {
        // A summary whose last message is gone cannot be placed: the whole conversation counts.
        self.compactions
            .iter()
            .rev()
            .find_map(|c| {
                let last = self.messages.iter().position(|m| m.id == c.through)?;
                Some((Some(c), &self.messages[last + 1..]))
            })
            .unwrap_or((None, &self.messages))
    }

    pub fn summary(&self) -> ThreadSummary {
        ThreadSummary {
            id: self.id.clone(),
            project_id: self.project_id.clone(),
            parent: self.parent.clone(),
            title: self.title.clone(),
            model: self.model.clone(),
            status: self.status,
            waiting: self.status == ThreadStatus::Working
                && self.messages.last().is_some_and(|m| m.steps.iter().any(|s| s.status == StepStatus::Waiting)),
            message_count: self.messages.len(),
            created_at: self.created_at,
            updated_at: self.updated_at,
            worktree: self.worktree.clone(),
            compacting: self.compacting,
            archived: self.archived,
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

    /// Something happened: bumps `updated_at`, always forward, so the UI can drop stale updates,
    /// and brings the thread back among the others.
    pub fn touch(&mut self) {
        self.updated_at = now_ms().max(self.updated_at + 1);
        self.archived = false;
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
    /// Set on a sub-agent's thread.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<ThreadParent>,
    pub title: String,
    pub model: Option<ModelRef>,
    pub status: ThreadStatus,
    /// A change or a command waits for the user's decision in the answer in progress.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    pub message_count: usize,
    pub created_at: u64,
    pub updated_at: u64,
    /// For the branch badge of the thread list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub compacting: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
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
    fn a_thread_needs_the_user_only_while_a_change_waits_in_a_running_answer() {
        let mut t = Thread::new(None, None);
        let mut answer = Message::user("q");
        answer.steps.push(ToolStep { status: StepStatus::Waiting, ..ToolStep::default() });
        t.messages.push(answer);
        t.status = ThreadStatus::Working;
        assert!(t.summary().waiting);
        assert_eq!(serde_json::to_value(t.summary()).unwrap()["waiting"], true);
        // Stopped, or the app restarted: the change no longer waits for anyone.
        t.status = ThreadStatus::Stopped;
        assert!(!t.summary().waiting);
        assert!(serde_json::to_value(t.summary()).unwrap().get("waiting").is_none());
    }

    #[test]
    fn steps_read_before_the_file_tools_still_load() {
        let old = r#"{"id":"c1","tool":"web_search","input":"rust","status":"done"}"#;
        let step: ToolStep = serde_json::from_str(old).unwrap();
        assert_eq!((step.diff, step.files), (None, None));
        let waiting: ToolStep =
            serde_json::from_str(r#"{"id":"c2","tool":"edit_file","input":"a.rs","status":"waiting","diff":"@@"}"#)
                .unwrap();
        assert_eq!(waiting.status, StepStatus::Waiting);
        let json = serde_json::to_value(ToolStep { status: StepStatus::Rejected, ..ToolStep::default() }).unwrap();
        assert_eq!(json["status"], "rejected");
        assert!(json.get("diff").is_none() && json.get("files").is_none());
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

    #[test]
    fn the_last_summary_replaces_the_messages_it_covers() {
        let mut t = Thread::new(None, None);
        let json = serde_json::to_value(&t).unwrap();
        assert!(json.get("compactions").is_none() && json.get("compacting").is_none());
        assert_eq!(serde_json::from_value::<Thread>(json).unwrap(), t, "threads saved before this load");

        for text in ["q1", "q2", "q3"] {
            t.messages.push(Message::user(text));
        }
        assert_eq!(t.live(), (None, &t.messages[..]));

        let summary = |through: &str, summary: &str| Compaction {
            id: new_id(),
            through: through.into(),
            summary: summary.into(),
            model: ModelRef { endpoint_id: "e".into(), model: "m".into() },
            auto: true,
            tokens_before: 900,
            tokens_after: 100,
            created_at: 1,
        };
        t.compactions.push(summary(&t.messages[0].id, "first"));
        t.compactions.push(summary(&t.messages[1].id, "second"));
        let (last, messages) = t.live();
        assert_eq!(last.unwrap().summary, "second");
        assert_eq!(messages, &t.messages[2..]);
        assert_eq!(serde_json::from_value::<Thread>(serde_json::to_value(&t).unwrap()).unwrap(), t);

        t.compactions.push(summary("gone", "lost"));
        assert_eq!(t.live().0.unwrap().summary, "second", "a summary that can't be placed is skipped");
    }

    #[test]
    fn a_worktree_is_saved_only_when_there_is_one() {
        let mut t = Thread::new(None, None);
        let json = serde_json::to_value(&t).unwrap();
        assert!(json.get("worktree").is_none());
        assert!(serde_json::to_value(t.summary()).unwrap().get("worktree").is_none());
        let old: Thread = serde_json::from_value(json).unwrap();
        assert_eq!(old.worktree, None, "threads saved before worktrees load");

        let root = std::env::temp_dir().join("wt");
        t.worktree = Some(Worktree {
            path: root.clone(),
            branch: "djinio/fix-abc123".into(),
            base_branch: "main".into(),
            base_commit: "0123abcd".into(),
            subdir: String::new(),
            created_at: 1,
        });
        let json = serde_json::to_value(&t).unwrap();
        assert_eq!(json["worktree"]["baseBranch"], "main");
        assert_eq!(json["worktree"]["baseCommit"], "0123abcd");
        assert!(json["worktree"].get("subdir").is_none());
        assert_eq!(serde_json::to_value(t.summary()).unwrap()["worktree"]["branch"], "djinio/fix-abc123");
        assert_eq!(serde_json::from_value::<Thread>(json).unwrap(), t);

        let mut worktree = t.worktree.unwrap();
        assert_eq!(worktree.project_dir(), root);
        worktree.subdir = "apps/web".into();
        assert_eq!(worktree.project_dir(), root.join("apps").join("web"));
    }
}
