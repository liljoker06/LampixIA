//! Runs one answer in the background and reports it to the UI.
//!
//! With the web on, an answer can take several rounds: the model asks for a
//! search or a page, the app runs it and sends the result back, and the model
//! goes on, until it answers without asking for anything (or after
//! [`max_rounds`] rounds, when it must answer with what it has).
//!
//! Unless the mode the user chose lets it through, a change to the project's files or a
//! command waits for them: the step shows it, and the answer goes on once they accept or
//! reject it (see `approvals.rs`). The commands they allowed in the project never wait.
//!
//! An answer may start sub-agents: other threads, run by this same module, whose reports it
//! waits for (see `agents.rs`).
//!
//! A conversation that fills the model's context is compacted first, and the oldest
//! results of the tools give way when they fill it during the answer (see `compact.rs`).

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use djinio_core::{Attachment, Mode, Role, StepStatus, Thread, ThreadStatus, ToolStep};
use djinio_i18n::{pick, tr};
use djinio_inference::{ChatEvent, ChatMessage, ChatOptions, ChatPicture, ChatRole, Endpoint, ToolCall};
use tauri::{AppHandle, Manager};
use tokio::sync::{Notify, oneshot};

use crate::{
    agents::{self, Report},
    approvals::{Act, Consent, Decision, Stakes},
    background::{self, Owner},
    compact,
    documents::{self, Told},
    events::{self, ThreadEvent},
    knowledge::KnowledgeState,
    models,
    modes::Effort,
    pictures,
    state::AppState,
    tools::{self, Toolbox, Toolsets, command::Outcome as CommandOutcome, files},
    web,
};

const FLUSH_EVERY: Duration = Duration::from_millis(50);

/// Rounds of tool calls in one answer (llama.cpp makes one call per round). Small
/// models sometimes loop: after this, they get no tools and are told to answer.
/// Working on files takes many more calls than looking something up.
fn max_rounds(tools: Toolsets) -> usize {
    match tools {
        // Running the tests, fixing, running them again.
        Toolsets { commands: true, .. } => 40,
        Toolsets { files: true, .. } => 24,
        _ => 8,
    }
}

/// Sent (not shown) when the tools are taken away: without it, some models keep
/// thinking about what they would search next and never write the answer.
const ANSWER_NOW: &str = "You have used all the tool calls for this answer. Do not call any tool: \
                          answer the question now with what you found, and say what you could not check.";

pub struct Run {
    pub thread_id: String,
    pub message_id: String,
    pub endpoint: Endpoint,
    pub model: String,
    pub history: Vec<ChatMessage>,
    /// The tool sets the model gets.
    pub tools: Toolsets,
    /// The system prompt without the tools, for a model that turns out not to support them.
    pub offline_system: String,
    /// The folder the file tools work in, when they are on.
    pub files_root: Option<PathBuf>,
    /// The PDFs joined to the conversation, for `read_document`.
    pub documents: Vec<documents::Kept>,
    /// What the model may do there, and when it asks first, as the answer started: the user
    /// may change it meanwhile (see [`Consent::mode`]).
    pub mode: Mode,
    /// The user's thread at the top: this one, or the one a sub-agent works for.
    pub root: String,
    /// How hard a reasoning model thinks first.
    pub effort: Effort,
    /// Whether to compact the conversation when it fills the context.
    pub auto_compact: bool,
    /// Who waits for the end of this answer, when it is a sub-agent's.
    pub report: Option<oneshot::Sender<Report>>,
}

/// The answer as it is built.
#[derive(Default)]
struct Answer {
    content: String,
    /// Where the text of the last round starts in `content`.
    last: usize,
    reasoning: String,
    steps: Vec<ToolStep>,
    notice: Option<String>,
    /// A plan the user can have carried out (see [`djinio_core::Message::plan`]).
    plan: bool,
}

impl Answer {
    /// Tells the user something about this answer, besides what it already told.
    fn note(&mut self, text: String) {
        match &mut self.notice {
            Some(notice) if notice.contains(&text) => {}
            Some(notice) => {
                notice.push(' ');
                notice.push_str(&text);
            }
            None => self.notice = Some(text),
        }
    }
}

enum Outcome {
    Done,
    Stopped,
    Failed(String),
}

/// The note shown when the model cannot use tools.
pub fn no_tools_notice() -> String {
    tr!(
        "This model can't use tools, so it answered without them (no web, no project files).",
        "Ce modèle ne sait pas utiliser d'outils : il a répondu sans (ni web, ni fichiers du projet).",
        "Este modelo no sabe usar herramientas, así que respondió sin ellas (sin web ni archivos del proyecto).",
    )
}

fn blind_notice() -> String {
    tr!(
        "This model can't read pictures, so it answered without them.",
        "Ce modèle ne sait pas lire les images : il a répondu sans les voir.",
        "Este modelo no sabe leer imágenes, así que respondió sin verlas.",
    )
}

pub fn already_running() -> &'static str {
    pick(
        "An answer is already in progress in this conversation.",
        "Une réponse est déjà en cours dans cette conversation.",
        "Ya hay una respuesta en curso en esta conversación.",
    )
}

fn dropped_results_notice() -> String {
    tr!(
        "This answer filled the model's context: its oldest searches and reads were removed to make room.",
        "Cette réponse a rempli le contexte du modèle : ses recherches et lectures les plus anciennes ont été retirées.",
        "Esta respuesta llenó el contexto del modelo: se quitaron sus búsquedas y lecturas más antiguas.",
    )
}

fn too_long() -> String {
    tr!(
        "This conversation no longer fits in the model's context. Compact it with /compact, or load the model with a longer context.",
        "Cette conversation ne tient plus dans le contexte du modèle. Compactez-la avec /compact, ou chargez le modèle avec un contexte plus long.",
        "Esta conversación ya no cabe en el contexto del modelo. Compáctala con /compact, o carga el modelo con un contexto más largo.",
    )
}

/// How much text one page may add to the conversation: about a third of the model's
/// context (a token is ~3.5 characters), within sensible bounds. Unknown context
/// (a server that doesn't say): a size that fits the usual 8k-token default.
pub fn page_chars(context_tokens: Option<u32>) -> usize {
    context_tokens.map_or(8_000, |tokens| (tokens as usize * 7 / 6).clamp(2_000, 24_000))
}

pub fn spawn(app: AppHandle, run: Run, cancel: Arc<Notify>, notice: Option<String>) {
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        let mut answer = Answer { notice, plan: run.tools.files && run.tools.read_only, ..Answer::default() };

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

        finish(&app, run, answer, outcome, started.elapsed());
    });
}

async fn converse(app: &AppHandle, run: &Run, answer: &mut Answer) -> Result<(), String> {
    let state = app.state::<AppState>();
    let http = state.http.clone();
    let mut specs = run.tools.specs();
    let mut messages = run.history.clone();
    let known = || state.known_context(&run.endpoint.id, &run.model);
    let mut blind =
        has_pictures(&messages) && models::sees(&state, &run.endpoint, &run.model).await == Some(false);
    if blind {
        go_on_without_pictures(&mut messages, answer);
    }

    let needed = known().tokens(compact::size(&messages, &specs));
    let window = compact::window(&state, &run.endpoint, &run.model, needed).await;
    if run.auto_compact && window.is_some_and(|window| needed > compact::limit(window)) {
        match make_room(app, run, window).await {
            Ok(Some(history)) => {
                messages = history;
                if blind {
                    take_pictures_away(&mut messages);
                }
            }
            Ok(None) => {}
            // The answer matters more: the server may still take the whole conversation.
            Err(error) => answer.notice = Some(compact::failed(&error)),
        }
    }

    let knowledge = app.state::<KnowledgeState>();
    let mut toolbox = Toolbox {
        sets: run.tools,
        web: &state.web,
        source: web::load(&state.data_dir).search_source(),
        page_chars: page_chars(window),
        files_root: run.files_root.clone(),
        documents: run.documents.clone(),
        open_secrets: false,
        knowledge: &knowledge.data,
    };
    let consent = Consent::new(&state.approvals, &run.thread_id, &run.root, run.mode);
    let mut last_flush = Instant::now();
    let mut round = 0;
    let max_rounds = max_rounds(run.tools);
    let mut used_ids = HashSet::new();
    // The model is out of tool calls: too many rounds, or no room left for a result.
    let mut last_round = false;
    let mut told_to_answer = false;
    let mut shortened = false;
    let mut asked_to_read = false;
    let mut holes = 0;

    loop {
        if round > 0 && !last_round && let Some(limit) = window.map(compact::limit) {
            if compact::drop_old_results(&mut messages, &specs, known(), limit) {
                answer.notice.get_or_insert_with(dropped_results_notice);
            }
            last_round = known().tokens(compact::size(&messages, &specs)) > limit;
        }
        last_round |= round >= max_rounds;
        let offered: &[_] = if last_round { &[] } else { &specs };
        if last_round && !specs.is_empty() && !told_to_answer {
            told_to_answer = true;
            messages.push(ChatMessage::user(ANSWER_NOW));
        }
        let before = answer.content.len();
        answer.last = before;
        let used = known().tokens(compact::size(&messages, offered));
        let thinking = run.effort.thinking(window.map(|window| window.saturating_sub(used)));
        let options = ChatOptions { tools: offered, thinking, max_tokens: None };
        let result = djinio_inference::chat_stream_with(
            &http,
            &run.endpoint,
            &run.model,
            &messages,
            &options,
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
            // Once a tool has run, the model does support them: that error is about something else.
            Err(djinio_inference::Error::ToolsUnsupported(_)) if !offered.is_empty() && answer.steps.is_empty() => {
                state.forget_tools(&run.endpoint.id, &run.model);
                specs.clear();
                if let Some(system) = messages.first_mut().filter(|m| m.role == ChatRole::System) {
                    system.content.clone_from(&run.offline_system);
                }
                answer.plan = false; // It could not read the project, nor change it afterwards.
                // Only the sets the user asked for are worth a note (not the versions table).
                if run.tools.chosen() {
                    answer.note(no_tools_notice());
                }
                progress(app, run, answer);
                continue;
            }
            Err(djinio_inference::Error::PicturesUnsupported(_)) if !blind => {
                blind = true;
                state.forget_sight(&run.endpoint.id, &run.model);
                go_on_without_pictures(&mut messages, answer);
                progress(app, run, answer);
                continue;
            }
            // Longer than we thought, or than the server told: make room once, and ask again.
            Err(error) if error.is_too_long() => {
                if !std::mem::replace(&mut shortened, true) {
                    if compact::drop_old_results(&mut messages, &specs, known(), 0) {
                        answer.notice.get_or_insert_with(dropped_results_notice);
                        continue;
                    }
                    if round == 0
                        && run.auto_compact
                        && let Ok(Some(history)) = make_room(app, run, window).await
                    {
                        messages = history;
                        if blind {
                            take_pictures_away(&mut messages);
                        }
                        continue;
                    }
                }
                return Err(too_long());
            }
            Err(error) => return Err(error.to_string()),
        };
        if let Some(usage) = outcome.usage {
            let size = compact::size(&messages, offered);
            state.learn_context(&run.endpoint.id, &run.model, |known| known.learn(size, usage));
        }
        // Calls the model was not offered (a server parsing them anyway) end the answer too.
        if outcome.tool_calls.is_empty() || specs.is_empty() || last_round {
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
            toolbox.open_secrets = consent.mode() == Mode::FullAccess;
            let change = tools::changes_project(run.tools, call);
            // Small models write a document about files they never opened, with "[content of a.md]"
            // in it. Asked once, before the user sees anything: the step goes, it did nothing.
            let read = answer.steps.iter().any(|step| step.tool == files::READ_FILE) || !run.documents.is_empty();
            if change && !read && files::makes_pdf(call) && !std::mem::replace(&mut asked_to_read, true) {
                answer.steps.pop();
                messages.push(ChatMessage::tool(call.id.clone(), files::read_first(&toolbox)));
                continue;
            }
            // Or with the holes of a template. Past two tries, the user decides.
            if holes < 2 && let Some(error) = files::hollow_pdf(call) {
                holes += 1;
                answer.steps.pop();
                messages.push(ChatMessage::tool(call.id.clone(), error));
                continue;
            }
            let result = if change {
                match tools::propose(&toolbox, call, &mut step).await {
                    Ok(proposed) => {
                        let stakes = if proposed.risk.is_some() { Stakes::Risky } else { Stakes::Ordinary };
                        if consent.mode() == Mode::Auto {
                            step.reason = proposed.risk.map(files::Risk::reason);
                        }
                        let show = || show_change(app, run, answer, &step);
                        let decision = consent.decide(&step.id, Act::Change(stakes), show).await;
                        tools::conclude(proposed, decision.accepts(), &mut step).await
                    }
                    Err(error) => error,
                }
            } else if tools::runs_command(run.tools, call) {
                run_command(app, run, &toolbox, &consent, call, answer, &mut step).await
            } else if tools::background::handles(run.tools, call) {
                let show = |step: &ToolStep| show_step(app, run, answer, step);
                background::run(app, run, call, toolbox.page_chars, &mut step, show).await
            } else if tools::agents::handles(run.tools, call) {
                let show = |step: &ToolStep| show_step(app, run, answer, step);
                agents::run(app, run, call, &mut step, window, toolbox.page_chars, show).await
            } else {
                tools::run(&toolbox, call, &mut step).await
            };
            if let Some(last) = answer.steps.last_mut() {
                *last = step;
            }
            progress(app, run, answer);
            if change {
                // The thread no longer needs the user.
                send_summary(app, run);
            }
            messages.push(ChatMessage::tool(call.id.clone(), result));
        }
        let working: HashSet<_> = state.runs().keys().cloned().collect();
        let owner = Owner { root: &run.root, starter: &run.thread_id };
        if let Some(news) = state.background.news(&background::teller(app), &owner, &working)
            && let Some(result) = messages.last_mut()
        {
            result.content.push_str("\n\n");
            result.content.push_str(&news);
        }
        // Keep the text of each round apart in the answer.
        if answer.content.len() > before && !answer.content.ends_with("\n\n") {
            answer.content.push_str("\n\n");
        }
        round += 1;
    }
}

/// Runs a command once the user accepts it, or at once when their mode lets it through or they
/// allowed it in this project.
async fn run_command(
    app: &AppHandle,
    run: &Run,
    toolbox: &Toolbox<'_>,
    consent: &Consent<'_>,
    call: &ToolCall,
    answer: &mut Answer,
    step: &mut ToolStep,
) -> String {
    let ready = match tools::propose_command(toolbox, call, step).await {
        Ok(ready) => ready,
        Err(error) => return error,
    };
    let state = app.state::<AppState>();
    let owner = Owner { root: &run.root, starter: &run.thread_id };
    if let Some((id, text)) = state.background.twin(&owner, &ready.allowed, toolbox.page_chars) {
        goes_on(step, id);
        step.status = StepStatus::Done;
        return text;
    }
    let may_go_on = state.background.has_room(&run.root);
    if ready.background && !may_go_on {
        return tools::failed(step, background::too_many());
    }
    let project = state.store().thread(&run.thread_id).ok().and_then(|thread| thread.project_id.clone());
    let project = project.filter(|_| ready.stakes() == Stakes::Ordinary);
    let allowed = project
        .as_deref()
        .and_then(|id| state.store().project(id).map(|project| project.allowed_commands.contains(&ready.allowed)))
        .unwrap_or(false);
    if let Some(command) = &mut step.command {
        command.allowed = allowed;
    }
    if !allowed {
        let show = || show_change(app, run, answer, step);
        let decision = consent.decide(&step.id, Act::Command(ready.stakes()), show).await;
        if !decision.accepts() {
            return tools::refuse_command(step);
        }
        if decision == Decision::Always
            && let Some(project) = project
        {
            let saved = state.store().allow_command(&project, ready.allowed.clone());
            if let Err(error) = saved {
                eprintln!("djinio: allowed command not saved: {error}");
            }
        }
    }
    // The thread no longer waits for the user.
    step.status = StepStatus::Running;
    show_change(app, run, answer, step);
    let foreground = state.background.foreground(&run.thread_id, &step.id);
    let to_background = may_go_on.then_some(&*foreground.wanted);
    let outcome = tools::run_command(&ready, step, to_background, |step| show_step(app, run, answer, step)).await;
    match outcome {
        CommandOutcome::Ended(text) => text,
        CommandOutcome::GoesOn(going) => {
            let tell = background::teller(app);
            let (id, text) = state.background.adopt(tell, &owner, ready.allowed, *going, toolbox.page_chars);
            goes_on(step, id);
            text
        }
    }
}

/// The step's command is in the background, under this id.
fn goes_on(step: &mut ToolStep, id: String) {
    if let Some(command) = &mut step.command {
        command.background = true;
        command.job = Some(id);
    }
}

/// Compacts the thread before its answer: the history to send instead, or `None` when
/// there is nothing to gain.
async fn make_room(app: &AppHandle, run: &Run, window: Option<u32>) -> Result<Option<Vec<ChatMessage>>, String> {
    let request = compact::Request {
        thread_id: &run.thread_id,
        endpoint: &run.endpoint,
        model: &run.model,
        auto: true,
        window,
        focus: None,
    };
    if !compact::compact(app, &request).await? {
        return Ok(None);
    }
    let state = app.state::<AppState>();
    let thread = state.store().thread(&run.thread_id).map_err(|error| error.to_string())?.clone();
    let system = run.history.first().map(|m| m.content.clone()).unwrap_or_default();
    let look = |picture: &Attachment| pictures::shown(&state.data_dir, &run.thread_id, picture);
    let told = documents::tell(&state.data_dir, &thread, window);
    Ok(Some(chat_history(system, &thread, &told, look)))
}

pub fn has_pictures(messages: &[ChatMessage]) -> bool {
    messages.iter().any(|message| !message.pictures.is_empty())
}

/// Tells the pictures in words, for a model that can't look at them.
pub fn take_pictures_away(messages: &mut [ChatMessage]) {
    for message in messages.iter_mut().filter(|message| !message.pictures.is_empty()) {
        let told = match std::mem::take(&mut message.pictures).len() {
            1 => "[The user joined a picture here. You can't see it: say so if they ask about it.]".to_owned(),
            n => format!("[The user joined {n} pictures here. You can't see them: say so if they ask about them.]"),
        };
        let said = std::mem::replace(&mut message.content, told);
        add_words(message, &said);
    }
}

/// The user is told only when the pictures are in what they just asked: once is enough.
fn go_on_without_pictures(messages: &mut [ChatMessage], answer: &mut Answer) {
    if messages.iter().rfind(|m| m.role == ChatRole::User).is_some_and(|asked| !asked.pictures.is_empty()) {
        answer.note(blind_notice());
    }
    take_pictures_away(messages);
}

fn add_words(message: &mut ChatMessage, words: &str) {
    if !message.content.is_empty() && !words.is_empty() {
        message.content.push_str("\n\n");
    }
    message.content.push_str(words);
}

/// Gives each call an id no earlier call of this answer had. Servers that don't
/// name the calls get ids numbered from zero in each round, and a repeated id
/// would tie a result to the wrong call (in the history and in the UI). New ids
/// are nine letters and digits, which every chat template accepts.
pub fn with_unique_ids(calls: Vec<ToolCall>, used: &mut HashSet<String>, round: usize) -> Vec<ToolCall> {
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
pub fn echoed(calls: &[ToolCall]) -> Vec<ToolCall> {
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

/// Shows the last step as it stands.
fn show_step(app: &AppHandle, run: &Run, answer: &mut Answer, step: &ToolStep) {
    if let Some(last) = answer.steps.last_mut() {
        last.clone_from(step);
    }
    progress(app, run, answer);
}

/// Puts a change or a command in front of the user: its step waits, and the thread list
/// shows that the thread needs them (or no longer does, once they decided).
fn show_change(app: &AppHandle, run: &Run, answer: &mut Answer, step: &ToolStep) {
    show_step(app, run, answer, step);
    send_summary(app, run);
}

/// The thread as the list shows it, from the in-memory thread that `progress` keeps current.
/// Newer than the reply to `send_message`, which can reach the UI after this.
fn send_summary(app: &AppHandle, run: &Run) {
    let summary = app.state::<AppState>().store().thread_mut(&run.thread_id).ok().map(|thread| {
        thread.touch();
        thread.summary()
    });
    if let Some(thread) = summary {
        events::emit(app, ThreadEvent::Updated { thread });
    }
}

fn finish(app: &AppHandle, run: Run, answer: Answer, outcome: Outcome, elapsed: Duration) {
    let state = app.state::<AppState>();
    let report = Report {
        status: match outcome {
            Outcome::Done => ThreadStatus::Done,
            Outcome::Stopped => ThreadStatus::Stopped,
            Outcome::Failed(_) => ThreadStatus::Error,
        },
        // Its last words; all of them when it was cut before writing any.
        text: match answer.content.get(answer.last..).map(str::trim) {
            Some(last) if !last.is_empty() => last.to_owned(),
            _ => answer.content.trim().to_owned(),
        },
        error: match &outcome {
            Outcome::Failed(error) => Some(error.clone()),
            _ => None,
        },
    };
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
                m.plan = answer.plan;
                m.duration_ms = Some(elapsed.as_millis() as u64);
                m.error = error;
                m.clone()
            });
            thread.status = status;
            thread.compacting = false; // stopped while the summary was being written
            thread.touch();
            (message, thread.summary())
        });
        // `None`: the thread was deleted while the model was answering.
        if updated.is_some()
            && let Err(error) = store.save()
        {
            eprintln!("djinio: state not saved: {error}");
        }
        updated
    };
    if run.report.is_none() {
        state.approvals.end(&run.root);
    }
    state.runs().remove(&run.thread_id);

    if let Some((message, summary)) = updated {
        if let Some(message) = message {
            events::emit(app, ThreadEvent::MessageDone { thread_id: run.thread_id.clone(), message });
        }
        events::emit(app, ThreadEvent::Updated { thread: summary });
    }
    if let Some(waiting) = run.report {
        // Nobody waits any more when the answer that started this sub-agent was stopped.
        let _ = waiting.send(report);
    }
}

/// Turns the thread into the messages sent to the model.
///
/// The last summary goes first, instead of the messages it covers. Empty answers
/// (failed or stopped runs) are skipped, and consecutive messages with the same role
/// merged: several chat templates reject non-alternating roles. `look` gives the pictures
/// the user joined, `None` when one is no longer there.
pub fn chat_history(
    system: String,
    thread: &Thread,
    told: &Told,
    look: impl Fn(&Attachment) -> Option<ChatPicture>,
) -> Vec<ChatMessage> {
    let (compaction, messages) = thread.live();
    let mut history = vec![ChatMessage::system(system)];
    if let Some(compaction) = compaction {
        history.push(ChatMessage::user(compact::as_message(&compaction.summary)));
    }
    for message in messages {
        let mut words = told.words(message);
        let pictures: Vec<_> = message.attachments.iter().filter_map(&look).collect();
        if pictures.len() < message.attachments.len() {
            words = format!("[A picture the user joined here is no longer there.]\n\n{words}");
        }
        if words.is_empty() && pictures.is_empty() {
            continue;
        }
        let role = match message.role {
            Role::User => ChatRole::User,
            Role::Assistant => ChatRole::Assistant,
        };
        if history.last().is_none_or(|last| last.role != role) {
            history.push(match role {
                ChatRole::Assistant => ChatMessage::assistant(""),
                _ => ChatMessage::user(""),
            });
        }
        let last = history.last_mut().expect("just checked");
        add_words(last, &words);
        last.pictures.extend(pictures);
    }
    history
}

#[cfg(test)]
mod tests {
    use djinio_core::{Compaction, Message, ModelRef, Picture};

    use super::*;

    fn chat_history(system: String, thread: &Thread) -> Vec<ChatMessage> {
        super::chat_history(system, thread, &Told::default(), |picture| {
            (picture.file != "gone.png").then(|| ChatPicture { url: picture.file.as_str().into(), tokens: 64 })
        })
    }

    #[test]
    fn history_skips_empty_answers_and_keeps_roles_alternating() {
        let model = ModelRef { endpoint_id: "e".into(), model: "m".into() };
        let mut failed = Message::assistant(model.clone());
        failed.error = Some("boom".into());
        let mut answer = Message::assistant(model);
        answer.content = "answer".into();
        let mut thread = Thread::new(None, None);
        thread.messages = vec![Message::user("q1"), failed, Message::user("q2"), answer, Message::user("q3")];

        let history = chat_history("sys".into(), &thread);
        let roles: Vec<_> = history.iter().map(|m| m.role).collect();
        assert_eq!(
            roles,
            [ChatRole::System, ChatRole::User, ChatRole::Assistant, ChatRole::User]
        );
        assert_eq!(history[1].content, "q1\n\nq2");
        assert_eq!(history[3].content, "q3");
    }

    #[test]
    fn a_model_that_writes_is_told_of_the_pictures() {
        let model = ModelRef { endpoint_id: "djinio-images".into(), model: "m".into() };
        let picture = |n: u32| Picture { file: format!("a-{n}.png"), width: 8, height: 8, seed: n };
        let mut drawn = Message::assistant(model);
        drawn.pictures = vec![picture(1), picture(2)];
        let mut thread = Thread::new(None, None);
        thread.messages = vec![Message::user("a lighthouse"), drawn, Message::user("name it")];
        let history = chat_history("sys".into(), &thread);
        assert_eq!(history.len(), 4, "roles still alternate");
        assert!(history[2].content.contains("made 2 pictures"), "{}", history[2].content);
        assert_eq!(history[3].content, "name it");
    }

    #[test]
    fn pictures_go_with_their_message_and_leave_words_to_a_model_that_cannot_see() {
        let ask = |text: &str, files: &[&str]| {
            let attachment = |file: &&str| Attachment { file: (*file).into(), width: 8, height: 8 };
            Message { attachments: files.iter().map(attachment).collect(), ..Message::user(text) }
        };
        let mut answer = Message::assistant(ModelRef { endpoint_id: "e".into(), model: "m".into() });
        answer.content = "A cat.".into();
        let mut thread = Thread::new(None, None);
        // An answer that failed between two questions: they are sent as one.
        thread.messages = vec![ask("", &["a.png"]), ask("And?", &["b.png", "c.png"]), answer, ask("Now?", &["gone.png"])];

        let mut history = chat_history("sys".into(), &thread);
        let seen = |m: &ChatMessage| m.pictures.iter().map(|p| p.url.to_string()).collect::<Vec<_>>();
        assert_eq!((history[1].content.as_str(), seen(&history[1])), ("And?", vec!["a.png".into(), "b.png".into(), "c.png".into()]));
        assert_eq!(history[3].content, "[A picture the user joined here is no longer there.]\n\nNow?");
        assert!(has_pictures(&history));

        let mut answer = Answer::default();
        go_on_without_pictures(&mut history, &mut answer);
        assert!(!has_pictures(&history));
        assert!(history[1].content.contains("joined 3 pictures") && history[1].content.ends_with("\n\nAnd?"));
        assert_eq!(answer.notice, None, "the last question has no picture");

        thread.messages = vec![ask("", &["a.png"])];
        let mut history = chat_history("sys".into(), &thread);
        assert_eq!(history.len(), 2, "a picture alone is a question");
        go_on_without_pictures(&mut history, &mut answer);
        assert!(history[1].content.contains("You can't see it"));
        answer.note(blind_notice());
        assert_eq!(answer.notice, Some(blind_notice()), "told once");
        answer.note("More.".into());
        assert!(answer.notice.unwrap().ends_with(" More."));
    }

    #[test]
    fn a_summary_goes_with_the_first_message_it_leaves() {
        let model = ModelRef { endpoint_id: "e".into(), model: "m".into() };
        let mut answer = Message::assistant(model.clone());
        answer.content = "a1".into();
        let mut thread = Thread::new(None, None);
        thread.messages = vec![Message::user("q1"), answer, Message::user("q2")];
        thread.compactions.push(Compaction {
            id: "c".into(),
            through: thread.messages[1].id.clone(),
            summary: "They asked q-one.".into(),
            model,
            auto: true,
            tokens_before: 2,
            tokens_after: 1,
            created_at: 1,
        });
        let history = chat_history("sys".into(), &thread);
        let roles: Vec<_> = history.iter().map(|m| m.role).collect();
        assert_eq!(roles, [ChatRole::System, ChatRole::User], "roles still alternate");
        assert_eq!(history[0].content, "sys", "the summary has no authority over the model");
        assert!(history[1].content.contains("They asked q-one."), "{}", history[1].content);
        assert!(history[1].content.ends_with("\n\nq2") && !history[1].content.contains("q1"));
    }

    #[test]
    fn pages_take_about_a_third_of_the_context() {
        assert_eq!(page_chars(None), 8_000);
        assert_eq!(page_chars(Some(8_192)), 9_557);
        assert_eq!(page_chars(Some(512)), 2_000, "never too small to be useful");
        assert_eq!(page_chars(Some(131_072)), 24_000, "never more than a long page");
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
