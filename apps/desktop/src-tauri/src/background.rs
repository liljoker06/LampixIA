//! The commands that go on in the background: servers, watchers, long builds.
//!
//! One gets here when the model asks for it, when it turns out to be a server, when it passes
//! its time limit, or when the user sends it here (see `tools/command.rs`). It belongs to the
//! user's thread at the top, whichever sub-agent started it, and goes on once the answer is over:
//! until it ends, someone stops it, its thread is deleted or the app closes.
//!
//! The model is told when one ends: with the next result of its tools while it works; else the
//! app sends it a message of its own (`commands::background_report`), or tells it along with the
//! user's next one.

use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use djinio_core::{AllowedCommand, EndedCommand, StepStatus, ToolStep, new_id, now_ms};
use djinio_i18n::tr;
use djinio_inference::ToolCall;
use djinio_shell::{Event, Output, Running};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{Notify, watch};

use crate::{
    runner::Run,
    state::AppState,
    tools::{
        self,
        background::{Request, STOP_COMMAND, Which},
        command::{GoesOn, Why},
    },
};

pub const BACKGROUND_EVENT: &str = "djinio:background";

/// Commands at work for one thread. More would mean that the model lost count.
const MAX_RUNNING: usize = 8;
/// Commands that are over kept for one thread.
const KEEP_OVER: usize = 10;
/// The end of the output the UI gets.
const SHOWN_BYTES: usize = 8 * 1024;
/// How often the UI hears of a command that prints a lot.
const TELL_EVERY: Duration = Duration::from_millis(300);
/// The output that goes with the news of an end.
const NEWS_BYTES: usize = 1_500;
/// How long `read_output` waits for something new when the model didn't say.
const NEWS_WAIT: Duration = Duration::from_secs(5);
/// What a program prints in one go comes in several pieces.
const SETTLE: Duration = Duration::from_millis(250);
/// How long a stopped command may take to be gone.
const STOP_WAIT: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandState {
    Running,
    /// By itself, well or not.
    Ended,
    /// By the user or the model.
    Stopped,
}

/// A command as the UI shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundCommand {
    id: String,
    /// The user's thread it works for.
    thread_id: String,
    command: String,
    /// Relative to the project's root; empty: the root.
    folder: String,
    state: CommandState,
    exit_code: Option<i32>,
    started_at: u64,
    ended_at: Option<u64>,
    /// The end of what it printed.
    output: String,
    cut: bool,
    /// Where the server it started answers.
    address: Option<String>,
    /// The model knows that it is over.
    told: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Change {
    Changed { command: BackgroundCommand },
    Gone { id: String },
}

/// Who hears of the changes: the UI.
pub type Tell = Arc<dyn Fn(Change) + Send + Sync>;

pub fn teller(app: &AppHandle) -> Tell {
    let app = app.clone();
    Arc::new(move |change| {
        if let Err(error) = app.emit(BACKGROUND_EVENT, change) {
            eprintln!("djinio: background event not delivered: {error}");
        }
    })
}

struct Entry {
    id: String,
    /// How the model calls it, from 1 in each thread.
    number: u32,
    root: String,
    /// The thread that started it: `root`, or one of its sub-agents.
    starter: String,
    command: AllowedCommand,
    state: CommandState,
    by_user: bool,
    exit_code: Option<i32>,
    started_at: u64,
    ended_at: Option<u64>,
    output: Output,
    /// How many lines each thread has read.
    seen: HashMap<String, usize>,
    told: bool,
    stop: Arc<Notify>,
    /// Beats when it prints and when it ends.
    pulse: watch::Sender<()>,
}

impl Entry {
    fn shown(&self) -> BackgroundCommand {
        let (output, cut) = self.output.end(SHOWN_BYTES);
        BackgroundCommand {
            id: self.id.clone(),
            thread_id: self.root.clone(),
            command: self.command.command.clone(),
            folder: self.command.folder.clone(),
            state: self.state,
            exit_code: self.exit_code,
            started_at: self.started_at,
            ended_at: self.ended_at,
            output,
            cut,
            address: self.output.address().map(str::to_owned),
            told: self.told,
        }
    }

    fn runs(&self) -> bool {
        self.state == CommandState::Running
    }

    /// The command and how it stands, for the model.
    fn told_as(&self) -> String {
        let mut text = format!("{}: `{}`", self.number, self.command.command);
        if !self.command.folder.is_empty() {
            let _ = write!(text, " in {}", self.command.folder);
        }
        let time = time(self.ended_at.unwrap_or_else(now_ms).saturating_sub(self.started_at));
        let _ = match (self.state, self.exit_code) {
            (CommandState::Running, _) => write!(text, ", running for {time}"),
            (CommandState::Ended, Some(0)) => write!(text, ", ended with exit code 0 (success) after {time}"),
            (CommandState::Ended, Some(code)) => write!(text, ", ended with exit code {code} (a problem) after {time}"),
            (CommandState::Ended, None) => write!(text, ", ended by a signal after {time}"),
            (CommandState::Stopped, _) if self.by_user => {
                write!(text, ", stopped by the user after {time}: start it again only if they ask")
            }
            (CommandState::Stopped, _) => write!(text, ", stopped after {time}"),
        };
        if let Some(address) = self.output.address().filter(|_| self.runs()) {
            let _ = write!(text, ", at {address}");
        }
        text
    }

    /// What `reader` has not read yet, in `max` bytes: read from now on.
    fn unread(&mut self, reader: &str, max: usize) -> String {
        let seen = self.seen.insert(reader.to_owned(), self.output.lines()).unwrap_or(0);
        if seen == 0 { self.output.for_model(max) } else { self.output.since(seen, max) }
    }

    fn has_unread(&self, reader: &str) -> bool {
        self.output.lines() > self.seen.get(reader).copied().unwrap_or(0)
    }

    fn update(&mut self, change: impl FnOnce(&mut Self)) {
        change(self);
        self.pulse.send_replace(());
    }
}

/// "45 s", "3 min".
fn time(ms: u64) -> String {
    match ms / 1_000 {
        seconds if seconds < 120 => format!("{seconds} s"),
        seconds => format!("{} min", seconds / 60),
    }
}

/// A thread id and a step id.
type Key = (String, String);

#[derive(Default)]
struct Inner {
    entries: Vec<Entry>,
    /// The last number given in each thread.
    numbers: HashMap<String, u32>,
    /// The commands an answer still waits for, that the user can send here.
    foreground: HashMap<Key, Arc<Notify>>,
}

impl Inner {
    fn entry(&mut self, id: &str) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.id == id)
    }

    fn of<'a>(&'a self, root: &'a str) -> impl DoubleEndedIterator<Item = &'a Entry> {
        self.entries.iter().filter(move |entry| entry.root == root)
    }

    /// The command the model means, by its number or its text; the only one when it doesn't say.
    fn find<'a>(&'a self, root: &'a str, which: &Which) -> Option<&'a Entry> {
        match which {
            Which::Number(number) => self.of(root).find(|entry| entry.number == *number),
            Which::Text(text) => self.of(root).rev().find(|entry| entry.command.command == *text),
            Which::Unsaid => {
                let mut running = self.of(root).filter(|entry| entry.runs());
                match (running.next(), running.next()) {
                    (Some(only), None) => Some(only),
                    (None, _) => self.of(root).next_back(),
                    _ => None,
                }
            }
        }
    }

    /// Forgets the oldest commands that are over, those the model knows about.
    fn prune(&mut self, root: &str) -> Vec<String> {
        let over: Vec<_> = self.of(root).filter(|entry| !entry.runs() && entry.told).map(|entry| entry.id.clone()).collect();
        let gone = over[..over.len().saturating_sub(KEEP_OVER)].to_vec();
        self.entries.retain(|entry| !gone.contains(&entry.id));
        gone
    }
}

/// The thread's commands as its next answer starts.
#[derive(Default)]
pub struct Overview {
    /// A line for each one that runs, or whose end the model doesn't know.
    pub lines: Vec<String>,
    /// The ids of the latter, for [`Background::told`].
    pub over: Vec<String>,
}

/// Whose command it is.
pub struct Owner<'a> {
    /// The user's thread at the top.
    pub root: &'a str,
    /// The thread that started it.
    pub starter: &'a str,
}

#[derive(Clone, Default)]
pub struct Background(Arc<Mutex<Inner>>);

impl Background {
    /// A poisoned lock is recovered: the list itself is still consistent.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn list(&self) -> Vec<BackgroundCommand> {
        self.lock().entries.iter().map(Entry::shown).collect()
    }

    /// Whether this thread may have one more.
    pub fn has_room(&self, root: &str) -> bool {
        self.lock().of(root).filter(|entry| entry.runs()).count() < MAX_RUNNING
    }

    /// The same command already at work for this thread: its id, and what to tell the model.
    /// A second server would only take another port, and the model would lose track of them.
    pub fn twin(&self, owner: &Owner<'_>, command: &AllowedCommand, budget: usize) -> Option<(String, String)> {
        let mut inner = self.lock();
        let entry =
            inner.entries.iter_mut().find(|entry| entry.root == owner.root && entry.runs() && entry.command == *command)?;
        let mut text = format!(
            "This command already runs in the background, so it was not started again. It is command {}.",
            entry.told_as()
        );
        text.push_str(&printed(&entry.unread(owner.starter, budget)));
        let _ = write!(text, "\nTo start it afresh, end it first with stop_command.");
        Some((entry.id.clone(), text))
    }

    /// Takes over a command an answer started: its id, and what to tell the model.
    pub fn adopt(
        &self,
        tell: Tell,
        owner: &Owner<'_>,
        command: AllowedCommand,
        going: GoesOn,
        budget: usize,
    ) -> (String, String) {
        let GoesOn { running, output, why } = going;
        let elapsed = running.elapsed();
        let id = new_id();
        let stop = Arc::new(Notify::new());
        let (text, shown) = {
            let mut inner = self.lock();
            let number = inner.numbers.entry(owner.root.to_owned()).or_default();
            *number += 1;
            let mut entry = Entry {
                id: id.clone(),
                number: *number,
                root: owner.root.to_owned(),
                starter: owner.starter.to_owned(),
                command,
                state: CommandState::Running,
                by_user: false,
                exit_code: None,
                started_at: now_ms().saturating_sub(elapsed.as_millis() as u64),
                ended_at: None,
                output,
                seen: HashMap::new(),
                told: false,
                stop: stop.clone(),
                pulse: watch::Sender::new(()),
            };
            let number = entry.number;
            let mut text = match why {
                Why::Asked => format!("It runs in the background: it is command {number}."),
                Why::Server => {
                    format!("It is a server, which doesn't end by itself: it goes on in the background, as command {number}.")
                }
                Why::TimeLimit => format!(
                    "Still running after {} s: it goes on in the background, as command {number}.",
                    elapsed.as_secs()
                ),
                Why::User => format!("The user sent it to the background, where it goes on as command {number}."),
            };
            if let Some(address) = entry.output.address() {
                let _ = write!(text, " It answers at {address}.");
            }
            text.push_str(&printed(&entry.unread(owner.starter, budget)));
            text.push_str(
                "\nDon't start it again. You are told when it ends: don't wait for it, go on with the rest or answer \
                 the user.",
            );
            let shown = entry.shown();
            inner.entries.push(entry);
            (text, shown)
        };
        tell(Change::Changed { command: shown });
        tauri::async_runtime::spawn(self.clone().follow(tell, id.clone(), running, stop));
        (id, text)
    }

    /// Stays with a command until it is over.
    async fn follow(self, tell: Tell, id: String, mut running: Running, stop: Arc<Notify>) {
        let mut due: Option<Instant> = None;
        let (state, exit_code) = loop {
            tokio::select! {
                event = running.next() => match event {
                    Ok(Event::Printed(chunk)) => {
                        if let Some(entry) = self.lock().entry(&id) {
                            entry.update(|entry| entry.output.push(&chunk));
                        }
                        due.get_or_insert_with(|| Instant::now() + TELL_EVERY);
                    }
                    Ok(Event::Ended(ended)) => break (CommandState::Ended, ended.exit_code),
                    Err(error) => {
                        eprintln!("djinio: background command lost: {error}");
                        break (CommandState::Ended, None);
                    }
                },
                () = stop.notified() => {
                    running.end().await;
                    break (CommandState::Stopped, None);
                }
                () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now).into()), if due.is_some() => {
                    due = None;
                    self.show(&tell, &id);
                }
            }
        };
        let gone = {
            let mut inner = self.lock();
            // `None`: its thread was deleted.
            let Some(entry) = inner.entry(&id) else { return };
            entry.update(|entry| {
                entry.output.close();
                entry.state = state;
                entry.exit_code = exit_code;
                entry.ended_at = Some(now_ms());
            });
            let root = entry.root.clone();
            inner.prune(&root)
        };
        self.show(&tell, &id);
        gone.into_iter().for_each(|id| tell(Change::Gone { id }));
    }

    fn show(&self, tell: &Tell, id: &str) {
        let shown = self.lock().entry(id).map(|entry| entry.shown());
        if let Some(command) = shown {
            tell(Change::Changed { command });
        }
    }

    /// Ends a command, for the user or for the model (who then knows).
    pub fn stop(&self, id: &str, by_user: bool) {
        if let Some(entry) = self.lock().entry(id).filter(|entry| entry.runs()) {
            entry.by_user = by_user;
            entry.told |= !by_user;
            entry.stop.notify_one();
        }
    }

    /// Waits for a command to be over.
    async fn over(&self, id: &str, time: Duration) {
        self.wait(id, time, |entry| !entry.runs()).await;
    }

    /// Waits until `done`, or for `time` at most.
    async fn wait(&self, id: &str, time: Duration, done: impl Fn(&Entry) -> bool) {
        let Some(mut pulse) = self.lock().entry(id).map(|entry| entry.pulse.subscribe()) else { return };
        let deadline = tokio::time::Instant::now() + time;
        while self.lock().entry(id).is_some_and(|entry| !done(entry)) {
            match tokio::time::timeout_at(deadline, pulse.changed()).await {
                Ok(Ok(())) => {}
                _ => return,
            }
        }
    }

    /// Takes a command that is over off the list.
    pub fn forget(&self, tell: &Tell, id: &str) {
        let gone = {
            let mut inner = self.lock();
            let before = inner.entries.len();
            inner.entries.retain(|entry| entry.id != id || entry.runs());
            inner.entries.len() < before
        };
        if gone {
            tell(Change::Gone { id: id.to_owned() });
        }
    }

    /// Ends the commands of a thread and forgets them, once they let go of their folder.
    pub async fn close(&self, tell: &Tell, root: &str) {
        let ids: Vec<_> = self.lock().of(root).map(|entry| entry.id.clone()).collect();
        ids.iter().for_each(|id| self.stop(id, true));
        for id in &ids {
            self.over(id, STOP_WAIT).await;
        }
        {
            let mut inner = self.lock();
            inner.entries.retain(|entry| entry.root != root);
            inner.numbers.remove(root);
        }
        ids.into_iter().for_each(|id| tell(Change::Gone { id }));
    }

    /// What the model must know of the thread's commands as an answer starts.
    pub fn overview(&self, root: &str) -> Overview {
        let inner = self.lock();
        let mut overview = Overview::default();
        for entry in inner.of(root).filter(|entry| entry.runs() || !entry.told) {
            overview.lines.push(entry.told_as());
            if !entry.runs() {
                overview.over.push(entry.id.clone());
            }
        }
        overview
    }

    /// The model knows that these commands are over.
    pub fn told(&self, tell: &Tell, ids: &[String]) {
        for id in ids {
            let news = self.lock().entry(id).is_some_and(|entry| !std::mem::replace(&mut entry.told, true));
            if news {
                self.show(tell, id);
            }
        }
    }

    /// What ended since `reader` last heard of it, while it works: the commands it started, and
    /// for the thread at the top those of the sub-agents that are no longer in `working`.
    pub fn news(&self, tell: &Tell, owner: &Owner<'_>, working: &HashSet<String>) -> Option<String> {
        let mut text = String::new();
        let mut ids = Vec::new();
        for entry in self.lock().entries.iter_mut().filter(|entry| entry.root == owner.root) {
            let its_own = entry.starter == owner.starter;
            let left = owner.starter == owner.root && !working.contains(&entry.starter);
            if entry.runs() || entry.told || !(its_own || left) {
                continue;
            }
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            let _ = write!(text, "[News: background command {}.]", entry.told_as());
            text.push_str(&printed(&entry.unread(owner.starter, NEWS_BYTES)));
            ids.push(entry.id.clone());
        }
        self.told(tell, &ids);
        (!text.is_empty()).then_some(text)
    }

    /// The commands that ended by themselves and that the model doesn't know about, as a message
    /// for it: its content, and what the user sees instead.
    pub fn report(&self, root: &str) -> Option<(String, Vec<EndedCommand>)> {
        let mut text = String::from("[Automatic message from the app: the user did not write it.]");
        let mut ended = Vec::new();
        for entry in self.lock().entries.iter_mut() {
            if entry.root != root || entry.told || entry.state != CommandState::Ended {
                continue;
            }
            let _ = write!(text, "\n\nBackground command {}.", entry.told_as());
            text.push_str(&printed(&entry.unread(root, NEWS_BYTES)));
            ended.push(EndedCommand { command: entry.command.command.clone(), exit_code: entry.exit_code });
        }
        text.push_str(
            "\n\nGo on with what depended on it, if anything did. Otherwise tell the user how it ended, in a sentence \
             or two.",
        );
        (!ended.is_empty()).then_some((text, ended))
    }

    /// While it is kept, the user can send this step's command to the background.
    pub fn foreground(&self, thread_id: &str, step_id: &str) -> Foreground {
        let key = (thread_id.to_owned(), step_id.to_owned());
        let wanted = Arc::new(Notify::new());
        self.lock().foreground.insert(key.clone(), wanted.clone());
        Foreground { background: self.clone(), key, wanted }
    }
}

/// A command an answer waits for.
pub struct Foreground {
    background: Background,
    key: Key,
    /// The user wants it in the background.
    pub wanted: Arc<Notify>,
}

impl Drop for Foreground {
    fn drop(&mut self) {
        self.background.lock().foreground.remove(&self.key);
    }
}

/// What a command printed, after a sentence about it.
fn printed(text: &str) -> String {
    if text.is_empty() { " It printed nothing new.".into() } else { format!(" Output:\n{text}") }
}

pub fn too_many() -> String {
    tr!(
        "{MAX_RUNNING} commands already run in the background for this conversation: end one with stop_command first.",
        "{MAX_RUNNING} commandes tournent déjà en arrière-plan pour cette conversation : arrêtez-en une d'abord avec stop_command.",
        "Ya hay {MAX_RUNNING} comandos en segundo plano en esta conversación: detén uno primero con stop_command.",
    )
}

fn not_found() -> String {
    tr!(
        "There is no such command in the background.",
        "Il n'y a pas de telle commande en arrière-plan.",
        "No existe ese comando en segundo plano.",
    )
}

/// `read_output` and `stop_command`: completes the step and returns the text for the model.
/// `show` gets the step once it says which command it is about.
pub async fn run(
    app: &AppHandle,
    run: &Run,
    call: &ToolCall,
    budget: usize,
    step: &mut ToolStep,
    show: impl FnOnce(&ToolStep),
) -> String {
    let request = match Request::of(call) {
        Ok(request) => request,
        Err(error) => return tools::failed(step, error),
    };
    let state = app.state::<AppState>();
    let background = &state.background;
    let found = background.lock().find(&run.root, &request.which).map(|entry| {
        (entry.id.clone(), entry.command.command.clone(), entry.output.address().is_some(), entry.runs())
    });
    let Some((id, command, is_server, running)) = found else {
        let mut text = tools::failed(step, not_found());
        let lines = background.overview(&run.root).lines;
        text.push_str(if lines.is_empty() { " None is running." } else { " There are:\n" });
        text.push_str(&lines.join("\n"));
        return text;
    };
    step.input = command;
    show(step);
    let stops = call.name == STOP_COMMAND;
    if stops {
        background.stop(&id, false);
        background.over(&id, STOP_WAIT).await;
    } else {
        let reader = run.thread_id.as_str();
        match request.wait {
            // Until the end. A server has none: until it prints something then.
            Some(wait) if !is_server => background.over(&id, wait).await,
            wait => {
                let wait = wait.map_or(NEWS_WAIT, |wait| wait.min(6 * NEWS_WAIT));
                background.wait(&id, wait, |entry| !entry.runs() || entry.has_unread(reader)).await;
                if running {
                    tokio::time::sleep(SETTLE).await;
                }
            }
        }
    }
    let (text, over) = {
        let mut inner = background.lock();
        // Its thread was deleted meanwhile: nobody will read this.
        let Some(entry) = inner.entry(&id) else { return tools::failed(step, not_found()) };
        let mut text = match (stops, running) {
            (true, false) => format!("It was already over. Command {}.", entry.told_as()),
            _ => format!("Command {}.", entry.told_as()),
        };
        text.push_str(&printed(&entry.unread(&run.thread_id, budget)));
        (text, !entry.runs())
    };
    if over {
        background.told(&teller(app), &[id]);
    }
    step.status = StepStatus::Done;
    text
}

#[tauri::command]
pub fn background_list(state: State<'_, AppState>) -> Vec<BackgroundCommand> {
    state.background.list()
}

#[tauri::command]
pub fn background_stop(state: State<'_, AppState>, id: String) {
    state.background.stop(&id, true);
}

/// Takes a command that is over off the list.
#[tauri::command]
pub fn background_forget(app: AppHandle, state: State<'_, AppState>, id: String) {
    state.background.forget(&teller(&app), &id);
}

/// The user sends the command an answer waits for to the background: the answer goes on.
#[tauri::command]
pub fn background_send(state: State<'_, AppState>, thread_id: String, step_id: String) {
    if let Some(wanted) = state.background.lock().foreground.get(&(thread_id, step_id)) {
        wanted.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use tauri::async_runtime::block_on;

    use super::*;

    /// Prints two lines, then works for a long time.
    const SERVES: &str = if cfg!(windows) {
        "echo starting& echo http://localhost:4173/& ping -n 60 127.0.0.1 >nul"
    } else {
        "echo starting; echo http://localhost:4173/; sleep 60"
    };
    /// Ends with a problem in a second.
    const FAILS: &str =
        if cfg!(windows) { "ping -n 2 127.0.0.1 >nul& echo broken& exit 3" } else { "sleep 1; echo broken; exit 3" };

    fn recorder() -> (Tell, Arc<Mutex<Vec<Change>>>) {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let tell = heard.clone();
        (Arc::new(move |change| tell.lock().unwrap().push(change)), heard)
    }

    fn command(line: &str) -> AllowedCommand {
        AllowedCommand { command: line.into(), folder: String::new() }
    }

    const ROOT: Owner<'static> = Owner { root: "root", starter: "root" };
    const CHILD: Owner<'static> = Owner { root: "root", starter: "child" };

    async fn start(background: &Background, tell: &Tell, owner: &Owner<'_>, line: &str) -> (String, String) {
        let running = Running::start(line, &std::env::temp_dir(), true).unwrap();
        let going = GoesOn { running, output: Output::default(), why: Why::Asked };
        background.adopt(tell.clone(), owner, command(line), going, 1_000)
    }

    #[test]
    fn a_server_is_followed_then_stopped() {
        block_on(async {
            let background = Background::default();
            let (tell, heard) = recorder();
            let (id, text) = start(&background, &tell, &ROOT, SERVES).await;
            assert!(text.starts_with("It runs in the background: it is command 1."), "{text}");
            background.wait(&id, Duration::from_secs(10), |entry| entry.output.address().is_some()).await;

            // Asked for again: the same one, and what it printed meanwhile.
            let (twin, text) = background.twin(&ROOT, &command(SERVES), 1_000).unwrap();
            assert_eq!(twin, id);
            assert!(text.contains("not started again") && text.contains("Output:\nstarting"), "{text}");
            assert!(background.twin(&ROOT, &command("other"), 1_000).is_none());
            let elsewhere = AllowedCommand { folder: "web".into(), ..command(SERVES) };
            assert!(background.twin(&ROOT, &elsewhere, 1_000).is_none());
            assert!(background.twin(&Owner { root: "else", starter: "else" }, &command(SERVES), 1_000).is_none());

            let overview = background.overview("root");
            assert!(overview.lines[0].ends_with("at http://localhost:4173/"), "{:?}", overview.lines);
            assert!(overview.over.is_empty() && background.overview("else").lines.is_empty());
            assert!(background.report("root").is_none(), "nothing ended");

            background.stop(&id, true);
            background.over(&id, Duration::from_secs(10)).await;
            let list = background.list();
            assert_eq!((list[0].state, list[0].told), (CommandState::Stopped, false));
            // The user did it: nothing to answer, but the model hears of it with their next message.
            assert!(background.report("root").is_none());
            let overview = background.overview("root");
            assert!(overview.lines[0].contains("stopped by the user"), "{:?}", overview.lines);
            background.told(&tell, &overview.over);
            assert!(background.overview("root").lines.is_empty());
            let last = heard.lock().unwrap().last().cloned();
            assert!(matches!(last, Some(Change::Changed { command }) if command.told));
        });
    }

    #[test]
    fn the_model_hears_of_an_end_once() {
        block_on(async {
            let background = Background::default();
            let (tell, _) = recorder();
            let (first, _) = start(&background, &tell, &CHILD, FAILS).await;
            let (second, _) = start(&background, &tell, &ROOT, "exit 0").await;
            for id in [&first, &second] {
                background.over(id, Duration::from_secs(10)).await;
            }
            // Each agent hears of its own; what a sub-agent left behind goes to the one above it.
            let working = HashSet::from(["root".to_owned(), "child".to_owned()]);
            let news = background.news(&tell, &ROOT, &working).unwrap();
            assert!(news.contains("command 2: `exit 0`, ended with exit code 0") && !news.contains("broken"), "{news}");
            assert!(background.news(&tell, &ROOT, &working).is_none(), "told once");
            let (text, ended) = background.report("root").unwrap();
            assert!(text.contains("command 1:") && text.contains("exit code 3 (a problem)"), "{text}");
            assert!(text.contains("Output:\nbroken"), "{text}");
            assert_eq!(ended, [EndedCommand { command: FAILS.into(), exit_code: Some(3) }]);
            let working = HashSet::from(["root".to_owned()]);
            assert!(background.news(&tell, &ROOT, &working).unwrap().contains("exit code 3"));
            assert!(background.report("root").is_none());
        });
    }

    #[test]
    fn a_deleted_thread_leaves_nothing_running() {
        block_on(async {
            let background = Background::default();
            let (tell, heard) = recorder();
            for _ in 0..MAX_RUNNING {
                assert!(background.has_room("root"));
                start(&background, &tell, &ROOT, SERVES).await;
            }
            assert!(!background.has_room("root") && background.has_room("else"));
            let (kept, _) = start(&background, &tell, &Owner { root: "else", starter: "else" }, SERVES).await;
            let started = Instant::now();
            background.close(&tell, "root").await;
            assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
            assert_eq!(background.list().iter().map(|command| &command.id).collect::<Vec<_>>(), [&kept]);
            let gone = heard.lock().unwrap().iter().filter(|change| matches!(change, Change::Gone { .. })).count();
            assert_eq!(gone, MAX_RUNNING);
            // At work: it stays.
            background.forget(&tell, &kept);
            assert_eq!(background.list().len(), 1);
            background.close(&tell, "else").await;
        });
    }

    #[test]
    fn the_model_names_a_command_as_it_can() {
        block_on(async {
            let background = Background::default();
            let (tell, _) = recorder();
            let (one, _) = start(&background, &tell, &ROOT, SERVES).await;
            let (two, _) = start(&background, &tell, &ROOT, FAILS).await;
            let found = |which| background.lock().find("root", &which).map(|entry| entry.id.clone());
            assert_eq!(found(Which::Number(2)), Some(two.clone()));
            assert_eq!(found(Which::Number(3)), None);
            assert_eq!(found(Which::Text(SERVES.into())), Some(one.clone()));
            assert_eq!(found(Which::Unsaid), None, "two of them run");
            background.over(&two, Duration::from_secs(10)).await;
            assert_eq!(found(Which::Unsaid), Some(one));
            background.close(&tell, "root").await;
        });
    }

    #[test]
    fn only_the_latest_ends_are_kept() {
        let mut inner = Inner::default();
        for number in 0..KEEP_OVER as u32 + 3 {
            inner.entries.push(Entry {
                id: number.to_string(),
                number,
                root: "root".into(),
                starter: "root".into(),
                command: command("x"),
                state: CommandState::Ended,
                by_user: false,
                exit_code: Some(0),
                started_at: 0,
                ended_at: Some(1),
                output: Output::default(),
                seen: HashMap::new(),
                // Never before the model knows.
                told: number != 0,
                stop: Arc::default(),
                pulse: watch::Sender::new(()),
            });
        }
        assert_eq!(inner.prune("root"), ["1", "2"]);
        assert_eq!(inner.entries.len(), KEEP_OVER + 1);
        assert!(inner.prune("root").is_empty());
    }
}
