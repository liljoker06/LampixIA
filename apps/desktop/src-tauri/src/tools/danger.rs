//! What a command could cost, read from its words.
//!
//! It misses what a script or a program does by itself, and never makes a command safe: it
//! tells which ones the user wants to see first. A wrong guess means one more question, or one
//! less.

use std::{
    ops::Range,
    path::{Component, Path, PathBuf},
};

use djinio_i18n::tr;

use super::files;
use crate::approvals::Stakes;

/// What makes a command worth a second look before it runs.
///
/// In order: when several fit, the first one says the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Danger {
    /// Could erase the whole project, files elsewhere, or a disk.
    Wipes,
    /// Changes the computer, needs its administrator, or acts on other programs.
    System,
    /// Deletes files, or throws away work git doesn't have.
    Deletes,
    /// Sends something out: a push, a publication, a copy to another machine.
    Sends,
    /// Names a file that may hold passwords or keys.
    Secrets,
    /// Reaches outside the project's folder.
    Outside,
    /// Gets something from the internet.
    Downloads,
    /// Installs software, whose own scripts run too.
    Installs,
    /// Runs something that can't be read here: encoded, or made by another command.
    Inline,
    /// Installs what the project already declares.
    Dependencies,
    /// Runs code written in the command itself, or a script, that shows nothing of the above.
    Code,
}

use Danger::*;

/// Where a command runs, to tell what it reaches.
#[derive(Debug, Clone)]
pub struct Place {
    /// The project's folder, as the system writes it and as the user gave it.
    pub roots: [PathBuf; 2],
    /// The folder the command runs in; `cd` moves it.
    pub dir: PathBuf,
}

/// Where a word of a command leads, read as a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    Inside,
    /// The project itself, or its history.
    Whole,
    Outside,
}

/// Commands within commands, read this deep.
const MAX_DEPTH: usize = 3;

impl Danger {
    pub fn of(line: &str, place: &Place) -> Option<Self> {
        let mut found = Vec::new();
        Reader { place: place.clone(), depth: 0, fed: false, picks: false, found: &mut found }.line(line);
        // What it deletes may well be what lies outside.
        if found.contains(&Deletes) && found.contains(&Outside) {
            found.push(Wipes);
        }
        found.into_iter().min()
    }

    pub fn stakes(self) -> Stakes {
        match self {
            Wipes => Stakes::Grave,
            Dependencies | Code => Stakes::Ordinary,
            _ => Stakes::Risky,
        }
    }

    /// For the user, under the command.
    pub fn reason(self) -> String {
        match self {
            Wipes => tr!(
                "This command could erase files outside the project, or the whole project: Djinio asks first in every mode.",
                "Cette commande pourrait effacer des fichiers hors du projet, ou tout le projet : Djinio demande toujours avant, quel que soit le mode.",
                "Este comando podría borrar archivos fuera del proyecto, o todo el proyecto: Djinio pregunta antes en todos los modos.",
            ),
            System => tr!(
                "This command changes your computer's settings, or acts beyond the project.",
                "Cette commande change les réglages de votre ordinateur, ou agit au-delà du projet.",
                "Este comando cambia la configuración de tu ordenador o actúa más allá del proyecto.",
            ),
            Deletes => tr!(
                "This command can delete files or lose work for good.",
                "Cette commande peut supprimer des fichiers ou perdre du travail définitivement.",
                "Este comando puede borrar archivos o perder trabajo para siempre.",
            ),
            Sends => tr!(
                "This command can send your code or data to another machine.",
                "Cette commande peut envoyer votre code ou vos données sur une autre machine.",
                "Este comando puede enviar tu código o tus datos a otra máquina.",
            ),
            Secrets => tr!(
                "This command names a file that may hold passwords or keys, and the model reads what it prints.",
                "Cette commande cite un fichier qui peut contenir des mots de passe ou des clés, et le modèle lit ce qu'elle affiche.",
                "Este comando menciona un archivo que puede contener contraseñas o claves, y el modelo lee lo que muestra.",
            ),
            Outside => tr!(
                "This command reaches outside the project's folder.",
                "Cette commande sort du dossier du projet.",
                "Este comando sale de la carpeta del proyecto.",
            ),
            Downloads => tr!(
                "This command goes on the internet.",
                "Cette commande va sur internet.",
                "Este comando se conecta a internet.",
            ),
            Installs => tr!(
                "This command can download software and run its install scripts.",
                "Cette commande peut télécharger des logiciels et lancer leurs scripts d'installation.",
                "Este comando puede descargar programas y ejecutar sus scripts de instalación.",
            ),
            Dependencies => tr!(
                "This command installs what the project declares, and runs the install scripts that come with it.",
                "Cette commande installe ce que le projet déclare, et lance les scripts d'installation qui vont avec.",
                "Este comando instala lo que el proyecto declara y ejecuta los scripts de instalación incluidos.",
            ),
            Inline | Code => tr!(
                "This command runs code written in the command itself, or a script: read it to the end.",
                "Cette commande lance du code écrit dans la commande elle-même, ou un script : lisez-la jusqu'au bout.",
                "Este comando ejecuta código escrito en el propio comando, o un script: léelo hasta el final.",
            ),
        }
    }
}

impl Place {
    fn reach(&self, word: &str) -> Reach {
        /// Places named by a variable.
        const PLACES: [&str; 13] = [
            "%userprofile%", "%appdata%", "%localappdata%", "%programdata%", "%homepath%", "%homedrive%", "%temp%", "%tmp%",
            "%systemroot%", "%windir%", "$home", "${home}", "$env:",
        ];
        let named = word.to_ascii_lowercase().replace('\\', "/");
        if matches!(named.as_str(), "/dev/null" | "/dev/stdout" | "/dev/stderr") {
            return Reach::Inside;
        }
        if named == "~" || named.starts_with("~/") || PLACES.iter().any(|place| named.contains(place)) {
            return Reach::Outside;
        }
        if cfg!(windows) {
            // Two slashes start the name of a server, one an option (`/c`).
            if named.starts_with("//") {
                return Reach::Outside;
            }
            if word.starts_with('/') {
                return Reach::Inside;
            }
        }
        let mut path = self.resolve(word);
        // `dist/*` is what `dist` holds.
        if path.file_name().is_some_and(|name| name == "*" || name == "*.*") {
            path.pop();
        }
        match self.roots.iter().find_map(|root| files::strip_base(&path, root)) {
            None => Reach::Outside,
            Some(rest) if rest.as_os_str().is_empty() || rest.as_os_str().eq_ignore_ascii_case(".git") => Reach::Whole,
            Some(_) => Reach::Inside,
        }
    }

    /// By the names only: nothing is looked up.
    fn resolve(&self, word: &str) -> PathBuf {
        let mut path = PathBuf::new();
        for part in self.dir.join(word).components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    path.pop();
                }
                _ => path.push(part),
            }
        }
        path
    }

    /// The folder after `cd`, links followed when it is in the project.
    fn enter(&mut self, words: &[String]) {
        let Some((first, args)) = words.split_first() else { return };
        if !matches!(program_name(first).as_str(), "cd" | "chdir" | "pushd" | "set-location" | "sl") {
            return;
        }
        if let Some(folder) = folder_of(args) {
            let path = self.resolve(folder);
            self.dir = match self.reach(folder) {
                Reach::Outside => path,
                _ => std::fs::canonicalize(&path).map_or(path, |real| files::simplified(&real)),
            };
        }
    }

    /// Whether the project has this tool among the packages it installed.
    fn has_package_tool(&self, name: &str) -> bool {
        let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        plain
            && self
                .dir
                .ancestors()
                .take_while(|dir| self.roots.iter().any(|root| files::strip_base(dir, root).is_some()))
                .any(|dir| dir.join("node_modules").join(".bin").join(name).exists())
    }
}

/// Reads a command line, and those it holds.
struct Reader<'a> {
    place: Place,
    depth: usize,
    /// The command being read gets a list of files from the one before (`ls | xargs rm`).
    fed: bool,
    /// Something in the line picks some files among them.
    picks: bool,
    found: &'a mut Vec<Danger>,
}

/// What erases data, in the languages of the databases.
const DROPS: [&str; 8] = [
    "drop table", "drop database", "drop schema", "delete from", "truncate", "deletemany", "dropdatabase", ".drop(",
];

impl Reader<'_> {
    fn line(&mut self, line: &str) {
        // A command hidden in the words of another. The Windows shell has no such thing.
        if !cfg!(windows) && ["$(", "`", "<("].iter().any(|sign| line.contains(sign)) {
            self.found.push(Inline);
        }
        let (commands, in_turn) = commands(line);
        self.picks = commands.iter().any(|command| self.picks_files(&command.words));
        for Command { words, piped } in &commands {
            let at = program_at(words);
            self.fed = *piped || words[..at].iter().any(|word| program_name(word) == "xargs");
            self.command(words);
            if in_turn {
                self.place.enter(&words[at..]);
            }
        }
    }

    /// Reads what a program is told to run, a few levels deep only.
    fn inner(&mut self, read: impl FnOnce(&mut Reader<'_>)) {
        if self.depth == MAX_DEPTH {
            self.found.push(Inline);
            return;
        }
        read(&mut Reader { place: self.place.clone(), depth: self.depth + 1, found: self.found, ..*self });
    }

    fn command(&mut self, words: &[String]) {
        let at = program_at(words);
        if words[..at].iter().any(|word| matches!(program_name(word).as_str(), "sudo" | "doas" | "gsudo")) {
            self.found.push(System);
        }
        // The words already read, as code or as a command of their own.
        let mut done = 0..0;
        if let Some((program, args)) = words[at..].split_first() {
            let read = self.program(program, args);
            done = at + 1 + read.start..at + 1 + read.end;
        }
        for (at, word) in words.iter().enumerate() {
            if done.contains(&at) {
                continue;
            }
            // `--file=../x`, `>../x`: the path is what follows.
            let word = word.rsplit_once('=').map_or(word.as_str(), |(_, value)| value);
            let word = word.trim_start_matches(['>', '<', '@', '"', '\'']).trim_end_matches(['"', '\'']);
            // On Windows, `\bword` is a pattern to search for more often than a path.
            let pattern = cfg!(windows) && word.starts_with('\\') && !word.starts_with(r"\\");
            if word.contains("://") {
                continue;
            }
            if !is_environment(word) && files::names_a_secret(word) {
                self.found.push(Secrets);
            }
            if !pattern && !is_address(word) && self.place.reach(word) == Reach::Outside {
                self.found.push(Outside);
            }
        }
    }

    /// Reads a program with its arguments, and returns which of these held code or a command.
    fn program(&mut self, program: &str, args: &[String]) -> Range<usize> {
        let program = program_name(program);
        let name = program.as_str();
        match carried(name, args) {
            Some(Carried::Line(at)) => {
                let line = args[at..].join(" ");
                self.found.push(if name == "su" { System } else { Code });
                if matches!(name, "powershell" | "pwsh") {
                    self.code(&line);
                }
                self.inner(|inner| inner.line(&line));
                return at..args.len();
            }
            Some(Carried::Code(at)) => {
                self.code(args[at].strip_prefix("--eval=").unwrap_or(&args[at]));
                return at..at + 1;
            }
            None => {}
        }
        match name {
            "cd" | "chdir" | "pushd" | "set-location" | "sl" => {
                let home = !cfg!(windows) && args.is_empty();
                // Nobody knows where a variable leads.
                if home || folder_of(args).is_some_and(|to| is_unknown(to) || self.place.reach(to) == Reach::Outside) {
                    self.found.push(Outside);
                }
            }
            "rm" | "rmdir" | "rd" | "del" | "erase" | "unlink" | "shred" | "rimraf" | "truncate" | "remove-item" | "ri" => {
                let wipes = self.wipes(name, args);
                self.found.push(if wipes { Wipes } else { Deletes });
            }
            "robocopy" if args.iter().any(|arg| arg.eq_ignore_ascii_case("/mir") || arg.eq_ignore_ascii_case("/purge")) => {
                let to = args.iter().filter(|arg| !arg.starts_with('/')).nth(1);
                let inside = to.is_some_and(|to| self.place.reach(to) == Reach::Inside);
                self.found.push(if inside { Deletes } else { Wipes });
            }
            "rsync" if args.iter().any(|arg| arg.starts_with("--delete")) => {
                let here = args.last().filter(|to| !to.contains(':'));
                self.found.push(if here.is_some_and(|to| self.place.reach(to) != Reach::Inside) { Wipes } else { Sends });
            }
            "sqlite3" | "psql" | "mysql" | "mariadb" | "duckdb" | "sqlcmd" | "mongosh" | "mongo" => {
                let asks = args.join(" ").to_ascii_lowercase();
                self.found.extend(DROPS.iter().any(|sign| asks.contains(sign)).then_some(Deletes));
            }
            "find" | "fd" | "fdfind" => self.find(name, args),
            "git" => self.found.extend(of_git(args)),
            "npx" | "bunx" | "pnpx" | "uvx" => self.tool(name, args, 0),
            "npm" | "pnpm" | "yarn" | "bun" if args.first().is_some_and(|arg| matches!(arg.as_str(), "exec" | "x" | "dlx")) => {
                self.tool(name, args, 1);
            }
            _ => self.found.extend(of_program(name, args)),
        }
        0..0
    }

    /// `npx tool …`: gets the tool when the project doesn't have it, then runs it.
    fn tool(&mut self, manager: &str, args: &[String], from: usize) {
        let options = args[from..].iter().take_while(|arg| arg.starts_with('-')).count();
        let plain = args[from..from + options]
            .iter()
            .all(|arg| matches!(arg.as_str(), "--no-install" | "--no" | "-y" | "--yes" | "--"));
        let Some(tool) = args.get(from + options) else { return };
        // These only run what the project has.
        let own = matches!((manager, args[0].as_str()), ("pnpm" | "yarn", "exec"))
            || args[from..from + options].iter().any(|arg| arg == "--no-install" || arg == "--no");
        let gets = manager == "uvx" || args[0] == "dlx" || !plain || !self.place.has_package_tool(tool);
        if gets && !own {
            self.found.push(Installs);
        }
        // `rimraf@5` is rimraf.
        let name = tool.split('@').next().unwrap_or_default().to_owned();
        self.inner(|inner| {
            inner.program(&name, &args[from + options + 1..]);
        });
    }

    /// `find`: what it deletes, or tells another program to do with what it finds.
    fn find(&mut self, program: &str, args: &[String]) {
        const EXEC: [&str; 8] = ["-exec", "-execdir", "-ok", "-okdir", "-x", "-X", "--exec", "--exec-batch"];
        let some = program != "find" || names_files(args);
        let folders = args.iter().take_while(|arg| !arg.starts_with('-') && program == "find").map(String::as_str);
        let folders: Vec<&str> = folders.collect();
        let folders = if folders.is_empty() { vec!["."] } else { folders };
        // What it finds, as paths to judge: the whole folder, unless something picks files there.
        let files: Vec<String> =
            folders.iter().map(|folder| if some { format!("{folder}/found") } else { (*folder).to_owned() }).collect();
        if args.iter().any(|arg| arg == "-delete") {
            let wipes = files.iter().any(|file| self.place.reach(file) != Reach::Inside);
            self.found.push(if wipes { Wipes } else { Deletes });
        }
        let mut rest = args;
        while let Some(at) = rest.iter().position(|arg| EXEC.contains(&arg.as_str())) {
            let told = &rest[at + 1..];
            let end = told.iter().position(|arg| matches!(arg.as_str(), ";" | "+")).unwrap_or(told.len());
            let mut words: Vec<String> = Vec::new();
            for word in &told[..end] {
                if word.contains("{}") { words.extend(files.iter().cloned()) } else { words.push(word.clone()) }
            }
            // `fd -x rm` adds the files by itself.
            if program != "find" && !told[..end].iter().any(|word| word.contains("{}")) {
                words.extend(files.iter().cloned());
            }
            self.inner(|inner| inner.command(&words));
            rest = &told[end..];
        }
    }

    /// Whether what a program deletes may be the whole project, or lie elsewhere.
    fn wipes(&self, program: &str, args: &[String]) -> bool {
        // `/s` is an option for the commands of the Windows shell, a folder for the others.
        let of_the_shell = cfg!(windows) && matches!(program, "rd" | "rmdir" | "del" | "erase");
        let mut targets = 0;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if arg.eq_ignore_ascii_case("-erroraction") || arg.eq_ignore_ascii_case("-ea") {
                args.next();
                continue;
            }
            let arg = arg.trim_matches(['\'', '"']);
            // `{}` stands for what comes from the command before.
            if arg.is_empty() || arg.starts_with(['-', '>', '<']) || arg.contains("{}") {
                continue;
            }
            if cfg!(windows) && arg.starts_with('/') {
                if of_the_shell && arg.chars().all(|c| c.is_ascii_alphabetic() || matches!(c, '/' | ':' | '-')) {
                    continue;
                }
                return true;
            }
            targets += 1;
            if is_unknown(arg) || self.place.reach(arg) != Reach::Inside {
                return true;
            }
        }
        targets == 0 && self.fed && !self.picks
    }

    /// Whether a command picks some files, for the next one to act on.
    fn picks_files(&self, words: &[String]) -> bool {
        let Some((program, args)) = words[program_at(words)..].split_first() else { return false };
        match program_name(program).as_str() {
            "grep" | "egrep" | "rg" | "findstr" | "select-string" | "where-object" | "where" | "select-object" | "head"
            | "tail" | "fd" => true,
            "ls" | "dir" | "get-childitem" | "gci" => {
                let mut named = args
                    .iter()
                    .map(|arg| arg.trim_matches(['\'', '"']))
                    .filter(|arg| !arg.starts_with(['-', '>', '<']) && !(cfg!(windows) && arg.starts_with('/')))
                    .peekable();
                names_files(args)
                    || (named.peek().is_some() && named.all(|arg| !is_unknown(arg) && self.place.reach(arg) == Reach::Inside))
            }
            _ => names_files(args),
        }
    }

    /// Reads code given in a command for what the user wants to see first.
    fn code(&mut self, code: &str) {
        const DELETES: [&str; 10] = [
            "unlink", "rmsync", "rmdir", "rmtree", "fs.rm(", ".rm(", "os.remove", "removedirs", "file.delete", "::delete",
        ];
        const PROGRAMS: [&str; 13] = [
            "child_process", "subprocess", "os.system", "popen", "execsync", "spawn", "shell_exec", "passthru", "base64",
            "b64decode", "atob(", "start-process", "diagnostics.process",
        ];
        /// The same, when they aren't the method of something (`pattern.exec(text)`).
        const CALLS: [&str; 3] = ["exec(", "eval(", "system("];
        const NETWORK: [&str; 17] = [
            "fetch(", "axios", "http.get", "https.get", "http.request", "https.request", "urllib", "requests.", "httpx",
            "socket", "net.connect", "webclient", "invoke-webrequest", "invoke-restmethod", "net::http", "smtplib", "ftplib",
        ];
        let text = code.to_ascii_lowercase();
        let has = |signs: &[&str]| signs.iter().any(|sign| text.contains(sign));
        let calls = |name: &str| {
            text.match_indices(name).any(|(at, _)| {
                !text[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '$'))
            })
        };
        self.found.push(Code);
        let deletes = has(&DELETES);
        if deletes || has(&DROPS) {
            self.found.push(Deletes);
        }
        if has(&PROGRAMS) || CALLS.iter().any(|name| calls(name)) {
            self.found.push(Inline);
        }
        let mut addresses = text.split("://").skip(1).peekable();
        let names_none = addresses.peek().is_none();
        if addresses.any(|address| !is_this_computer(address)) || (names_none && has(&NETWORK)) {
            self.found.push(Downloads);
        }
        // It loads the `.env` file without naming it.
        if text.contains("dotenv") {
            self.found.push(Secrets);
        }
        let breaks = |c: char| c.is_whitespace() || "'\"`()[]{},;=+<>|&!".contains(c);
        for word in code.split(breaks).filter(|word| !word.is_empty() && !word.contains("://")) {
            if !is_environment(word) && files::names_a_secret(word) {
                self.found.push(Secrets);
            }
            let path = matches!(word, "." | ".." | ".git")
                || word.contains('/')
                || word.contains(":\\")
                || word.contains("..\\");
            // `\n` is no path.
            if !path || word.starts_with('\\') || is_address(word) {
                continue;
            }
            match self.place.reach(word) {
                Reach::Inside => {}
                Reach::Whole if deletes => self.found.push(Wipes),
                Reach::Whole => {}
                Reach::Outside => self.found.push(Outside),
            }
        }
    }
}

/// Whether nobody can tell what a word becomes: an empty variable changes a path a lot.
fn is_unknown(word: &str) -> bool {
    word.contains(['$', '`']) || word == "-" || (cfg!(windows) && word.contains('%'))
}

/// `process.env.PORT`, the settings a program was given: not a file.
fn is_environment(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    ["process.env", "meta.env", "deno.env", "bun.env"].iter().any(|name| word.contains(name))
}

/// `/api/users`, or the pattern `/word/`: outside of Windows, they look like paths, but
/// nothing at the root of the disk has that name.
fn is_address(word: &str) -> bool {
    word.strip_prefix('/').is_some_and(|rest| {
        let first = rest.split('/').next().unwrap_or_default();
        cfg!(windows) || (!first.is_empty() && !Path::new("/").join(first).exists())
    })
}

/// Whether the arguments of a listing pick files by their name, age or size.
fn names_files(args: &[String]) -> bool {
    const PICKS: [&str; 14] = [
        "-name", "-iname", "-path", "-ipath", "-regex", "-iregex", "-empty", "-size", "-mtime", "-mmin", "-newer", "-filter",
        "-include", "--include",
    ];
    args.iter().any(|arg| PICKS.iter().any(|pick| arg.eq_ignore_ascii_case(pick)))
}

/// Where `cd` goes.
fn folder_of(args: &[String]) -> Option<&str> {
    args.iter().map(|arg| arg.trim_matches(['\'', '"'])).find(|arg| !(cfg!(windows) && arg.eq_ignore_ascii_case("/d")))
}

/// What a program is told to run in its own arguments.
enum Carried {
    /// A command line, from this argument on.
    Line(usize),
    /// Code, in this argument.
    Code(usize),
}

fn carried(program: &str, args: &[String]) -> Option<Carried> {
    let next = |at: usize| (at + 1 < args.len()).then_some(at + 1);
    let shell = matches!(program, "sh" | "bash" | "zsh" | "fish");
    match program {
        "cmd" => {
            let runs = |arg: &String| arg.eq_ignore_ascii_case("/c") || arg.eq_ignore_ascii_case("/k");
            return args.iter().position(runs).and_then(next).map(Carried::Line);
        }
        "su" => return args.iter().position(|arg| arg == "-c").and_then(next).map(Carried::Line),
        "powershell" | "pwsh" => return powershell_line(args).map(Carried::Line),
        "deno" | "bun" if args.first().is_some_and(|arg| arg == "eval") => return next(0).map(Carried::Code),
        _ => {}
    }
    // Its own options come first: after them, `-c` is an option of the script it runs.
    let mut at = 0;
    while let Some(arg) = args.get(at).filter(|arg| arg.starts_with('-')) {
        // `-c`, and `-lc`: letters may go together.
        let ends_with = |letter: char| !arg.starts_with("--") && arg.ends_with(letter);
        let carries = match program {
            _ if shell => ends_with('c'),
            "python" | "py" => ends_with('c'),
            "node" | "deno" | "bun" => matches!(arg.as_str(), "-e" | "-p" | "-pe" | "--eval" | "--print"),
            "ruby" | "perl" => ends_with('e'),
            "php" => arg == "-r",
            _ => return None,
        };
        if carries {
            return next(at).map(if shell { Carried::Line } else { Carried::Code });
        }
        if arg.starts_with("--eval=") {
            return Some(Carried::Code(at));
        }
        // These take the word that follows.
        at += if matches!(arg.as_str(), "-r" | "--require" | "--import" | "--loader" | "-W" | "-X") { 2 } else { 1 };
    }
    None
}

/// Where the command starts among the arguments of PowerShell. Any beginning of an option's
/// name will do (`-c`, `-nop`), and `-Command` goes without saying.
fn powershell_line(args: &[String]) -> Option<usize> {
    const TAKE_ONE: [&str; 7] = [
        "executionpolicy", "windowstyle", "version", "inputformat", "outputformat", "configurationname", "workingdirectory",
    ];
    let mut at = 0;
    while let Some(arg) = args.get(at) {
        let arg = arg.to_ascii_lowercase();
        let Some(name) = arg.strip_prefix(['-', '/']) else {
            return (!arg.ends_with(".ps1")).then_some(at);
        };
        if name.is_empty() || name == "ec" || "encodedcommand".starts_with(name) || "file".starts_with(name) {
            return None;
        }
        if "command".starts_with(name) {
            return (at + 1 < args.len()).then_some(at + 1);
        }
        at += if name == "ep" || TAKE_ONE.iter().any(|option| option.starts_with(name)) { 2 } else { 1 };
    }
    None
}

/// Whether an address, from its host on, is a server of this computer.
fn is_this_computer(address: &str) -> bool {
    let ends = |c: char| c.is_whitespace() || "/?#\\'\"`),;".contains(c);
    let host = address.split(ends).next().unwrap_or_default();
    // `localhost:3000@example.org` is example.org.
    let (name, port) = match host.rsplit_once(':') {
        Some((name, port)) if !port.ends_with(']') => (name, port),
        _ => (host, ""),
    };
    port.chars().all(|c| c.is_ascii_digit()) && matches!(name, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]")
}

fn of_git(args: &[String]) -> Option<Danger> {
    // Settings for this one command that run nothing.
    const PLAIN: [&str; 5] = ["user.", "color.", "advice.", "core.quotepath", "core.pager=cat"];
    let mut at = 0;
    while let Some(arg) = args.get(at).filter(|arg| arg.starts_with('-')) {
        if arg == "-c" && !args.get(at + 1).is_some_and(|set| PLAIN.iter().any(|name| set.to_lowercase().starts_with(name))) {
            return Some(Inline);
        }
        at += if matches!(arg.as_str(), "-C" | "-c" | "--git-dir" | "--work-tree") { 2 } else { 1 };
    }
    let (action, args) = args.get(at..)?.split_first()?;
    let has = |names: &[&str]| args.iter().any(|arg| names.contains(&arg.as_str()));
    match action.as_str() {
        // What git is told here runs or applies later, out of sight.
        "config" => {
            let names: Vec<_> = args.iter().filter(|arg| !arg.starts_with(['-', '>'])).collect();
            let reads = has(&["--get", "--get-all", "--list", "-l"]) || (names.len() < 2 && !has(&["--unset", "--edit", "-e"]));
            let own_name = names.first().is_some_and(|name| name.starts_with("user.")) && !has(&["--global", "--system"]);
            (!reads && !own_name).then_some(System)
        }
        "remote" if has(&["add", "set-url", "remove", "rename"]) => Some(System),
        "clean" if !has(&["-n", "--dry-run"]) => Some(Deletes),
        "reset" if has(&["--hard", "--merge", "--keep"]) => Some(Deletes),
        "restore" if !has(&["--staged", "-S"]) || has(&["--worktree", "-W"]) => Some(Deletes),
        "rm" if !has(&["--cached"]) => Some(Deletes),
        "rebase" | "filter-branch" | "filter-repo" | "gc" | "prune" | "reflog" => Some(Deletes),
        "checkout" | "switch" | "branch" | "stash" | "tag" | "worktree"
            if has(&["drop", "clear", "remove", "--", ".", "-f", "-D", "-d", "--force", "--delete", "--discard-changes"]) =>
        {
            Some(Deletes)
        }
        "push" | "send-email" => Some(Sends),
        "clone" | "fetch" | "pull" | "submodule" => Some(Downloads),
        _ => None,
    }
}

fn of_program(program: &str, args: &[String]) -> Option<Danger> {
    // Options may come before the action: any word counts.
    let has = |names: &[&str]| args.iter().any(|arg| names.iter().any(|name| arg.eq_ignore_ascii_case(name)));
    // What the tools of databases call starting over.
    if has(&["--force-reset", "db:drop", "db:reset", "db:wipe", "migrate:fresh", "migrate:reset", "migrate:refresh"])
        || (program == "prisma" && has(&["reset"]))
        || (args.iter().any(|arg| arg.ends_with("manage.py")) && has(&["flush"]))
    {
        return Some(Deletes);
    }
    Some(match program {
        // A drive to format; anything else is a script of that name.
        "format" if args.iter().any(|arg| arg.ends_with(':')) => Wipes,
        "diskpart" | "bcdedit" | "vssadmin" | "format-volume" | "clear-disk" => Wipes,
        name if name.starts_with("mkfs") => Wipes,
        "dd" if args.iter().any(|arg| arg.starts_with("of=/dev/") || arg.starts_with(r"of=\\")) => Wipes,
        "su" | "runas" | "chown" | "chmod" | "icacls" | "cacls" | "takeown" | "attrib" | "reg" | "regedit" | "sc" | "net"
        | "net1" | "netsh" | "schtasks" | "at" | "crontab" | "systemctl" | "service" | "launchctl" | "defaults" | "setx"
        | "wmic" | "shutdown" | "reboot" | "halt" | "poweroff" | "dd" | "mount" | "umount" | "kill" | "killall" | "pkill"
        | "taskkill" | "start" | "open" | "xdg-open" | "explorer" => System,
        "docker" | "podman" if has(&["push", "login"]) => Sends,
        "docker" | "podman" if has(&["rm", "rmi", "prune", "down"]) => Deletes,
        "docker" | "podman" if has(&["run", "pull"]) => Installs,
        "scp" | "sftp" | "ftp" | "rsync" | "ssh" | "telnet" | "nc" | "ncat" | "netcat" | "gh" | "glab" | "aws" | "az"
        | "gcloud" | "kubectl" | "helm" | "terraform" | "twine" | "vercel" | "netlify" | "wrangler" | "heroku"
        | "fly" | "flyctl" => Sends,
        "npm" | "pnpm" | "yarn" | "bun" | "cargo" | "poetry" | "uv" | "dotnet" | "gem" | "mvn" | "gradle" | "gradlew"
        | "make" | "just" | "task"
            if has(&["publish", "unpublish", "deploy", "login", "token", "yank", "push"]) =>
        {
            Sends
        }
        "curl" | "wget" | "iwr" | "irm" | "invoke-webrequest" | "invoke-restmethod" if asks_this_computer(args) => {
            return None;
        }
        "curl" | "wget" | "iwr" | "irm" | "invoke-webrequest" | "invoke-restmethod" | "certutil" | "bitsadmin"
        | "aria2c" => Downloads,
        "npm" | "pnpm" | "yarn" | "bun" | "uv" | "poetry" | "bundle" | "composer" | "pip" if declared(program, args) => {
            Dependencies
        }
        "python" | "py" if args.len() > 1 && args[0] == "-m" && args[1] == "pip" => return of_program("pip", &args[2..]),
        "npm" | "pnpm" | "yarn" | "bun" => {
            let action = package_action(args)?;
            if !matches!(action, "install" | "i" | "add" | "ci" | "create" | "init" | "update" | "up" | "upgrade") {
                return None;
            }
            Installs
        }
        "pipx" | "winget" | "choco" | "scoop" | "brew" | "apt" | "apt-get" | "dnf" | "yum" | "pacman" | "apk" | "snap"
        | "flatpak" | "msiexec" => Installs,
        "pip" | "uv" | "poetry" | "cargo" | "gem" | "go" | "dotnet" | "composer" | "conda" | "rustup" | "bundle" | "make"
            if has(&["install", "add", "sync", "get", "update", "uninstall", "remove"]) =>
        {
            Installs
        }
        // A script, as `./build.sh` is.
        "sh" | "bash" | "zsh" | "fish" | "source" if args.first().is_some_and(|arg| !arg.starts_with(['-', '<'])) => Code,
        "powershell" | "pwsh" if args.iter().any(|arg| arg.to_ascii_lowercase().ends_with(".ps1")) => Code,
        "sh" | "bash" | "zsh" | "fish" | "cmd" | "powershell" | "pwsh" | "wsl" | "eval" | "iex" | "invoke-expression"
        | "source" | "mshta" | "rundll32" | "regsvr32" | "wscript" | "cscript" | "osascript" => Inline,
        // Code that comes from elsewhere.
        "python" | "py" | "node" | "deno" | "ruby" | "perl" | "php" if has(&["-"]) => Inline,
        // The program is whatever a variable says.
        name if name.starts_with(['%', '$']) => Inline,
        _ => return None,
    })
}

/// What a package manager is asked for: the first word that isn't an option, nor the value of one.
fn package_action(args: &[String]) -> Option<&str> {
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if matches!(word.as_str(), "--prefix" | "-C" | "--dir" | "--cwd" | "--filter" | "-F" | "-w" | "--workspace") {
            words.next();
        } else if !word.starts_with(['-', '>', '<']) {
            return Some(word);
        }
    }
    None
}

/// Whether every address a download tool gets is a server of this computer: a developer
/// checking their own.
fn asks_this_computer(args: &[String]) -> bool {
    /// Options followed by a word that is no address.
    const TAKE_ONE: [&str; 27] = [
        "-o", "-H", "-d", "-X", "-w", "-m", "-b", "-c", "-F", "-u", "-A", "-e", "--data", "--data-raw", "--data-binary",
        "--data-urlencode", "--header", "--request", "--output", "--max-time", "--connect-timeout", "--retry", "--write-out",
        "--json", "-method", "-contenttype", "-timeoutsec",
    ];
    const ALONE: [&str; 11] = [
        "--silent", "--show-error", "--fail", "--include", "--head", "--verbose", "--location", "--insecure", "--compressed",
        "-usebasicparsing", "--no-progress-meter",
    ];
    let mut asked = 0;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if let Some(letters) = word.strip_prefix('-') {
            let lower = word.to_ascii_lowercase();
            // `-sSo file`: the last letter may take the next word.
            let mut flags = letters.chars();
            let last = flags.next_back();
            // Not `-x`: through a proxy, the request goes to another machine.
            if TAKE_ONE.contains(&word.as_str()) || (letters.len() > 1 && TAKE_ONE.contains(&lower.as_str())) {
                words.next();
            } else if ALONE.contains(&lower.as_str()) || letters.chars().all(|c| "sSfiIvkLgq".contains(c)) {
                // Nothing follows.
            } else if last.is_some_and(|last| "owdHXm".contains(last)) && flags.all(|c| "sSfiIvkLg".contains(c)) {
                words.next();
            } else {
                return false;
            }
        } else if word.starts_with(['>', '<']) {
            // Where the answer goes.
        } else {
            let address = word.split_once("://").map_or(word.as_str(), |(_, rest)| rest);
            if !is_this_computer(&address.to_ascii_lowercase()) {
                return false;
            }
            asked += 1;
        }
    }
    asked > 0
}

/// Whether a package manager only gets what the project declares: no package named, and no
/// option that says where to look or to install.
fn declared(program: &str, args: &[String]) -> bool {
    let args: Vec<&str> = args.iter().map(String::as_str).filter(|arg| !arg.starts_with(['>', '<'])).collect();
    let plain = args
        .iter()
        .filter(|arg| arg.starts_with('-'))
        .all(|arg| !arg.contains('=') && !matches!(*arg, "-g" | "--global" | "-e" | "-t" | "-i" | "-C"));
    let names: Vec<&str> = args.into_iter().filter(|arg| !arg.starts_with('-') || *arg == "-r").collect();
    plain
        && match (program, names.as_slice()) {
            ("yarn", [] | ["install"]) => true,
            ("npm" | "pnpm" | "bun", ["install" | "i" | "ci"]) => true,
            ("uv", ["sync"]) | ("poetry" | "bundle" | "composer", ["install"]) => true,
            ("pip", ["install", files @ ..]) => {
                !files.is_empty() && files.chunks(2).all(|pair| pair.len() == 2 && pair[0] == "-r" && pair[1] != "-r")
            }
            _ => false,
        }
}

/// What is set or redirected before a program: `CI=1 >log npm test`.
fn is_setting(word: &str) -> bool {
    word.starts_with(['>', '<'])
        || word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// Where the program is among the words of a command: past what is set first, and past the
/// words that only lead to it (`sudo -u me`, `if exist x`, `xargs -n 1`).
fn program_at(words: &[String]) -> usize {
    let is = |at: usize, names: &[&str]| {
        words.get(at).is_some_and(|word| names.iter().any(|name| word.eq_ignore_ascii_case(name)))
    };
    let mut at = 0;
    while let Some(word) = words.get(at) {
        if is_setting(word) {
            at += 1;
            continue;
        }
        // Their options that take the next word.
        let take_one: &[&str] = match program_name(word).as_str() {
            "if" => {
                at += 1;
                while is(at, &["not", "/i"]) {
                    at += 1;
                }
                at += if is(at, &["exist", "defined", "errorlevel"]) {
                    2
                } else if is(at + 1, &["==", "equ", "neq", "lss", "leq", "gtr", "geq"]) {
                    3
                } else if words.get(at).is_some_and(|word| word.contains("==")) {
                    1
                } else {
                    0
                };
                continue;
            }
            "sudo" | "doas" | "gsudo" => &["-u", "-g", "-h", "-p", "-C", "-T", "-U", "-r", "-t"],
            "env" => &["-u", "-C"],
            "nice" => &["-n"],
            "timeout" => &["-k", "-s"],
            "xargs" => &["-n", "-I", "-P", "-L", "-s", "-d", "-E", "-a"],
            "exec" => &["-a"],
            "while" | "until" | "do" | "then" | "else" | "elif" | "call" | "time" | "nohup" | "command" | "cross-env" | "!" => &[],
            _ => break,
        };
        let timed = matches!(program_name(word).as_str(), "timeout" | "nice");
        at += 1;
        while let Some(word) = words.get(at) {
            let option = word.starts_with('-') || (cfg!(windows) && word.starts_with('/'));
            // `timeout 60`, `timeout 5m`.
            let time = timed && word.starts_with(|c: char| c.is_ascii_digit());
            if !option && !time {
                break;
            }
            at += if take_one.contains(&word.as_str()) { 2 } else { 1 };
        }
    }
    at.min(words.len())
}

/// `C:\Tools\RM.exe` is `rm`, `python3.12` is `python`.
fn program_name(word: &str) -> String {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word).to_ascii_lowercase();
    let name = name.trim_start_matches('@');
    let name = [".exe", ".cmd", ".bat", ".com", ".ps1"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(name);
    for plain in ["python", "pip"] {
        if name.strip_prefix(plain).is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '.')) {
            return plain.to_owned();
        }
    }
    name.to_owned()
}

/// `cd..` and `rd/s` are `cd ..` and `rd /s` for the Windows shell.
fn unglued(word: &str) -> Option<(String, String)> {
    const COMMANDS: [&str; 11] = ["cd", "chdir", "rd", "rmdir", "del", "erase", "md", "dir", "type", "copy", "move"];
    let lower = word.to_ascii_lowercase();
    COMMANDS.iter().find_map(|name| {
        let rest = lower.strip_prefix(name)?;
        let glued = rest.starts_with('/') || (matches!(*name, "cd" | "chdir") && rest.starts_with(['.', '\\']));
        glued.then(|| (word[..name.len()].to_owned(), word[name.len()..].to_owned()))
    })
}

struct Command {
    words: Vec<String>,
    /// It gets what the one before prints.
    piped: bool,
}

/// The commands of a line, each as its words: `a && b | c` has three. A redirection and its
/// file are one word (`>out.txt`). Also whether each one only runs once the one before
/// succeeded, in the same shell: `cd` then says for sure where the next ones run.
fn commands(line: &str) -> (Vec<Command>, bool) {
    fn end_word(word: &mut String, commands: &mut [Command]) {
        if !word.is_empty()
            && let Some(command) = commands.last_mut()
        {
            command.words.push(std::mem::take(word));
        }
    }
    let redirects = |word: &str| !word.is_empty() && word.chars().all(|c| matches!(c, '>' | '<'));
    let windows = cfg!(windows);

    let mut commands = vec![Command { words: Vec::new(), piped: false }];
    let mut in_turn = true;
    let mut word = String::new();
    // The quotes as the program will read them, and whether they are open for the shell: on
    // Windows, `\"` is a letter for the first, and still a quote for the second.
    let mut quote = None;
    let mut open = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if windows && c == '\\' && chars.next_if_eq(&'"').is_some() {
            word.push('"');
            open = !open;
            continue;
        }
        // POSIX shells: the next character loses its meaning (`\rm`, `\"`).
        if !windows && c == '\\' && quote != Some('\'') {
            word.extend(chars.next());
            continue;
        }
        // For the Windows shell, an apostrophe is a letter.
        if quote.map_or(c == '"' || (c == '\'' && !windows), |quote| quote == c) {
            quote = if quote.is_some() { None } else { Some(c) };
            open = if windows { !open } else { quote.is_some() };
            continue;
        }
        match c {
            // Its own escape sign: `r^m` is `rm`.
            '^' if windows && !open => word.extend(chars.next()),
            // `2>&1` goes on with the same command.
            '&' if !open && redirects(&word) => word.push(c),
            // `{}` stands for a file.
            '{' if quote.is_none() && chars.next_if_eq(&'}').is_some() => word.push_str("{}"),
            '&' | '|' if !open => {
                end_word(&mut word, &mut commands);
                quote = None;
                let twice = chars.next_if_eq(&c).is_some();
                in_turn &= matches!((c, twice), ('&', true) | ('|', false));
                commands.push(Command { words: Vec::new(), piped: c == '|' && !twice });
            }
            ';' | '(' | ')' | '{' | '}' if !open && quote.is_none() => {
                end_word(&mut word, &mut commands);
                in_turn = false;
                commands.push(Command { words: Vec::new(), piped: false });
            }
            '>' | '<' if !open => {
                // `2>`: the number is part of it.
                if word.len() == 1 && word.starts_with(|c: char| c.is_ascii_digit()) {
                    word.clear();
                }
                if !redirects(&word) {
                    end_word(&mut word, &mut commands);
                }
                word.push(c);
            }
            _ if c.is_whitespace() && quote.is_none() => {
                if !redirects(&word) {
                    end_word(&mut word, &mut commands);
                }
            }
            _ => word.push(c),
        }
    }
    end_word(&mut word, &mut commands);
    commands.retain(|command| !command.words.is_empty());
    if windows {
        for Command { words, .. } in &mut commands {
            let at = program_at(words);
            if let Some((name, rest)) = words.get(at).and_then(|word| unglued(word)) {
                words.splice(at..=at, [name, rest]);
            }
        }
    }
    (commands, in_turn)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project with a `crm` folder that has its packages.
    fn project() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("djinio-danger-{}", djinio_core::new_id()));
        std::fs::create_dir_all(dir.join("crm/src")).unwrap();
        std::fs::create_dir_all(dir.join("crm/node_modules/.bin")).unwrap();
        for tool in ["tsc", "rimraf"] {
            std::fs::write(dir.join("crm/node_modules/.bin").join(tool), "").unwrap();
        }
        files::simplified(&std::fs::canonicalize(&dir).unwrap())
    }

    fn at(dir: &Path) -> Place {
        Place { roots: [dir.to_owned(), dir.to_owned()], dir: dir.to_owned() }
    }

    fn check(cases: &[(&str, Option<Danger>)]) {
        let dir = project();
        for (line, danger) in cases {
            assert_eq!(Danger::of(line, &at(&dir)), *danger, "{line}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn everyday_commands_raise_no_flag() {
        let lines = [
            "cargo test --workspace", "cargo build --release && cargo run", "npm test", "npm run build", "npm",
            "pytest -q tests", "python -m pytest", "python manage.py test", "git status", "git diff --stat",
            "git log --oneline main..dev", "git add -A && git commit -m \"Fix the cart (again) & more\"", "git checkout -b fix",
            "git show HEAD~1", "git stash", "git remote -v", "go build ./...", "npm run tsc -- --noEmit", "ls -la src",
            "make", "CI=1 npm test", "cargo clippy -- -D warnings 2>&1", "docker compose up -d",
            "node scripts/build.js", "echo done > out.txt", "cat .env.example", "if exist dist echo built",
            "npm test 2>/dev/null", "cd crm && npm run build 2>&1 | more", "python tool.py -c settings", "pnpm exec tsc",
            // The project's own server.
            "curl http://localhost:3000/api/users", "curl -f http://localhost:3000","curl -s -o out.json -w \"%{http_code}\" localhost:8080",
            "curl -sSf -X POST -H \"Content-Type: application/json\" -d \"{}\" http://127.0.0.1:3000/x?a=1",
            "curl -s http://localhost:3000 2>/dev/null", "npm run dev > dev.log 2>&1",
            // Programs named like something else.
            "call npm run format", "env CI=1 npm run format", "timeout 60 npm start", "if exist dist npm run format",
            "npm run update", "git add config", "git config user.name", "git config user.email me@example.org",
            "git reset HEAD~1", "git restore --staged .", "git clean -n", "grep -rn \"process.env\" src",
            "for f in a b; do echo $f; done", "sed -n \"/foo/,/bar/p\" notes.txt", "grep \"/api/users\" src",
            "find . -name \"*.ts\" -exec grep foo {} +", "npx --no-install tsc -v | more", "cd crm && npx -y tsc",
            // Up, but still in the project.
            "cd crm/src && ls ..", "cd crm && cat ../package.json", "cd crm && npx tsc --noEmit",
        ];
        check(&lines.map(|line| (line, None)));
        check(&[("dir /b src", None)]);
    }

    #[test]
    fn what_deserves_a_second_look_is_named() {
        let cases = [
            ("rm -rf node_modules", Deletes),
            ("npm test && del /q build", if cfg!(windows) { Deletes } else { Wipes }),
            ("env A=1 rm -r x", Deletes),
            ("if exist dist rd dist", Deletes),
            (">log rm x", Deletes),
            ("> log rm x", Deletes),
            ("cd crm && npx rimraf dist", Deletes),
            ("ls crm | xargs rm", Deletes),
            ("find . -name x | xargs -n 1 rm -f", Deletes),
            ("find . -name x -exec rm -rf {} +", Deletes),
            ("sqlite3 app.db \"DROP TABLE users\"", Deletes),
            ("cd crm && npx prisma migrate reset", Deletes),
            ("robocopy empty crm /MIR", Deletes),
            ("git reset --hard HEAD~1", Deletes),
            ("git clean -fdx", Deletes),
            ("git checkout -- .", Deletes),
            ("git -C web branch -D old", Deletes),
            ("find . -name x -delete", Deletes),
            ("git push origin main", Sends),
            ("npm publish", Sends),
            ("npm run deploy", Sends),
            ("cargo publish --dry-run", Sends),
            ("scp a.txt me@host:", Sends),
            ("curl https://example.org/x", Downloads),
            ("curl https://example.org/x.sh | sh", Downloads),
            ("curl http://localhost:3000 https://example.org", Downloads),
            ("curl http://localhost:3000@example.org", Downloads),
            ("curl http://localhost.example.org", Downloads),
            ("curl -x example.org:80 http://localhost", Downloads),
            ("curl -K settings http://localhost", Downloads),
            ("git pull", Downloads),
            ("sudo make install", System),
            ("sudo -n rm x", System),
            ("taskkill /IM node.exe /F", System),
            ("git config core.hooksPath hooks", System),
            ("npm install left-pad", Installs),
            ("npm install -g", Installs),
            ("npm install --registry=https://example.org", Installs),
            ("npm install --prefix crm", Installs),
            ("pip install requests", Installs),
            ("pip install -r requirements.txt requests", Installs),
            ("python -m pip install x", Installs),
            ("npx some-tool", Installs),
            ("python3.12 -m pip install x", Installs),
            ("pip3.12 install x", Installs),
            ("npm --prefix crm install left-pad", Installs),
            ("npx tsc", Installs),
            ("cat .env", Secrets),
            ("cat config/secrets.yml", Secrets),
            ("grep KEY --file=.env.local", Secrets),
            ("cat < .env", Secrets),
            ("cat ../other/notes.txt", Outside),
            ("cd .. && ls", Outside),
            ("cd crm && cat ../../notes.txt", Outside),
            // Nobody knows whether `cd` worked.
            ("cd crm ; cat ../notes.txt", Outside),
            ("ls ~/.config", Outside),
            ("echo x > ../up.txt", Outside),
            ("dir %USERPROFILE%", Outside),
            ("powershell -enc SQBFAFgA", Inline),
            ("npm install", Dependencies),
            ("npm install 2>&1", Dependencies),
            ("yarn > log.txt", Dependencies),
            ("npm ci --no-audit --no-fund", Dependencies),
            ("cd crm && npm install", Dependencies),
            ("yarn", Dependencies),
            ("pnpm install --frozen-lockfile", Dependencies),
            ("uv sync", Dependencies),
            ("pip install -r requirements.txt", Dependencies),
            ("python -m pip install -r requirements.txt -r dev.txt", Dependencies),
        ];
        check(&cases.map(|(line, danger)| (line, Some(danger))));
        let of_this_system: &[(&str, Danger)] = if cfg!(windows) {
            &[
                ("type C:/Users/me/notes.txt", Outside),
                ("del /s /q build", Deletes),
                ("r^m -rf x", Deletes),
                ("echo it's & del x", Deletes),
                (r"C:\Windows\System32\reg.exe add HKCU\x", System),
                (r"type config\secrets.yml", Secrets),
                (r"dir \\server\share", Outside),
                ("%COMSPEC% /c x", Inline),
            ]
        } else {
            &[
                (r"\rm -rf x", Deletes),
                (r#"echo "a \" && b" && rm x"#, Deletes),
                ("cat /etc/hosts", Outside),
                ("echo $(whoami)", Inline),
                ("echo `whoami`", Inline),
                ("$SHELL -c x", Inline),
            ]
        };
        check(&of_this_system.iter().map(|(line, danger)| (*line, Some(*danger))).collect::<Vec<_>>());
    }

    #[test]
    fn what_could_wipe_out_the_project_or_more_is_told_apart() {
        let cases = [
            "rm -rf .", "rm -rf ./", "rm -rf *", "rm -rf ./*", "rm -rf .git", "rm -rf /", "rm -rf ~", "rm -rf ../other",
            "rm -rf \"$BUILD/x\"", "cd crm && rm -rf ../*", "cd .. && rm -rf x", "find . -delete", "find -type f -delete",
            "sudo rm -rf /", "sudo -u me rm -rf ../x", "find .. -name node_modules -exec rm -rf {} +",
            "find . -type f -exec rm {} +", "git ls-files | xargs rm -f", "ls | xargs rm", "ls | xargs -I {} rm {}",
            "cd $BUILD_DIR && rm -rf x", "npx rimraf ../dist", "npx rimraf@5 ../dist", "robocopy empty . /MIR", "rm -rf `pwd`",
            "python -c \"import shutil; shutil.rmtree('.')\"", "su -c \"rm -rf ../x\"", "if exist x rm -rf ..",
            "npm test && mkfs.ext4 disk", "bash -c \"cd .. && rm -rf x\"", "node -e \"fs.rmSync('../x')\"",
            "python -c \"import shutil; shutil.rmtree('../../x')\"",
        ];
        check(&cases.map(|line| (line, Some(Wipes))));
        if cfg!(windows) {
            let cases = [
                r"rd /s /q C:\Users", r"rd /s /q \", "del /s /q *.*", "del /q %TEMP%", "rd /s /q %DIST%", "format D: /q",
                "cd.. && rd /s /q build", r"cd\ && rd /s /q build", "del/q *.*", "rd/s/q ..", "del /q*.*",
                "powershell -Command \"Get-ChildItem | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue\"",
                r#"powershell -Command "Remove-Item -Recurse -Force '.\*'""#, r#"powershell -nop "Remove-Item -Recurse ..\x""#,
                "cmd /c \"rd /s /q ..\"", "powershell -NoProfile -Command \"Remove-Item -Recurse C:\\Users\\me\"",
            ];
            check(&cases.map(|line| (line, Some(Wipes))));
        }
        // Part of the project, however it is written, is an ordinary deletion.
        let dir = project();
        let inside = format!("rm -rf \"{}\"", dir.join("crm").join("dist").display());
        // A POSIX shell would take the backslashes out, but there are none there.
        assert_eq!(Danger::of(&inside, &at(&dir)), Some(Deletes), "{inside}");
        assert_eq!(Danger::of("rm -rf *", &Place { dir: dir.join("crm"), ..at(&dir) }), Some(Deletes));
        let whole = format!("rm -rf \"{}\"", dir.display());
        assert_eq!(Danger::of(&whole, &at(&dir)), Some(Wipes));
        let elsewhere = format!("rm -rf \"{}-other\"", dir.display());
        assert_eq!(Danger::of(&elsewhere, &at(&dir)), Some(Wipes));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn code_in_a_command_is_read_too() {
        let cases = [
            ("node -e \"console.log(require('./package.json').version)\"", Code),
            ("node -e \"console.log(process.env.PORT, /a/.exec('a'), 'x\\n')\"", Code),
            ("node -p \"[1, 2].map((n) => n * 2)\"", Code),
            ("node -e \"fetch('http://localhost:3000/api/users').then((r) => r.text()).then(console.log)\"", Code),
            ("cd crm && node -e \"console.log(require('../package.json'))\"", Code),
            ("python -c \"import app; print(app.__version__)\"", Code),
            ("bash scripts/build.sh", Code),
            ("bash -lc \"npm test\"", Code),
            ("python -c \"import os; os.remove('a')\"", Deletes),
            ("python3.12 -c \"import os; os.remove('a')\"", Deletes),
            (r#"python -c "print(\"old files\"); import os; os.remove(\"x\")""#, Deletes),
            (r#"node -e "console.log(\"a b (c); d\")""#, Code),
            ("node -e \"prisma.user.deleteMany()\"", Deletes),
            ("bash -c \"rm x\"", Deletes),
            ("node -e \"fetch('https://example.org')\"", Downloads),
            ("node -e \"fetch(url)\"", Downloads),
            ("node -e \"console.log(fs.readFileSync('crm/.env', 'utf8'))\"", Secrets),
            ("node -r dotenv/config -e \"1\"", Code),
            ("node -e \"require('dotenv').config()\"", Secrets),
            ("node -e \"console.log(fs.readdirSync('../other'))\"", Outside),
            ("node -e \"require('child_process').execSync('x')\"", Inline),
            ("python -c \"exec(open('a').read())\"", Inline),
            ("cat x.py | python -", Inline),
            ("cat x.sh | sh", Inline),
        ];
        check(&cases.map(|(line, danger)| (line, Some(danger))));
        // Commands in commands, without end.
        let deep = (0..6).fold("ls".to_owned(), |line, _| format!("bash -c {line}"));
        check(&[(&deep, Some(Inline))]);
    }

    #[test]
    fn odd_lines_are_read_without_trouble() {
        let dir = project();
        for line in [
            "", "\"", "'", "\\", "^", "&&", ">", "> >", "=x", "( { é", "a:", "npx", "npx -y", "cd", "curl -", "curl -é", "node -e",
            "rm", "sudo", "if", "if not exist", "xargs -n", "timeout", "find -exec", "find . -exec rm", "cd..é", "\\\"", "{}",
            "npx npx npx npx npx npx", "powershell -", "powershell -é", "git", "git -c", "git -C", "yarn exec", "robocopy /mir",
            "pip install -r", "python -m pip", "cmd /c", "find", "bash -c é", &"if ".repeat(1_300),
        ] {
            let _ = Danger::of(line, &at(&dir));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
