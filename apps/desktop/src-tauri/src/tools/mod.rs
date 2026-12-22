//! The tools the model can call while it answers, grouped in sets the user turns
//! on for each message (the web, the project's files, sub-agents).
//!
//! Each set lives in its own module, which offers:
//! - `specs()`: its tools, as the model sees them;
//! - `handles(name)`: whether a call is one of its tools;
//! - `input(call)`: what the step shows while the call runs (a query, an address…);
//! - `run(toolbox, call, step)`: runs the call, adds what it found to the step, and
//!   returns the text for the model, or an error the model reads too.
//!
//! Each call becomes a [`ToolStep`] in the answer. A call to a tool of a set that is
//! off is refused, even if the model names it anyway.
//!
//! Calls that change the project (`edit_file`, `write_file`) don't go through `run`:
//! [`propose`] checks them and makes their diff, the runner waits for the user if it has to,
//! then [`conclude`] makes the change, or not. Commands go the same way: [`propose_command`],
//! then [`run_command`] or [`refuse_command`]. The commands that go on in the background, and the
//! sub-agents, which are threads of their own, belong to the app (see `background.rs` and
//! `agents.rs` at its root).

pub mod agents;
pub mod background;
pub mod command;
mod danger;
pub mod documents;
pub mod files;
pub mod versions;
pub mod web;

use std::path::PathBuf;

use djinio_core::{StepStatus, ToolStep};
use djinio_i18n::tr;
use djinio_inference::{ToolCall, ToolSpec};
use djinio_knowledge::Knowledge;
use djinio_web::{SearchSource, Web};
use serde::de::DeserializeOwned;
use tokio::sync::Notify;

/// The tool sets offered in one answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Toolsets {
    /// `web_search` and `fetch_url`.
    pub web: bool,
    /// `list_files`, `search_files`, `read_file`, `edit_file` and `write_file`, on the
    /// thread's project folder.
    pub files: bool,
    /// Plan mode: the files can be read, not changed.
    pub read_only: bool,
    /// `run_command`, in the same folder, with `read_output` and `stop_command`: with the files,
    /// except in Plan mode.
    pub commands: bool,
    /// `run_agents`.
    pub agents: bool,
    /// `software_versions`, offline: on whenever the table is installed and allowed in Settings.
    pub versions: bool,
    /// `read_document`: on when a document joined to the conversation is not all in it.
    pub documents: bool,
}

impl Toolsets {
    /// Whether the user turned on a set for this message (the versions table needs no toggle).
    pub fn chosen(self) -> bool {
        self.web || self.files || self.agents
    }

    /// The tools offered to the model.
    pub fn specs(self) -> Vec<ToolSpec> {
        let mut specs = Vec::new();
        if self.web {
            specs.extend(web::specs());
        }
        if self.files {
            specs.extend(files::specs().into_iter().filter(|spec| !(self.read_only && files::is_change(&spec.name))));
        }
        if self.commands {
            specs.extend(command::specs());
            specs.extend(background::specs());
        }
        if self.documents {
            specs.extend(documents::specs());
        }
        if self.versions {
            specs.extend(versions::specs());
        }
        if self.agents {
            specs.extend(agents::specs());
        }
        specs
    }
}

/// What the app needs to run the calls of one answer.
pub struct Toolbox<'a> {
    /// The sets offered: calls to any other tool are refused.
    pub sets: Toolsets,
    pub web: &'a Web,
    pub source: SearchSource,
    /// The most text one page may add to the conversation, sized to the model's context.
    pub page_chars: usize,
    /// The folder the file tools work in, when they are on.
    pub files_root: Option<PathBuf>,
    /// The files that may hold secrets can be read and changed too: Full access.
    pub open_secrets: bool,
    /// The PDFs joined to the conversation, the latest first.
    pub documents: Vec<crate::documents::Kept>,
    /// The software versions table, read by `software_versions`.
    pub knowledge: &'a Knowledge,
}

/// The step shown while a call runs, before its result is known.
pub fn start(call: &ToolCall) -> ToolStep {
    let input = if web::handles(&call.name) {
        web::input(call)
    } else if files::handles(&call.name) {
        files::input(call)
    } else if versions::handles(&call.name) {
        versions::input(call)
    } else if documents::handles(&call.name) {
        documents::input(call)
    } else if command::handles(&call.name) {
        command::input(call)
    } else {
        None
    };
    ToolStep {
        id: call.id.clone(),
        tool: call.name.clone(),
        input: input.unwrap_or_default(),
        status: StepStatus::Running,
        ..ToolStep::default()
    }
}

/// Runs the call, completes its step and returns the text for the model.
pub async fn run(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> String {
    let sets = toolbox.sets;
    let result = if sets.web && web::handles(&call.name) {
        web::run(toolbox, call, step).await
    } else if sets.files && files::handles(&call.name) && !files::is_change(&call.name) {
        files::run(toolbox, call, step).await
    } else if sets.versions && versions::handles(&call.name) {
        versions::run(toolbox, call, step).await
    } else if sets.documents && documents::handles(&call.name) {
        documents::run(toolbox, call, step).await
    } else if sets.files
        && sets.read_only
        && (files::is_change(&call.name) || command::handles(&call.name) || background::is_one(&call.name))
    {
        Err(plan_only())
    } else {
        Err(unknown_tool(&call.name))
    };
    match result {
        Ok(text) => {
            step.status = StepStatus::Done;
            text
        }
        Err(error) => {
            step.status = StepStatus::Failed;
            step.error = Some(error.clone());
            // The model reads it too: it can try another query or another page.
            format!("Error: {error}")
        }
    }
}

/// Whether the call changes the project: it goes through [`propose`] and [`conclude`].
pub fn changes_project(sets: Toolsets, call: &ToolCall) -> bool {
    sets.files && !sets.read_only && files::is_change(&call.name)
}

/// Checks a change and puts its diff in the step, which then waits for the user. When the
/// change can't be made, the step fails and the error is the text for the model.
pub async fn propose(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<files::Change, String> {
    if !changes_project(toolbox.sets, call) {
        return Err(failed(step, unknown_tool(&call.name)));
    }
    match files::propose(toolbox, call, step).await {
        Ok(change) => {
            step.status = StepStatus::Waiting;
            Ok(change)
        }
        Err(error) => Err(failed(step, error)),
    }
}

/// Makes the change if the user accepted it, completes its step and returns the text for the model.
///
/// There is no await in here on purpose: once the file is written, nothing may stop the
/// answer before its step says so.
pub async fn conclude(change: files::Change, accepted: bool, step: &mut ToolStep) -> String {
    if !accepted {
        step.status = StepStatus::Rejected;
        return "The user rejected this change: the file was not modified. Don't make it another way; \
                ask them what they want instead if it isn't clear."
            .into();
    }
    match files::apply(&change) {
        Ok(text) => {
            step.status = StepStatus::Done;
            text
        }
        Err(error) => failed(step, error),
    }
}

/// Whether the call runs a command: it goes through [`propose_command`].
pub fn runs_command(sets: Toolsets, call: &ToolCall) -> bool {
    sets.commands && command::handles(&call.name)
}

/// Checks a command and completes its step, which then waits for the user. When it can't
/// run, the step fails and the error is the text for the model.
pub async fn propose_command(
    toolbox: &Toolbox<'_>,
    call: &ToolCall,
    step: &mut ToolStep,
) -> Result<command::Ready, String> {
    if !runs_command(toolbox.sets, call) {
        return Err(failed(step, unknown_tool(&call.name)));
    }
    match command::prepare(toolbox, call, step).await {
        Ok(ready) => {
            step.status = StepStatus::Waiting;
            Ok(ready)
        }
        Err(error) => Err(failed(step, error)),
    }
}

/// Runs a command the user accepted, and returns the text for the model, or the command when it
/// goes on in the background (see [`command::run`]). Whatever its exit code, a command that ran is
/// a step done.
pub async fn run_command(
    ready: &command::Ready,
    step: &mut ToolStep,
    to_background: Option<&Notify>,
    show: impl FnMut(&ToolStep),
) -> command::Outcome {
    step.status = StepStatus::Running;
    match command::run(ready, step, to_background, show).await {
        Ok(outcome) => {
            step.status = StepStatus::Done;
            outcome
        }
        Err(error) => command::Outcome::Ended(failed(step, error)),
    }
}

/// The user said no to a command: the text for the model.
pub fn refuse_command(step: &mut ToolStep) -> String {
    step.status = StepStatus::Rejected;
    "The user rejected this command: it did not run. Don't run it another way; ask them what they want instead if \
     it isn't clear."
        .into()
}

/// Marks the step failed; the model reads the error too.
pub(crate) fn failed(step: &mut ToolStep, error: String) -> String {
    step.status = StepStatus::Failed;
    let text = format!("Error: {error}");
    step.error = Some(error);
    text
}

/// Models sometimes call a tool they were not offered: here, one that Plan mode holds back.
fn plan_only() -> String {
    tr!(
        "Plan mode: nothing can be changed yet. Present your plan instead.",
        "Mode Plan : rien ne peut encore être modifié. Présentez plutôt votre plan.",
        "Modo Plan: todavía no se puede cambiar nada. Presenta tu plan.",
    )
}

fn unknown_tool(name: &str) -> String {
    tr!(
        "There is no tool named \"{name}\".",
        "Il n'y a pas d'outil nommé « {name} ».",
        "No hay ninguna herramienta llamada «{name}».",
    )
}

/// The arguments of a call, or an error the model can act on.
pub(crate) fn parse<T: DeserializeOwned>(arguments: &str) -> Result<T, String> {
    serde_json::from_str(arguments).map_err(|error| {
        // Which field is missing, or where the JSON breaks. Cut too: it may quote a value.
        let reason = shorten(&error.to_string());
        format!("{} ({reason})", invalid_arguments(arguments))
    })
}

/// The arguments are cut: they may hold a whole file, which would fill the model's context
/// and the step's error for nothing.
pub(crate) fn invalid_arguments(arguments: &str) -> String {
    let arguments = shorten(arguments);
    tr!(
        "The tool was called with arguments it doesn't understand: {arguments}",
        "L'outil a été appelé avec des arguments qu'il ne comprend pas : {arguments}",
        "La herramienta se llamó con argumentos que no entiende: {arguments}",
    )
}

/// The start of a text the model sent, long enough to recognize it.
fn shorten(text: &str) -> String {
    const MAX_CHARS: usize = 200;
    match text.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, arguments: &str) -> ToolCall {
        ToolCall { id: "call00000".into(), name: name.into(), arguments: arguments.into() }
    }

    #[test]
    fn steps_show_the_query_or_the_address() {
        assert_eq!(start(&call(web::WEB_SEARCH, r#"{"query":"rust 2026"}"#)).input, "rust 2026");
        assert_eq!(start(&call(web::FETCH_URL, r#"{"url":"https://example.org"}"#)).input, "https://example.org");
        let broken = start(&call(web::WEB_SEARCH, "{not json"));
        assert_eq!((broken.input.as_str(), broken.status), ("", StepStatus::Running));
    }

    #[test]
    fn only_the_sets_turned_on_are_offered() {
        assert!(Toolsets::default().specs().is_empty());
        assert!(!Toolsets::default().chosen());
        let web = Toolsets { web: true, ..Toolsets::default() };
        assert!(web.chosen());
        assert_eq!(web.specs().len(), web::specs().len());
        let both = Toolsets { web: true, files: true, ..Toolsets::default() };
        assert_eq!(both.specs().len(), web::specs().len() + files::specs().len());
        // Plan mode: the three tools that read, not the two that change.
        let plan: Vec<_> = Toolsets { files: true, read_only: true, ..Toolsets::default() }.specs();
        let names: Vec<_> = plan.iter().map(|spec| spec.name.as_str()).collect();
        assert_eq!(names, [files::LIST_FILES, files::SEARCH_FILES, files::READ_FILE]);
        let versions = Toolsets { versions: true, ..Toolsets::default() };
        assert!(!versions.chosen(), "offered without being asked for");
        assert_eq!(versions.specs().len(), 1);
    }

    #[test]
    fn calls_to_tools_that_are_off_are_refused() {
        let client = Web::new("Djinio-tests").unwrap();
        let knowledge = Knowledge::open(std::env::temp_dir().join("djinio-tools-no-knowledge"), "Djinio-tests").unwrap();
        let toolbox = Toolbox {
            sets: Toolsets::default(),
            web: &client,
            source: SearchSource::BuiltIn,
            page_chars: 1_000,
            files_root: None,
            documents: Vec::new(),
            open_secrets: false,
            knowledge: &knowledge,
        };
        let call = call(web::FETCH_URL, r#"{"url":"https://example.org"}"#);
        let mut step = start(&call);
        let text = tauri::async_runtime::block_on(run(&toolbox, &call, &mut step));
        assert!(text.starts_with("Error: "), "{text}");
        assert_eq!(step.status, StepStatus::Failed);
    }

    #[test]
    fn wrong_arguments_are_cut_and_explained() {
        #[derive(Debug, serde::Deserialize)]
        struct Args {
            #[allow(dead_code)] // only its absence matters
            content: String,
        }
        let long = "é".repeat(20_000);
        let error = parse::<Args>(&format!(r#"{{"path":"a.py","text":"{long}"}}"#)).unwrap_err();
        assert!(error.contains(r#"{"path":"a.py","text":"éé"#), "{error}");
        assert!(error.contains("missing field `content`"), "{error}");
        assert!(error.chars().count() < 600, "{}", error.chars().count());
        // The JSON stopped halfway (the model ran out of tokens).
        assert!(parse::<Args>(r#"{"content":"abc"#).unwrap_err().contains("EOF"));
        // serde quotes a value of the wrong type in full: cut as well.
        let error = parse::<Args>(&format!("\"{long}\"")).unwrap_err();
        assert!(error.chars().count() < 600, "{}", error.chars().count());
        assert_eq!(shorten("short"), "short");
    }

    #[test]
    fn an_accepted_change_can_t_be_stopped_halfway() {
        use std::{
            pin::pin,
            task::{Context, Poll, Waker},
        };

        let dir = std::env::temp_dir().join(format!("djinio-tools-{}", djinio_core::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let client = Web::new("Djinio-tests").unwrap();
        let knowledge = Knowledge::open(std::env::temp_dir().join("djinio-tools-no-knowledge"), "Djinio-tests").unwrap();
        let toolbox = Toolbox {
            sets: Toolsets { files: true, ..Toolsets::default() },
            web: &client,
            source: SearchSource::BuiltIn,
            page_chars: 1_000,
            files_root: Some(dir.clone()),
            documents: Vec::new(),
            open_secrets: false,
            knowledge: &knowledge,
        };
        let create = call(files::WRITE_FILE, r#"{"path":"new.txt","content":"hello"}"#);
        let mut step = start(&create);
        let change = tauri::async_runtime::block_on(propose(&toolbox, &create, &mut step)).unwrap();
        // Stopping the answer drops the work where it awaits: here it must not await at all.
        let made = pin!(conclude(change, true, &mut step)).poll(&mut Context::from_waker(Waker::noop()));
        assert!(matches!(made, Poll::Ready(text) if text.starts_with("Created new.txt")));
        assert_eq!(step.status, StepStatus::Done);
        assert_eq!(std::fs::read_to_string(dir.join("new.txt")).unwrap(), "hello");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn changes_wait_for_the_user_then_are_made_or_not() {
        use tauri::async_runtime::block_on;

        let dir = std::env::temp_dir().join(format!("djinio-tools-{}", djinio_core::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        let client = Web::new("Djinio-tests").unwrap();
        let knowledge = Knowledge::open(std::env::temp_dir().join("djinio-tools-no-knowledge"), "Djinio-tests").unwrap();
        let toolbox = |files| Toolbox {
            sets: Toolsets { files, ..Toolsets::default() },
            web: &client,
            source: SearchSource::BuiltIn,
            page_chars: 1_000,
            files_root: Some(dir.clone()),
            documents: Vec::new(),
            open_secrets: false,
            knowledge: &knowledge,
        };
        let on = toolbox(true);
        let edit = call(files::EDIT_FILE, r#"{"path":"a.txt","old_text":"one","new_text":"two"}"#);

        // Rejected: nothing written, and the model is told.
        assert!(changes_project(on.sets, &edit));
        let mut step = start(&edit);
        assert_eq!(step.input, "a.txt");
        let change = block_on(propose(&on, &edit, &mut step)).unwrap();
        assert_eq!(step.status, StepStatus::Waiting);
        assert!(step.diff.as_deref().is_some_and(|diff| diff.contains("-one\n+two")), "{:?}", step.diff);
        let text = block_on(conclude(change, false, &mut step));
        assert!(text.contains("rejected"), "{text}");
        assert_eq!(step.status, StepStatus::Rejected);
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "one\n");

        // Accepted: written.
        let mut step = start(&edit);
        let change = block_on(propose(&on, &edit, &mut step)).unwrap();
        assert_eq!(block_on(conclude(change, true, &mut step)), "Edited a.txt: replaced 1 line(s) with 1.");
        assert_eq!(step.status, StepStatus::Done);
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "two\n");

        // A change can't be run without being proposed, nor proposed with the files off.
        let mut step = start(&edit);
        assert!(block_on(run(&on, &edit, &mut step)).starts_with("Error: "));
        let mut step = start(&edit);
        assert!(block_on(propose(&toolbox(false), &edit, &mut step)).is_err());
        assert_eq!(step.status, StepStatus::Failed);

        // Nor in Plan mode, whatever the way in: the model is told to present its plan.
        let plan = Toolbox { sets: Toolsets { read_only: true, ..on.sets }, ..toolbox(true) };
        assert!(!changes_project(plan.sets, &edit));
        let mut step = start(&edit);
        let text = block_on(run(&plan, &edit, &mut step));
        assert!(text.starts_with("Error: ") && text.contains("lan"), "{text}");
        assert!(block_on(propose(&plan, &edit, &mut start(&edit))).is_err());
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "two\n");

        // Reading runs at once and says what it saw.
        let read = call(files::READ_FILE, r#"{"path":"a.txt"}"#);
        let mut step = start(&read);
        assert_eq!(block_on(run(&on, &read, &mut step)), "     1→two");
        assert_eq!((step.status, step.files.map(|facts| facts.count)), (StepStatus::Done, Some(1)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

