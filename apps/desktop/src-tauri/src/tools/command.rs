//! `run_command`: tests, builds, linters, git… in the project's folder.
//!
//! A command can do anything the user can do, so nothing here pretends to make one safe.
//! [`Danger`] tells what deserves a second look; the mode the user chose says which commands
//! wait for them (see `approvals.rs`), unless they allowed that very command in that project
//! before. One that deserves a second look can never be allowed once and for all.

use std::{
    fmt::Write as _,
    path::PathBuf,
    time::{Duration, Instant},
};

use djinio_core::{AllowedCommand, CommandRun, ToolStep};
use djinio_i18n::tr;
use djinio_inference::{ToolCall, ToolSpec};
use djinio_shell::Output;
use serde::Deserialize;
use serde_json::Value;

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

pub fn specs() -> Vec<ToolSpec> {
    let shell = djinio_shell::shell();
    let scripts = if cfg!(windows) { " Write .\\ before a script of the project (.\\gradlew build)." } else { "" };
    vec![ToolSpec {
        name: RUN_COMMAND.into(),
        description: format!(
            "Run a command in the project (tests, build, linter, git…) and read what it prints. It runs in \
             {shell}, one line per call; join steps with &&.{scripts} Nothing can be typed while it runs, and it \
             is stopped after its time limit: don't start servers, watchers or editors."
        ),
        parameters: serde_json::json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "The command line, e.g. cargo test -p core." },
                "folder": { "type": "string", "description": "The folder to run it in, relative to the project root. Default: the root." },
                "timeout_seconds": { "type": "integer", "description": "How long it may take, 900 at most. Default: 120." }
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
}

impl Ready {
    /// How much there is to lose.
    pub fn stakes(&self) -> Stakes {
        self.danger.map_or(Stakes::Ordinary, Danger::stakes)
    }
}

/// Checks a command and completes its step, for the user to decide.
pub async fn prepare(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<Ready, String> {
    let args: Args = parse(&call.arguments)?;
    let line = written_for_the_shell(args.command.trim());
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
    step.command = Some(CommandRun { folder: folder.clone(), can_allow, ..CommandRun::default() });
    step.reason = danger.map(Danger::reason);
    Ok(Ready {
        limit: args.limit(),
        allowed: AllowedCommand { command: line, folder },
        dir,
        budget: toolbox.page_chars,
        danger,
    })
}

/// Runs a command the user accepted. `show` gets the step as its output comes. Dropping
/// this (the answer was stopped) ends the command and all it started.
pub async fn run(ready: &Ready, step: &mut ToolStep, mut show: impl FnMut(&ToolStep)) -> Result<String, String> {
    let mut output = Output::default();
    let mut shown = Instant::now();
    let ended = djinio_shell::run(&ready.allowed.command, &ready.dir, ready.limit, &mut output, |output| {
        if shown.elapsed() >= SHOW_EVERY {
            shown = Instant::now();
            note_output(step, output);
            show(step);
        }
    })
    .await
    .map_err(|error| {
        tr!(
            "The command could not start: {error}",
            "La commande n'a pas pu démarrer : {error}",
            "No se pudo iniciar el comando: {error}",
        )
    })?;
    note_output(step, &output);
    if let Some(run) = &mut step.command {
        run.exit_code = ended.exit_code;
        run.timed_out = ended.timed_out;
        run.duration_ms = Some(ended.elapsed.as_millis() as u64);
    }

    let seconds = ended.elapsed.as_secs_f32();
    let mut text = match ended.exit_code {
        Some(0) => format!("Exit code 0 (success) after {seconds:.1} s."),
        Some(code) => format!("Exit code {code} (the command reports a problem) after {seconds:.1} s."),
        None if ended.timed_out => format!(
            "Stopped after its time limit of {} s, before the end. If it never ends by itself (a server, a \
             watcher), don't run it; otherwise give it a longer timeout_seconds or a smaller job.",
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
    Ok(text)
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
        let text = block_on(run(&ready, &mut step, |_| {})).unwrap();
        assert!(text.starts_with("Exit code 0 (success)") && text.ends_with("Output:\nok"), "{text}");
        assert!(dir.join("web").join("here.txt").is_file());
        let done = step.command.unwrap();
        assert_eq!((done.output.trim(), done.exit_code, done.timed_out), ("ok", Some(0), false));

        let (ready, mut step) = prepare(serde_json::json!({ "command": "exit 4" }));
        let text = block_on(run(&ready.unwrap(), &mut step, |_| {})).unwrap();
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
