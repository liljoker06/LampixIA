//! `run_command`: tests, builds, linters, git… in the project's folder.
//!
//! A command can do anything the user can do, so nothing here pretends to make one safe.
//! [`Danger`] tells what deserves a second look; the mode the user chose says which commands
//! wait for them (see `approvals.rs`), unless they allowed that very command in that project
//! before. One that deserves a second look can never be allowed once and for all.
//!
//! The answer waits for the end of a command, unless it goes on in the background (see
//! [`Why`] and `background.rs`).

use std::{
    fmt::Write as _,
    path::PathBuf,
    sync::LazyLock,
    time::{Duration, Instant},
};

use djinio_core::{AllowedCommand, CommandRun, ToolStep};
use djinio_i18n::tr;
use djinio_inference::{ToolCall, ToolSpec};
use djinio_shell::{Event, Output, Running};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Notify;

use super::{
    Toolbox,
    danger::{Danger, Place},
    files, parse,
};
use crate::approvals::Stakes;

pub const RUN_COMMAND: &str = "run_command";

const DEFAULT_LIMIT: u64 = 120;
const MAX_LIMIT: u64 = 900;
/// Longer ones don't fit the Windows shell, and nobody would read them.
const MAX_CHARS: usize = 4_000;
/// The end of the output kept in the step: steps go to the UI with every progress event.
const MAX_SHOWN_BYTES: usize = 16 * 1024;
/// How often the output on screen follows a command that prints a lot.
const SHOW_EVERY: Duration = Duration::from_millis(120);

/// One that goes to the background first has this long to say something…
const START_LIMIT: Duration = Duration::from_secs(10);
/// …or this long if it keeps talking. It leaves sooner once it says nothing more,
const START_CHATTY: Duration = Duration::from_secs(5);
const START_QUIET: Duration = Duration::from_secs(3);
/// or once it told where its server answers.
const SERVER_READY: Duration = Duration::from_millis(700);
/// One the model meant to wait for: it told where its server answers, then nothing for this long.
const SERVER_QUIET: Duration = Duration::from_secs(5);

pub fn specs() -> Vec<ToolSpec> {
    let shell = djinio_shell::shell();
    let scripts = if cfg!(windows) { " Write .\\ before a script of the project (.\\gradlew build)." } else { "" };
    vec![ToolSpec {
        name: RUN_COMMAND.into(),
        description: format!(
            "Run a command in the project (tests, build, linter, git…) and read what it prints. It runs in \
             {shell}, one line per call; join steps with &&.{scripts} Nothing can be typed while it runs: no \
             editor. A server or a watcher goes to the background."
        ),
        parameters: serde_json::json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "The command line, e.g. cargo test -p core." },
                "folder": { "type": "string", "description": "The folder to run it in, relative to the project root. Default: the root." },
                "timeout_seconds": { "type": "integer", "description": "How long to wait for its end, 900 at most. Default: 120. After that, it goes on in the background." },
                "background": { "type": "boolean", "description": "true for what doesn't end by itself (a dev server, a watcher) or takes long: it goes on while you work, and its first lines come back at once." }
            },
            "required": ["command"]
        }),
    }]
}

pub fn handles(name: &str) -> bool {
    name == RUN_COMMAND
}

#[derive(Deserialize)]
struct Args {
    #[serde(alias = "cmd", alias = "script")]
    command: String,
    #[serde(default, alias = "cwd", alias = "dir", alias = "workdir", alias = "path")]
    folder: Option<String>,
    #[serde(default, alias = "timeout")]
    timeout_seconds: Option<Value>,
    #[serde(default, alias = "run_in_background", alias = "is_background", alias = "detach")]
    background: Option<Value>,
}

impl Args {
    fn limit(&self) -> Duration {
        let asked = self
            .timeout_seconds
            .as_ref()
            .and_then(|value| value.as_f64().or_else(|| value.as_str().and_then(|text| text.trim().parse().ok())));
        let seconds = match asked {
            // Many tools count in milliseconds: nobody asks for three hours.
            Some(asked) if asked >= 10_000.0 => (asked / 1_000.0) as u64,
            Some(asked) if asked >= 1.0 => asked as u64,
            _ => DEFAULT_LIMIT,
        };
        Duration::from_secs(seconds.min(MAX_LIMIT))
    }

    fn background(&self) -> bool {
        match &self.background {
            Some(Value::Bool(asked)) => *asked,
            Some(Value::String(asked)) => asked.trim().eq_ignore_ascii_case("true"),
            _ => false,
        }
    }
}

/// What the step shows while the call is checked.
pub fn input(call: &ToolCall) -> Option<String> {
    let args: Value = serde_json::from_str(&call.arguments).ok()?;
    let line = ["command", "cmd", "script"].iter().find_map(|name| args.get(*name)?.as_str())?;
    Some(line.trim().chars().take(MAX_CHARS).collect())
}

/// A command checked and ready to run, once the user accepts it if it has to wait.
#[derive(Debug)]
pub struct Ready {
    /// As it runs, and as the user reads it.
    pub allowed: AllowedCommand,
    dir: PathBuf,
    limit: Duration,
    /// The text the model may get back.
    budget: usize,
    danger: Option<Danger>,
    /// Meant to go on in the background.
    pub background: bool,
}

/// Why a command goes on in the background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The model asked for it.
    Asked,
    /// It is a server: it told where it answers.
    Server,
    TimeLimit,
    /// The user sent it there.
    User,
}

/// A command that goes on, for [`crate::background`] to follow.
#[derive(Debug)]
pub struct GoesOn {
    pub running: Running,
    pub output: Output,
    pub why: Why,
}

#[derive(Debug)]
pub enum Outcome {
    /// It is over: the text for the model.
    Ended(String),
    GoesOn(Box<GoesOn>),
}

impl Ready {
    /// Until when to wait for a command that says nothing more, and why it then goes to the
    /// background, if it may.
    fn patience(&self, started: Instant, printed: Instant, output: &Output, may_go_on: bool) -> (Instant, Why) {
        let limit = (started + self.limit, Why::TimeLimit);
        let server = output.address().is_some();
        match (may_go_on, self.background) {
            (false, _) => limit,
            (true, true) => {
                let until = match () {
                    () if output.is_empty() => started + START_LIMIT,
                    () => (printed + if server { SERVER_READY } else { START_QUIET }).min(started + START_CHATTY),
                };
                (until, Why::Asked)
            }
            (true, false) if server && printed + SERVER_QUIET < limit.0 => (printed + SERVER_QUIET, Why::Server),
            (true, false) => limit,
        }
    }

    /// How much there is to lose.
    pub fn stakes(&self) -> Stakes {
        self.danger.map_or(Stakes::Ordinary, Danger::stakes)
    }
}

/// Checks a command and completes its step, for the user to decide.
pub async fn prepare(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<Ready, String> {
    let args: Args = parse(&call.arguments)?;
    let (line, detached) = attached(args.command.trim());
    let line = written_for_the_shell(&line);
    let background = args.background() || detached;
    if line.is_empty() {
        return Err(tr!("The command is empty.", "La commande est vide.", "El comando está vacío."));
    }
    if line.chars().count() > MAX_CHARS {
        return Err(tr!(
            "This command is too long: write it to a script file, then run that file.",
            "Cette commande est trop longue : écrivez-la dans un fichier de script, puis lancez ce fichier.",
            "Este comando es demasiado largo: escríbelo en un archivo de script y luego ejecuta ese archivo.",
        ));
    }
    // What the user reads must be what runs: nothing after a line break the card may fold,
    // nothing written with characters that don't show.
    if line.chars().any(|c| (c.is_control() && c != '\t') || invisible(c)) {
        return Err(tr!(
            "A command is a single line, without invisible characters: join the steps with &&, or write a script \
             file and run it.",
            "Une commande tient sur une seule ligne, sans caractères invisibles : reliez les étapes avec &&, ou \
             écrivez un fichier de script et lancez-le.",
            "Un comando es una sola línea, sin caracteres invisibles: une los pasos con &&, o escribe un archivo \
             de script y ejecútalo.",
        ));
    }
    let (dir, folder) = files::folder(toolbox, args.folder.as_deref().unwrap_or_default()).await?;
    // The folder is so many levels below the project's.
    let depth = folder.split('/').filter(|name| !name.is_empty()).count();
    let root = dir.ancestors().nth(depth).unwrap_or(&dir).to_owned();
    let given = toolbox.files_root.clone().unwrap_or_else(|| root.clone());
    let danger = Danger::of(&line, &Place { roots: [root, given], dir: dir.clone() });
    let can_allow = danger.is_none_or(|danger| danger.stakes() == Stakes::Ordinary);
    step.input.clone_from(&line);
    step.command = Some(CommandRun { folder: folder.clone(), can_allow, background, ..CommandRun::default() });
    step.reason = danger.map(Danger::reason);
    Ok(Ready {
        limit: args.limit(),
        allowed: AllowedCommand { command: line, folder },
        dir,
        budget: toolbox.page_chars,
        danger,
        background,
    })
}

/// Runs a command the user accepted, until it ends or goes on in the background. `show` gets the
/// step as its output comes. `to_background`: the user wants it there; `None` when it may not go
/// there, and is ended after its time limit. Dropping this (the answer was stopped) ends the
/// command and all it started.
pub async fn run(
    ready: &Ready,
    step: &mut ToolStep,
    to_background: Option<&Notify>,
    mut show: impl FnMut(&ToolStep),
) -> Result<Outcome, String> {
    let broken = |error: std::io::Error| {
        tr!(
            "The command could not start: {error}",
            "La commande n'a pas pu démarrer : {error}",
            "No se pudo iniciar el comando: {error}",
        )
    };
    let mut running = Running::start(&ready.allowed.command, &ready.dir, ready.background).map_err(broken)?;
    let mut output = Output::default();
    let started = Instant::now();
    let mut printed = started;
    let mut shown = started;
    let mut fresh = false;
    // `None`: past its time limit, with no room in the background.
    let ended = loop {
        let (until, why) = ready.patience(started, printed, &output, to_background.is_some());
        let why = tokio::select! {
            event = running.next() => match event.map_err(broken)? {
                Event::Printed(chunk) => {
                    output.push(&chunk);
                    printed = Instant::now();
                    fresh = true;
                    continue;
                }
                Event::Ended(ended) => break Some(ended),
            },
            () = tokio::time::sleep_until((shown + SHOW_EVERY).into()), if fresh => {
                fresh = false;
                shown = Instant::now();
                note_output(step, &output);
                show(step);
                continue;
            }
            () = tokio::time::sleep_until(until.into()) => why,
            () = wanted(to_background) => Why::User,
        };
        if to_background.is_none() {
            break None;
        }
        note_output(step, &output);
        return Ok(Outcome::GoesOn(Box::new(GoesOn { running, output, why })));
    };
    let elapsed = running.elapsed();
    running.end().await;
    output.close();
    note_output(step, &output);
    let timed_out = ended.is_none();
    let exit_code = ended.and_then(|ended| ended.exit_code);
    if let Some(run) = &mut step.command {
        run.background = false;
        run.exit_code = exit_code;
        run.timed_out = timed_out;
        run.duration_ms = Some(elapsed.as_millis() as u64);
    }

    let seconds = elapsed.as_secs_f32();
    let mut text = match exit_code {
        Some(0) => format!("Exit code 0 (success) after {seconds:.1} s."),
        Some(code) => format!("Exit code {code} (the command reports a problem) after {seconds:.1} s."),
        None if timed_out => format!(
            "Stopped after its time limit of {} s, before the end: too many commands are in the background for it to \
             go on there. End those you no longer need with stop_command.",
            ready.limit.as_secs()
        ),
        None => format!("Ended by a signal after {seconds:.1} s."),
    };
    match output.for_model(ready.budget) {
        printed if printed.is_empty() => text.push_str(" It printed nothing."),
        printed => {
            let _ = write!(text, " Output:\n{printed}");
        }
    }
    Ok(Outcome::Ended(text))
}

async fn wanted(to_background: Option<&Notify>) {
    match to_background {
        Some(wanted) => wanted.notified().await,
        None => std::future::pending().await,
    }
}

fn note_output(step: &mut ToolStep, output: &Output) {
    if let Some(run) = &mut step.command {
        (run.output, run.cut) = output.end(MAX_SHOWN_BYTES);
    }
}

/// Characters that take no room on screen, or change the order the others show in.
fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{2800}' | '\u{3164}' | '\u{feff}'
            | '\u{ffa0}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

/// The command without the shell's own way of leaving it in the background, and whether it had
/// one: the shell would be over at once, and what it left behind would end with it.
fn attached(line: &str) -> (String, bool) {
    // `start /b npm run dev`, after a `cd` or not.
    static START: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)^((?:.*&&)?\s*)start\s+/b\s+(?:""\s+)?([^\s/"].*)$"#).expect("a valid pattern")
    });
    let (mut line, mut detached) = (line.to_owned(), false);
    if let Some(rest) = line.strip_suffix('&')
        && !rest.ends_with(['&', '^', '\\'])
    {
        line = rest.trim_end().to_owned();
        detached = true;
    }
    if cfg!(windows)
        && let Some(parts) = START.captures(&line)
    {
        line = format!("{}{}", &parts[1], &parts[2]);
        detached = true;
    }
    (line, detached)
}

/// The command as the system's shell takes it. On Windows, `./script` would be read as a
/// program named `.`.
fn written_for_the_shell(line: &str) -> String {
    if !cfg!(windows) {
        return line.to_owned();
    }
    let mut written = String::with_capacity(line.len());
    let (mut starts, mut quoted) = (true, false);
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if starts && rest.starts_with("./") {
            written.push_str(".\\");
            rest = &rest[2..];
            starts = false;
            continue;
        }
        quoted ^= c == '"';
        starts = !quoted && (matches!(c, '&' | '|' | '(') || (starts && c == ' '));
        written.push(c);
        rest = &rest[c.len_utf8()..];
    }
    written
}

#[cfg(test)]
mod tests {
    use djinio_knowledge::Knowledge;
    use djinio_web::{SearchSource, Web};
    use tauri::async_runtime::block_on;

    use super::*;
    use crate::tools::Toolsets;

    #[test]
    fn scripts_are_called_as_the_shell_takes_them() {
        let line = r#"cd web && ./build.sh "./as is" ./too | ./next"#;
        let expected = if cfg!(windows) { r#"cd web && .\build.sh "./as is" ./too | .\next"# } else { line };
        assert_eq!(written_for_the_shell(line), expected);
        assert_eq!(written_for_the_shell("echo é"), "echo é");
    }

    #[test]
    fn a_command_left_in_the_background_by_the_shell_is_taken_there() {
        let kept = |line: &str| (line.to_owned(), false);
        let taken = |line: &str| (line.to_owned(), true);
        assert_eq!(attached("npm run dev &"), taken("npm run dev"));
        assert_eq!(attached("cd web && npm run dev > log.txt 2>&1 &"), taken("cd web && npm run dev > log.txt 2>&1"));
        for line in ["npm test", "npm run dev & echo ok", "echo a &&", r"echo \&", "echo ^&"] {
            assert_eq!(attached(line), kept(line));
        }
        if cfg!(windows) {
            assert_eq!(attached("start /b npm run dev"), taken("npm run dev"));
            assert_eq!(attached(r#"cd web && START /B "" node a.js"#), taken("cd web && node a.js"));
            for line in ["start /b", "start index.html", "npm start /b"] {
                assert_eq!(attached(line), kept(line));
            }
        }
        let background = |json: &str| serde_json::from_str::<Args>(json).unwrap().background();
        assert!(background(r#"{"command":"x","background":true}"#));
        assert!(background(r#"{"command":"x","run_in_background":"True"}"#));
        assert!(!background(r#"{"command":"x","background":null}"#) && !background(r#"{"command":"x"}"#));
    }

    fn ready(line: &str, limit: Duration, background: bool) -> Ready {
        Ready {
            allowed: AllowedCommand { command: line.into(), folder: String::new() },
            dir: std::env::temp_dir(),
            limit,
            budget: 1_000,
            danger: None,
            background,
        }
    }

    fn a_step() -> ToolStep {
        ToolStep { command: Some(CommandRun { background: true, ..CommandRun::default() }), ..ToolStep::default() }
    }

    fn ended(outcome: Result<Outcome, String>) -> String {
        match outcome.unwrap() {
            Outcome::Ended(text) => text,
            Outcome::GoesOn(going) => panic!("it goes on: {going:?}"),
        }
    }

    /// Prints `line`, then nothing for a long time.
    fn quiet_after(line: &str) -> String {
        if cfg!(windows) { format!("echo {line}& ping -n 60 127.0.0.1 >nul") } else { format!("echo {line}; sleep 60") }
    }

    /// Runs a command until it goes on in the background: why, and no sooner than `after`.
    async fn goes_on(line: &str, limit: u64, background: bool, to_background: &Notify, why: Why, after: Duration) {
        let ready = ready(line, Duration::from_secs(limit), background);
        let mut step = a_step();
        let started = Instant::now();
        let Ok(Outcome::GoesOn(going)) = run(&ready, &mut step, Some(to_background), |_| {}).await else {
            panic!("{why:?}: it ended")
        };
        let elapsed = started.elapsed();
        assert_eq!(going.why, why);
        assert!(elapsed >= after && elapsed < after + Duration::from_secs(4), "{why:?}: {elapsed:?}");
        assert!(why == Why::User || !step.command.unwrap().output.is_empty(), "{why:?}: what it printed shows");
        going.running.end().await;
    }

    #[test]
    fn what_doesn_t_end_goes_on_in_the_background() {
        let server = quiet_after("http://localhost:4173/");
        let slow = quiet_after("working");
        let chatty = if cfg!(windows) { "ping -n 60 127.0.0.1" } else { "while :; do echo tick; sleep 1; done" };
        let nobody = Notify::new();
        let sent = Notify::new();
        sent.notify_one();
        block_on(async {
            tokio::join!(
                goes_on(&server, 60, false, &nobody, Why::Server, SERVER_QUIET),
                goes_on(&server, 60, true, &nobody, Why::Asked, SERVER_READY),
                goes_on(&slow, 60, true, &nobody, Why::Asked, START_QUIET),
                goes_on(chatty, 60, true, &nobody, Why::Asked, START_CHATTY),
                goes_on(&slow, 1, false, &nobody, Why::TimeLimit, Duration::from_secs(1)),
                goes_on(&slow, 60, false, &sent, Why::User, Duration::ZERO),
            );
        });
    }

    #[test]
    fn a_command_that_can_t_go_on_or_that_fails_at_once_ends() {
        block_on(async {
            // No room in the background: ended after its time limit.
            let mut step = a_step();
            let slow = ready(&quiet_after("working"), Duration::from_secs(1), false);
            let text = ended(run(&slow, &mut step, None, |_| {}).await);
            assert!(text.starts_with("Stopped after its time limit of 1 s") && text.ends_with("Output:\nworking"), "{text}");
            assert!(step.command.unwrap().timed_out);
            // One that fails at once says so, wherever it was meant to go.
            let mut step = a_step();
            let fails = ready("exit 7", Duration::from_secs(60), true);
            let text = ended(run(&fails, &mut step, Some(&Notify::new()), |_| {}).await);
            assert!(text.starts_with("Exit code 7"), "{text}");
            let done = step.command.unwrap();
            assert_eq!((done.exit_code, done.background), (Some(7), false));
        });
    }

    #[test]
    fn the_time_limit_is_read_as_models_write_it() {
        let limit = |json: &str| serde_json::from_str::<Args>(json).unwrap().limit().as_secs();
        assert_eq!(limit(r#"{"command":"x"}"#), DEFAULT_LIMIT);
        assert_eq!(limit(r#"{"cmd":"x","timeout_seconds":"300"}"#), 300);
        assert_eq!(limit(r#"{"command":"x","timeout":60000}"#), 60, "milliseconds");
        assert_eq!(limit(r#"{"command":"x","timeout_seconds":5000}"#), MAX_LIMIT);
        assert_eq!(limit(r#"{"command":"x","timeout_seconds":-1}"#), DEFAULT_LIMIT);
        assert_eq!(limit(r#"{"command":"x","timeout_seconds":null}"#), DEFAULT_LIMIT);
    }

    #[test]
    fn a_command_is_checked_then_run_in_its_folder() {
        let dir = std::env::temp_dir().join(format!("djinio-command-{}", djinio_core::new_id()));
        std::fs::create_dir_all(dir.join("web")).unwrap();
        let client = Web::new("Djinio-tests").unwrap();
        let knowledge = Knowledge::open(std::env::temp_dir().join("djinio-tools-no-knowledge"), "Djinio-tests").unwrap();
        let toolbox = Toolbox {
            sets: Toolsets { files: true, commands: true, ..Toolsets::default() },
            web: &client,
            source: SearchSource::BuiltIn,
            page_chars: 1_000,
            files_root: Some(dir.clone()),
            documents: Vec::new(),
            open_secrets: false,
            knowledge: &knowledge,
        };
        let prepare = |arguments: Value| {
            let call = ToolCall { id: "call00000".into(), name: RUN_COMMAND.into(), arguments: arguments.to_string() };
            let mut step = crate::tools::start(&call);
            (block_on(super::prepare(&toolbox, &call, &mut step)), step)
        };

        let (ready, mut step) = prepare(serde_json::json!({ "command": " echo made>here.txt&& echo ok", "folder": "web/" }));
        let ready = ready.unwrap();
        assert_eq!(step.input, "echo made>here.txt&& echo ok");
        assert_eq!(step.command.as_ref().map(|run| (run.folder.as_str(), run.can_allow)), Some(("web", true)));
        let text = ended(block_on(run(&ready, &mut step, None, |_| {})));
        assert!(text.starts_with("Exit code 0 (success)") && text.ends_with("Output:\nok"), "{text}");
        assert!(dir.join("web").join("here.txt").is_file());
        let done = step.command.unwrap();
        assert_eq!((done.output.trim(), done.exit_code, done.timed_out), ("ok", Some(0), false));

        let (ready, mut step) = prepare(serde_json::json!({ "command": "exit 4" }));
        let text = ended(block_on(run(&ready.unwrap(), &mut step, None, |_| {})));
        assert!(text.starts_with("Exit code 4") && text.ends_with("It printed nothing."), "{text}");

        // Never run: outside the project, with hidden parts, or with nothing to run.
        for refused in [
            serde_json::json!({ "command": "echo x", "folder": "../.." }),
            serde_json::json!({ "command": "echo x", "folder": "missing" }),
            serde_json::json!({ "command": "echo x", "folder": "web/here.txt" }),
            serde_json::json!({ "command": "echo safe\nrm -rf x" }),
            serde_json::json!({ "command": "echo safe\u{202e}x" }),
            serde_json::json!({ "command": "echo safe\u{3164}x" }),
            serde_json::json!({ "command": "  " }),
            serde_json::json!({ "command": "x".repeat(MAX_CHARS + 1) }),
        ] {
            assert!(prepare(refused.clone()).0.is_err(), "{refused}");
        }
        // From the folder it runs in, up to the project's: inside; further: outside.
        for (command, folder, stakes) in [
            ("cat ../notes.txt", "web", Stakes::Ordinary),
            ("npm install", "web", Stakes::Ordinary),
            ("rm -rf web", "", Stakes::Risky),
            ("cat ../notes.txt", "", Stakes::Risky),
            ("rm -rf *", "web", Stakes::Risky),
            ("rm -rf ..", "web", Stakes::Grave),
        ] {
            let (ready, step) = prepare(serde_json::json!({ "command": command, "folder": folder }));
            assert_eq!(ready.unwrap().stakes(), stakes, "{command} in {folder}");
            assert_eq!(step.command.unwrap().can_allow, stakes == Stakes::Ordinary, "{command} in {folder}");
            assert_eq!(step.reason.is_some(), command != "cat ../notes.txt" || folder.is_empty(), "{command} in {folder}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
